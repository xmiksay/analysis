use std::future::IntoFuture;
use std::sync::Arc;

use analysis::app::{self, AppState};
use analysis::config::{self, CliConfig, Config, SmtpConfig};
use analysis::host::Hosts;
use analysis::mail::{Mailer, SmtpMailer};
use analysis::openapi::ApiDoc;
use analysis::space::cli;
use analysis::{cleanup, db, migration, shutdown};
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
    /// Manage spaces (the only way to create one).
    #[command(subcommand)]
    Space(SpaceCommand),
}

#[derive(Subcommand)]
enum SpaceCommand {
    /// Create a space and an owner invitation (link printed, e-mailed with SMTP).
    Create {
        /// Subdomain label: 3–40 chars of a-z, 0-9, '-'.
        slug: String,
        #[arg(long)]
        name: String,
        #[arg(long)]
        owner_email: String,
    },
    /// List spaces.
    List,
    /// Delete a space with all its data.
    Delete {
        slug: String,
        /// Confirm the deletion.
        #[arg(long)]
        yes: bool,
    },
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
        Command::Space(cmd) => {
            init_tracing();
            space(cmd).await
        }
    }
}

async fn space(cmd: SpaceCommand) -> Result<()> {
    let cfg = CliConfig::from_env()?;
    migration::up_locked(db::options(cfg.database_url.expose())).await?;
    let db = db::connect(cfg.database_url.expose()).await?;
    let out = match cmd {
        SpaceCommand::Create {
            slug,
            name,
            owner_email,
        } => {
            let mailer = mailer(cfg.smtp.as_ref())?;
            let hosts = Hosts::new(&cfg.public_url);
            cli::create(&db, &hosts, mailer.as_deref(), &slug, &name, &owner_email).await
        }
        SpaceCommand::List => cli::list(&db).await,
        SpaceCommand::Delete { slug, yes } => cli::delete(&db, &slug, yes).await,
    };
    db.close().await.context("close the database pool")?;
    print!("{}", out?);
    Ok(())
}

fn mailer(smtp: Option<&SmtpConfig>) -> Result<Option<Arc<dyn Mailer>>> {
    Ok(match smtp {
        Some(cfg) => Some(Arc::new(SmtpMailer::new(cfg)?)),
        None => None,
    })
}

fn init_tracing() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(app::DEFAULT_LOG)),
        )
        .init();
}

async fn migrate() -> Result<()> {
    migration::up_locked(db::options(config::database_url_from_env()?.expose())).await?;
    tracing::info!("migrations applied");
    Ok(())
}

async fn serve() -> Result<()> {
    let cfg = Config::from_env()?;
    migration::up_locked(db::options(cfg.database_url.expose())).await?;
    let db = db::connect(cfg.database_url.expose()).await?;
    let state = AppState::new(
        db.clone(),
        &cfg.public_url,
        cfg.oidc.clone(),
        mailer(cfg.smtp.as_ref())?,
    )?;
    cleanup::spawn(db.clone());

    let listener = tokio::net::TcpListener::bind(cfg.listen)
        .await
        .with_context(|| format!("bind {}", cfg.listen))?;
    tracing::info!(listen = %cfg.listen, public_url = %cfg.public_url, "serving");

    let app = app::router(state);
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
