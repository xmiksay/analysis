//! The series sync worker (phase 12), started by `serve` like the feed
//! poller: one loop per connector provider, every [`TICK`] claiming that
//! provider's due series one by one (`sync_due_at <= now()`, leased for
//! [`SYNC_LEASE`]) and running each ([`service::sync::run`]) until none is
//! due. A provider's `429` makes its remaining series of the round fail
//! with `rate_limited` (due again the next day) without asking it again.
//! A manual sync ([`start`]) takes the same lease and gates. Tests drive
//! [`run_due`] and [`start`], never the loops.
//!
//! [`SYNC_LEASE`]: crate::domain::series::service::sync::SYNC_LEASE
//! [`service::sync::run`]: crate::domain::series::service::sync::run

pub mod http;

use std::sync::Arc;
use std::time::Duration;

use tokio::time::MissedTickBehavior;
use uuid::Uuid;

use self::http::{Gated, Pauses};
use super::connector::SyncStarted;
use super::service::sync as service;
use crate::app::AppState;
use crate::connectors::{Bases, Provider};
use crate::domain::series::repo::sync::SyncClaim;
use crate::error::AppError;
use crate::ingest::Fetcher;

pub const TICK: Duration = Duration::from_secs(60);

/// The connectors' HTTP and base URLs (cheap to clone; clones share the gates).
#[derive(Clone, Debug)]
pub struct SeriesSync {
    pub(crate) http: Gated,
    pub bases: Arc<Bases>,
}

impl SeriesSync {
    pub fn new(fetcher: Fetcher, bases: Bases, pauses: Pauses) -> Self {
        Self {
            http: Gated::new(fetcher, pauses),
            bases: Arc::new(bases),
        }
    }
}

/// Runs a claimed series; each committed chunk of points drops its charts
/// and snapshots at once (also when a later step of the run fails).
async fn run(state: &AppState, claim: &SyncClaim, rate_limited: bool) -> Result<bool, AppError> {
    let space = claim.space_id;
    let changed = || state.series_changed(space);
    let out = service::run(
        &state.db,
        &state.key,
        &state.series_sync,
        claim,
        rate_limited,
        &changed,
    )
    .await?;
    Ok(out.rate_limited)
}

/// Syncs the due series of `provider` until none is left; the number run.
pub async fn run_due(state: &AppState, provider: Provider) -> Result<usize, AppError> {
    let (mut n, mut limited) = (0, false);
    while let Some(claim) = service::claim_due(&state.db, provider).await? {
        n += 1;
        limited |= run(state, &claim, limited).await?;
    }
    Ok(n)
}

/// Starts a manual sync of the series (409 `sync_in_progress`, 422
/// `connector_required`); it runs in the background.
pub async fn start(
    state: &AppState,
    space_id: Uuid,
    slug: &str,
    backfill: bool,
) -> Result<SyncStarted, AppError> {
    let claim = service::claim(&state.db, space_id, slug, backfill).await?;
    let started = SyncStarted {
        series: claim.slug.clone(),
        backfill: claim.backfill,
    };
    let state = state.clone();
    tokio::spawn(async move {
        // The lease runs out and the worker takes the series again.
        if let Err(e) = run(&state, &claim, false).await {
            tracing::warn!(series = %claim.id, error = %e, "manual sync not recorded");
        }
    });
    Ok(started)
}

/// Starts one loop per provider.
pub fn spawn(state: AppState) {
    for provider in Provider::ALL {
        let state = state.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(TICK);
            tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
            loop {
                tick.tick().await;
                if let Err(e) = run_due(&state, provider).await {
                    tracing::warn!(provider = provider.as_str(), error = %e, "series sync round failed");
                }
            }
        });
    }
}
