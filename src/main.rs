// Modules of the binary only (the CLI's argument types), apart from the
// library's under `src/`.
#[path = "main/space.rs"]
mod space;

use std::future::IntoFuture;

use analysis::app::{self, AppState};
use analysis::blobs::gc;
use analysis::config::{self, Config};
use analysis::openapi::ApiDoc;
use analysis::storage::Storage;
use analysis::{attachments, cleanup, db, ingest, media, migration, shutdown};
use anyhow::{Context, Result, bail};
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
    Space(space::SpaceCommand),
    /// Delete the blobs nothing references (as the daily run does; needs the storage settings).
    Gc {
        /// Only count what would be deleted.
        #[arg(long)]
        dry_run: bool,
    },
    /// Internal: one mermaid diagram (stdin → SVG on stdout) under hard memory / CPU limits;
    /// the server runs it as a child process.
    #[command(hide = true)]
    RenderMermaid {
        #[arg(long)]
        memory_mb: u64,
        #[arg(long)]
        cpu_secs: u64,
    },
    /// Internal: one PDF extraction (the file → markdown + figures on stdout) under hard memory /
    /// CPU limits; the server runs it as a child process.
    #[command(hide = true)]
    ExtractPdf {
        #[arg(long)]
        memory_mb: u64,
        #[arg(long)]
        cpu_secs: u64,
        #[arg(long)]
        id: uuid::Uuid,
        path: std::path::PathBuf,
    },
}

/// Thread stack of the runtime (workers and blocking threads): a backstop for
/// the parsers of untrusted input (feed XML, markdown), whose nesting the
/// ingest converter does not bound itself (the default 2 MiB would abort the
/// process on a stack overflow).
const THREAD_STACK: usize = 16 * 1024 * 1024;

fn main() -> Result<()> {
    let cli = Cli::parse();
    // Before any runtime: its threads would count against the child's address-space limit.
    if let Command::RenderMermaid {
        memory_mb,
        cpu_secs,
    } = cli.command
    {
        std::process::exit(analysis::render::mermaid::child::run(memory_mb, cpu_secs));
    }
    if let Command::ExtractPdf {
        memory_mb,
        cpu_secs,
        id,
        path,
    } = &cli.command
    {
        let code = attachments::pdf::child::run(*id, path, *memory_mb, *cpu_secs);
        std::process::exit(code);
    }
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_stack_size(THREAD_STACK)
        .build()
        .context("build the Tokio runtime")?
        .block_on(run(cli))
}

async fn run(cli: Cli) -> Result<()> {
    match cli.command {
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
            space::run(cmd).await
        }
        Command::Gc { dry_run } => {
            init_tracing();
            collect(dry_run).await
        }
        Command::RenderMermaid { .. } | Command::ExtractPdf { .. } => {
            unreachable!("handled before the runtime starts")
        }
    }
}

async fn collect(dry_run: bool) -> Result<()> {
    let storage = config::storage_from_env()?
        .context("no blob storage configured (ANALYSIS__STORAGE_KIND)")?;
    let storage = Storage::new(&storage)?;
    let url = config::database_url_from_env()?;
    migration::up_locked(db::options(url.expose())).await?;
    let db = db::connect(url.expose()).await?;
    let done = gc::run_now(&db, &storage, dry_run).await;
    db.close().await.context("close the database pool")?;
    let c = done?;
    let verb = if dry_run { "would delete" } else { "deleted" };
    println!(
        "{verb} {} blob rows and {} objects; kept {} objects with a row, {} younger than 24 h, \
         {} other; {} failed to delete",
        c.rows, c.objects, c.kept, c.young, c.other, c.failed
    );
    if c.failed > 0 {
        bail!("{} objects could not be deleted (see the log)", c.failed);
    }
    Ok(())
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
    let mut state = AppState::new(
        db.clone(),
        &cfg.public_url,
        cfg.secret_key.clone(),
        cfg.allow_private_endpoints,
    )?;
    attachments::extract::set_slot_wait(std::time::Duration::from_secs(cfg.extract_slot_wait_secs));
    state.render = std::sync::Arc::new(analysis::render::Renderer::for_this_binary(
        cfg.mermaid_memory_mb,
    )?);
    // PDF extractions run this very binary (`extract-pdf`).
    attachments::pdf::process::set_program(
        std::env::current_exe().context("the path of this binary")?,
    );
    cleanup::spawn(db.clone());
    match &cfg.storage {
        Some(c) => {
            let storage = Storage::new(c)?;
            tracing::info!(kind = storage.kind(), "blob storage");
            media::store::spawn(db.clone(), state.fetcher.clone(), storage.clone());
            let dir = cfg.temp_dir.clone();
            tokio::spawn(async move { attachments::temp::prepare(&dir).await });
            gc::spawn(db.clone(), storage.clone());
            state.storage = Some(storage);
        }
        None => tracing::info!(
            "no blob storage: images of `store` sources are proxied, attachments are off"
        ),
    }
    state.temp_dir = cfg.temp_dir.clone();
    ingest::spawn(
        db.clone(),
        state.fetcher.clone(),
        state.storage.clone(),
        cfg.temp_dir.clone(),
    );
    analysis::domain::series::sync::spawn(state.clone());
    match &cfg.mdcast {
        Some(c) => {
            // Operator-set (in-cluster): not subject to the egress rule of fetched content.
            state.pdf = Some(analysis::mdcast::Renderer::new(c)?);
            tracing::info!(concurrency = c.concurrency, "PDF service");
        }
        None => tracing::info!("no PDF service: share and export PDFs answer 503"),
    }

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
