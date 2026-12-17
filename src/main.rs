use analysis::app::{self, AppState};
use analysis::config::{self, Config};
use analysis::db;
use analysis::migration::{Migrator, MigratorTrait};
use analysis::openapi::ApiDoc;
use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use tracing_subscriber::EnvFilter;
use utoipa::OpenApi;

const DEFAULT_LOG: &str = "analysis=info,tower_http=info,sea_orm_migration=info";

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
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(DEFAULT_LOG)),
        )
        .init();
}

async fn migrate() -> Result<()> {
    let db = db::connect(&config::database_url_from_env()?).await?;
    Migrator::up(&db, None).await.context("apply migrations")?;
    tracing::info!("migrations applied");
    db.close().await.context("close the database pool")
}

async fn serve() -> Result<()> {
    let cfg = Config::from_env()?;
    let db = db::connect(&cfg.database_url).await?;
    Migrator::up(&db, None).await.context("apply migrations")?;

    let listener = tokio::net::TcpListener::bind(cfg.listen)
        .await
        .with_context(|| format!("bind {}", cfg.listen))?;
    tracing::info!(listen = %cfg.listen, public_url = %cfg.public_url, "serving");

    let app = app::router(AppState { db: db.clone() });
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .context("serve HTTP")?;

    tracing::info!("shut down");
    db.close().await.context("close the database pool")
}

/// Resolves on SIGINT (Ctrl-C) or SIGTERM (k8s pod stop); in-flight requests
/// then finish before `serve` returns.
async fn shutdown_signal() {
    let interrupt = async {
        if let Err(e) = tokio::signal::ctrl_c().await {
            tracing::error!(error = %e, "listen for SIGINT");
            std::future::pending::<()>().await;
        }
    };
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(e) => {
                tracing::error!(error = %e, "listen for SIGTERM");
                std::future::pending::<()>().await;
            }
        }
    };
    tokio::select! {
        () = interrupt => tracing::info!("SIGINT received, shutting down"),
        () = terminate => tracing::info!("SIGTERM received, shutting down"),
    }
}
