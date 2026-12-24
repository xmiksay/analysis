//! A series' connector and its sync: the merge of `connector` into a
//! series write, the manual claim, and one run of a claimed series — the
//! space's key, the fetch ([`connectors::fetch`]), the points written
//! through the points service (its validation, cap and row lock), the
//! outcome recorded under the run's lease with the next daily time.
//!
//! Locks: a run writes its points in chunks, each holding the series row
//! (`FOR NO KEY UPDATE`) like any points write; the lease itself is a
//! column, not a lock, so a run never holds a row across its fetches.

use chrono::Utc;
use sea_orm::{ConnectionTrait, DatabaseConnection, TransactionTrait};
use uuid::Uuid;

use super::{find, points};
use crate::connectors::{
    self, Connector, ConnectorInput, Last, Obs, Source, Window, params, schedule,
};
use crate::crypto::SecretKey;
use crate::domain::series::connector::{self, FailedSeries};
use crate::domain::series::period::Period;
use crate::domain::series::repo::points::{self as points_repo, Pick};
use crate::domain::series::repo::sync::{self as repo, Stored, SyncClaim};
use crate::domain::series::repo::{self as series_repo, SeriesModel};
use crate::domain::series::sync::SeriesSync;
use crate::domain::series::{MAX_WRITE, PointField, PointInput, PointsInput};
use crate::error::AppError;
use crate::patch::Patch;
use crate::space::service::connector_keys::{self, StoredKey};

/// How long a claimed series is not claimed again (a Tiingo run may wait
/// minutes for its provider's pause).
pub const SYNC_LEASE: chrono::Duration = chrono::Duration::minutes(30);
/// The stored error of a run whose space key cannot be decrypted.
pub const KEY_UNREADABLE: &str = "key_unreadable";
/// The outcome of a run that lost the series (its lease or connector
/// changed): nothing written, and its record only ends the lease.
pub const STALE: &str = "superseded";
/// The DB limit of `sync_error`.
const ERROR_MAX: usize = 500;

/// The connector sent, validated: `None` keeps the stored one, `Some(None)`
/// removes it (422 with the field path of a bad param).
pub fn validate(input: &Patch<ConnectorInput>) -> Result<Option<Option<Connector>>, AppError> {
    match input {
        Patch::Missing => Ok(None),
        Patch::Null => Ok(Some(None)),
        Patch::Value(c) => params::validate(c)
            .map(|c| Some(Some(c)))
            .map_err(|(field, reason)| AppError::field(&field, reason)),
    }
}

/// Stores `new` on the locked series `s` when it differs from the stored
/// connector (a change is due at once with a backfill); the row as stored.
pub async fn set(
    txn: &impl ConnectionTrait,
    s: SeriesModel,
    new: Option<Connector>,
) -> Result<SeriesModel, AppError> {
    if connector::of(&s) == new {
        return Ok(s);
    }
    let stored = new.as_ref().map(|c| Stored {
        kind: c.kind.as_str(),
        params: serde_json::Value::Object(c.params.clone()),
        transform: c.transform.as_str(),
    });
    repo::set_connector(txn, s.id, stored).await?;
    series_repo::find(txn, s.space_id, &s.slug)
        .await?
        .ok_or(AppError::NotFound)
}

/// Claims the series for a run now: no connector → 422
/// `connector_required`, a run in progress → 409 `sync_in_progress`.
pub async fn claim(
    db: &DatabaseConnection,
    space_id: Uuid,
    slug: &str,
    backfill: bool,
) -> Result<SyncClaim, AppError> {
    let s = find(db, space_id, slug).await?;
    if s.connector_kind.is_none() {
        return Err(AppError::Unprocessable("connector_required"));
    }
    repo::claim_one(db, space_id, s.id, SYNC_LEASE, backfill)
        .await?
        .ok_or(AppError::Conflict("sync_in_progress"))
}

/// Claims the next due series of `provider`'s kinds.
pub async fn claim_due(
    db: &impl ConnectionTrait,
    provider: connectors::Provider,
) -> Result<Option<SyncClaim>, AppError> {
    let kinds: Vec<&str> = provider.kinds().iter().map(|k| k.as_str()).collect();
    Ok(repo::claim_due(db, &kinds, SYNC_LEASE).await?)
}

/// The space's series whose last sync failed (the work queue).
pub async fn failed(
    db: &impl ConnectionTrait,
    space_id: Uuid,
) -> Result<Vec<FailedSeries>, AppError> {
    Ok(repo::failed(db, space_id)
        .await?
        .into_iter()
        .map(|f| FailedSeries {
            slug: f.slug,
            error: f.sync_error,
            synced_at: f.synced_at,
        })
        .collect())
}

/// A key of `provider` was set: the space's series of its kinds that failed
/// for their key are due now; how many.
pub async fn key_set(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    provider: connectors::Provider,
) -> Result<u64, AppError> {
    let kinds: Vec<&str> = provider.kinds().iter().map(|k| k.as_str()).collect();
    let missing = connectors::Error::KeyMissing.to_string();
    let errors = [missing.as_str(), KEY_UNREADABLE];
    Ok(repo::due_for_key(db, space_id, &kinds, &errors).await?)
}

/// What a run did: points written, the stored error, whether its provider
/// answered `429` (the rest of the provider's round is not fetched).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub points: u32,
    pub error: Option<String>,
    pub rate_limited: bool,
}

impl Outcome {
    fn failed(e: &connectors::Error) -> Self {
        Self {
            points: 0,
            error: Some(e.to_string()),
            rate_limited: *e == connectors::Error::RateLimited,
        }
    }
}

/// Runs a claimed series and records the outcome (`rate_limited`: its
/// provider refused this round already: not fetched). A fetch or write
/// refusal is the outcome's error; `Err` is a database failure (the lease
/// then runs out and the series is claimed again). `on_write`: after each
/// committed chunk of points.
pub async fn run(
    db: &DatabaseConnection,
    key: &SecretKey,
    sync: &SeriesSync,
    claim: &SyncClaim,
    rate_limited: bool,
    on_write: &(dyn Fn() + Send + Sync),
) -> Result<Outcome, AppError> {
    let outcome = match fetch(db, key, sync, claim, rate_limited).await? {
        Ok(obs) => write(db, claim, &obs, on_write).await?,
        Err(e) => e,
    };
    let error = outcome.error.as_deref().map(|e| truncate(e, ERROR_MAX));
    let points = i32::try_from(outcome.points).unwrap_or(i32::MAX);
    let next = schedule::next_run(Utc::now());
    if !repo::record(db, claim, error, points, next).await? {
        tracing::info!(series = %claim.id, "sync not recorded: the lease is gone");
    }
    if let Some(error) = &outcome.error {
        tracing::warn!(series = %claim.id, kind = %claim.connector_kind, %error, "series sync failed");
    }
    Ok(outcome)
}

/// The observations of the claimed run; the inner `Err`: a failed outcome
/// (stored), the outer one a database failure.
async fn fetch(
    db: &DatabaseConnection,
    key: &SecretKey,
    sync: &SeriesSync,
    claim: &SyncClaim,
    rate_limited: bool,
) -> Result<Result<Vec<Obs>, Outcome>, AppError> {
    let Some(c) = stored(claim) else {
        return Ok(Err(Outcome {
            error: Some("invalid connector".into()),
            ..Outcome::default()
        }));
    };
    if rate_limited {
        return Ok(Err(Outcome::failed(&connectors::Error::RateLimited)));
    }
    let provider = c.kind.provider();
    let secret = if provider.needs_key() {
        match connector_keys::get(db, key, claim.space_id, provider).await? {
            StoredKey::Missing => None,
            StoredKey::Readable(k) => Some(k),
            StoredKey::Unreadable(e) => {
                tracing::error!(
                    space = %claim.space_id, provider = provider.as_str(), error = %format!("{e:#}"),
                    "connector key cannot be decrypted (ANALYSIS__SECRET_KEY changed?): set it again"
                );
                return Ok(Err(Outcome {
                    error: Some(KEY_UNREADABLE.into()),
                    ..Outcome::default()
                }));
            }
        }
    } else {
        None
    };
    let last = points_repo::one(
        db,
        claim.space_id,
        claim.id,
        PointField::Close,
        Period::default(),
        Pick::Last,
    )
    .await?
    .map(|p| Last {
        date: p.ts.date_naive(),
        value: p.value,
    });
    let src = Source {
        connector: &c,
        key: secret.as_deref(),
        bases: &sync.bases,
        last,
    };
    let today = Utc::now().date_naive();
    let window = Window::for_run(today, claim.backfill, last.map(|l| l.date));
    Ok(connectors::fetch(&sync.http, src, window)
        .await
        .map_err(|e| Outcome::failed(&e)))
}

/// The connector of a claim.
fn stored(claim: &SyncClaim) -> Option<Connector> {
    Some(Connector {
        kind: connectors::ConnectorKind::parse(&claim.connector_kind)?,
        params: claim.connector_params.as_object()?.clone(),
        transform: connectors::ConnectorTransform::parse(&claim.connector_transform)?,
    })
}

/// Writes the observations in chunks of [`MAX_WRITE`], each into the series
/// locked by id while the run still owns it (lease and connector version):
/// a series deleted, recreated or given another connector meanwhile gets
/// nothing. A refused chunk ends the run with its error (the chunks before
/// it stay). `on_write` runs after each committed chunk, so the caches learn
/// of it even when a later step fails.
async fn write(
    db: &DatabaseConnection,
    claim: &SyncClaim,
    obs: &[Obs],
    on_write: &(dyn Fn() + Send + Sync),
) -> Result<Outcome, AppError> {
    let mut out = Outcome::default();
    for chunk in obs.chunks(MAX_WRITE) {
        let input = PointsInput {
            points: chunk.iter().map(point).collect(),
        };
        let txn = db.begin().await?;
        let Some(s) = repo::lock_claimed(&txn, claim).await? else {
            out.error = Some(STALE.into());
            break;
        };
        match points::write_locked(&txn, &s, &input).await {
            Ok(w) => {
                txn.commit().await?;
                on_write();
                out.points += u32::try_from(w.written).unwrap_or(u32::MAX);
            }
            Err(e @ (AppError::Validation(_) | AppError::Unprocessable(_))) => {
                out.error = Some(refusal(&e));
                break;
            }
            Err(e) => return Err(e),
        }
    }
    Ok(out)
}

fn point(o: &Obs) -> PointInput {
    PointInput {
        ts: o.date.to_string(),
        value: o.value,
        open: o.ohlc.map(|x| x.open),
        high: o.ohlc.map(|x| x.high),
        low: o.ohlc.map(|x| x.low),
        volume: o.volume,
    }
}

/// A points write's refusal as the stored error (`points[3].low invalid`).
fn refusal(e: &AppError) -> String {
    match e {
        AppError::Validation(fields) => fields
            .iter()
            .map(|(k, v)| format!("{k} {v}"))
            .collect::<Vec<_>>()
            .join(", "),
        AppError::Unprocessable(code) => (*code).to_string(),
        other => other.to_string(),
    }
}

fn truncate(s: &str, max: usize) -> &str {
    match s.char_indices().nth(max) {
        Some((i, _)) => &s[..i],
        None => s,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_fit_their_column() {
        assert_eq!(truncate("abc", 2), "ab");
        assert_eq!(truncate("čřž", 5), "čřž");
        assert_eq!(truncate("čřž", 1), "č");
        let mut v = std::collections::BTreeMap::new();
        v.insert("points[0].low".to_string(), "invalid".to_string());
        assert_eq!(refusal(&AppError::Validation(v)), "points[0].low invalid");
        assert_eq!(
            refusal(&AppError::Unprocessable("too_many_points")),
            "too_many_points"
        );
    }

    #[test]
    fn a_connector_patch_validates() {
        assert_eq!(validate(&Patch::Missing).expect("missing"), None);
        assert_eq!(validate(&Patch::Null).expect("null"), Some(None));
        let bad = ConnectorInput {
            kind: connectors::ConnectorKind::CnbFx,
            params: None,
            transform: None,
        };
        match validate(&Patch::Value(bad)) {
            Err(AppError::Validation(f)) => {
                assert_eq!(f["connector.params.currency"], "required");
            }
            other => panic!("{other:?}"),
        }
    }
}
