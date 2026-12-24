//! A series' connector as the API shows it (phase 12): the stored columns
//! read back as a [`Connector`], its attribution and the sync state; the
//! manual sync's input and answer; the failed series of the work queue.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::repo::SeriesModel;
use crate::connectors::{Attribution, Connector, ConnectorKind, ConnectorTransform};

/// The last and the next sync of a series with a connector.
#[derive(Clone, Debug, PartialEq, Serialize, ToSchema)]
pub struct SyncState {
    /// The next run (daily 23:30 Europe/Prague; at once after a change).
    pub due_at: Option<DateTime<Utc>>,
    /// The next run fetches 10 years.
    pub backfill: bool,
    /// A run holds the series now.
    pub in_progress: bool,
    /// When the last run ended (success or not).
    pub synced_at: Option<DateTime<Utc>>,
    /// Why the last run failed (`key_missing`, `rate_limited`, `HTTP 404` …);
    /// `null`: it succeeded.
    pub error: Option<String>,
    /// Points the last run wrote.
    pub points: Option<u32>,
}

/// The stored connector of `s` (`None`: none, or a row the app cannot read).
pub fn of(s: &SeriesModel) -> Option<Connector> {
    let kind = ConnectorKind::parse(s.connector_kind.as_deref()?)?;
    let params = s.connector_params.as_ref()?.as_object()?.clone();
    let transform = ConnectorTransform::parse(s.connector_transform.as_deref()?)?;
    Some(Connector {
        kind,
        params,
        transform,
    })
}

/// The connector, its attribution and the sync state of `s`.
pub fn view(
    s: &SeriesModel,
    now: DateTime<Utc>,
) -> (Option<Connector>, Option<Attribution>, Option<SyncState>) {
    let Some(c) = of(s) else {
        return (None, None, None);
    };
    let state = SyncState {
        due_at: s.sync_due_at,
        backfill: s.sync_backfill,
        in_progress: s.sync_lease_until.is_some_and(|l| l > now),
        synced_at: s.synced_at,
        error: s.sync_error.clone(),
        points: s.synced_points.and_then(|n| u32::try_from(n).ok()),
    };
    (Some(c.clone()), Some(c.attribution()), Some(state))
}

/// `POST /api/series/{slug}/sync`.
#[derive(Clone, Debug, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SyncInput {
    /// Fetch the full 10 years instead of the last 10 days (default `false`).
    #[serde(default)]
    pub backfill: Option<bool>,
}

/// A sync started: it runs in the background; `GET /api/series/{slug}`
/// shows its outcome (`sync`).
#[derive(Debug, Serialize, ToSchema)]
pub struct SyncStarted {
    pub series: String,
    pub backfill: bool,
}

/// A series whose last sync failed (the work queue).
#[derive(Debug, Serialize, ToSchema)]
pub struct FailedSeries {
    pub slug: String,
    pub error: String,
    pub synced_at: Option<DateTime<Utc>>,
}
