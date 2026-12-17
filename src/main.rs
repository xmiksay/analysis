use std::future::IntoFuture;

use analysis::app::{self, AppState};
use analysis::config::{self, Config};
use analysis::openapi::ApiDoc;
use analysis::{db, migration, shutdown};
use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use tokio::sync::oneshot;
use tracing_subscriber::EnvFilter;
use utoipa::OpenApi;

#[derive(Parser)]
#[command(
    name = "analysis",
    version,
    about = "Analysis — topic analysis storage"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Apply pending migrations, then serve the API and the SPA.
    Serve,
    /// Apply pending migrations and exit.
    Migrate,
    /// Print the OpenAPI document (as served at /api/openapi.json) to stdout.
    Openapi,
}

#[tokio::main]
async fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Serve => {
            init_tracing();
            serve().await
        }
        Command::Migrate => {
            init_tracing();
            migrate().await
        }
        // stdout carries the document: no logger, so no log line can mix into it.
        Command::Openapi => {
            let json = ApiDoc::openapi()
                .to_pretty_json()
                .context("serialize the OpenAPI document")?;
            println!("{json}");
            Ok(())
        }
    }
}

fn init_tracing() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(app::DEFAULT_LOG)),
        )
        .init();
}

async fn migrate() -> Result<()> {
    migration::up_locked(db::options(&config::database_url_from_env()?)).await?;
    tracing::info!("migrations applied");
    Ok(())
}

async fn serve() -> Result<()> {
    let cfg = Config::from_env()?;
    migration::up_locked(db::options(&cfg.database_url)).await?;
    let db = db::connect(&cfg.database_url).await?;

    let listener = tokio::net::TcpListener::bind(cfg.listen)
        .await
        .with_context(|| format!("bind {}", cfg.listen))?;
    tracing::info!(listen = %cfg.listen, public_url = %cfg.public_url, "serving");

    let app = app::router(AppState { db: db.clone() });
    let (signalled_tx, signalled_rx) = oneshot::channel();
    let server = axum::serve(listener, app).with_graceful_shutdown(async move {
        shutdown::signal().await;
        // The receiver lives until `bounded` returns; nothing to do if it is gone.
        let _ = signalled_tx.send(());
    });
    match shutdown::bounded(server.into_future(), signalled_rx, shutdown::DRAIN).await {
        Some(served) => served.context("serve HTTP")?,
        None => tracing::warn!(
            drain_secs = shutdown::DRAIN.as_secs(),
            "in-flight requests did not finish in time, dropping them"
        ),
    }

    tracing::info!("shut down");
    db.close().await.context("close the database pool")
}
