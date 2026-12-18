use std::future::IntoFuture;
use std::io::IsTerminal;

use analysis::app::{self, AppState};
use analysis::auth::oidc::OidcConfig;
use analysis::blobs::gc;
use analysis::config::{self, CliConfig, Config, Secret};
use analysis::host::Hosts;
use analysis::openapi::ApiDoc;
use analysis::space::access::AccessMode;
use analysis::space::cli;
use analysis::space::role::Role;
use analysis::storage::Storage;
use analysis::{attachments, cleanup, db, ingest, media, migration, shutdown};
use anyhow::{Context, Result};
use clap::{Args, Parser, Subcommand, ValueEnum};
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
    /// Delete the blobs nothing references (as the daily run does; needs the storage settings).
    Gc {
        /// Only count what would be deleted.
        #[arg(long)]
        dry_run: bool,
    },
}

/// The OIDC client secret: a flag (or `OIDC_CLIENT_SECRET`) or, kept out of
/// the shell history, one line on stdin.
#[derive(Args)]
#[group(required = true, multiple = false)]
struct SecretArg {
    /// The client secret (prefer the env variable or --client-secret-stdin).
    #[arg(
        long = "client-secret",
        visible_alias = "oidc-client-secret",
        env = "OIDC_CLIENT_SECRET",
        hide_env_values = true
    )]
    value: Option<String>,
    /// Read the client secret from the first line of stdin (a terminal: prompted, not echoed).
    #[arg(
        long = "client-secret-stdin",
        visible_alias = "oidc-client-secret-stdin"
    )]
    stdin: bool,
}

#[derive(Args)]
struct OidcArgs {
    /// Issuer URL exactly as the provider names itself (https; http only on localhost).
    #[arg(long = "issuer", visible_alias = "oidc-issuer")]
    issuer: String,
    #[arg(long = "client-id", visible_alias = "oidc-client-id")]
    client_id: String,
    #[command(flatten)]
    secret: SecretArg,
    /// Save without fetching the provider's discovery document (offline setup).
    #[arg(long)]
    skip_oidc_check: bool,
}

impl OidcArgs {
    fn config(self) -> Result<OidcConfig> {
        let secret = match self.secret.value {
            Some(v) => v,
            None => read_secret()?,
        };
        Ok(OidcConfig {
            issuer: self.issuer.trim().to_string(),
            client_id: self.client_id,
            client_secret: Secret::new(secret.trim()),
        })
    }
}

/// One line of stdin; typed at a terminal, without echo.
fn read_secret() -> Result<String> {
    if std::io::stdin().is_terminal() {
        return rpassword::prompt_password("OIDC client secret: ")
            .context("read the client secret from the terminal");
    }
    let mut line = String::new();
    std::io::stdin()
        .read_line(&mut line)
        .context("read the client secret from stdin")?;
    Ok(line)
}

#[derive(Clone, Copy, ValueEnum)]
enum ModeArg {
    InviteOnly,
    Open,
    Idp,
}

#[derive(Clone, Copy, ValueEnum)]
enum DefaultRoleArg {
    Viewer,
    Editor,
}

#[derive(Subcommand)]
enum SpaceCommand {
    /// Create a space with its OIDC provider and a pending owner grant.
    Create {
        /// Subdomain label: 3–40 chars of a-z, 0-9, '-'.
        slug: String,
        #[arg(long)]
        name: String,
        /// The first login with this e-mail, verified by the provider, becomes owner.
        #[arg(long)]
        owner_email: String,
        #[command(flatten)]
        oidc: OidcArgs,
    },
    /// Replace a space's OIDC settings (recovery from a broken configuration).
    #[command(subcommand)]
    Oidc(OidcCommand),
    /// Pending owner grants (recovery when no owner can log in): add, list, revoke.
    #[command(subcommand)]
    Owner(OwnerCommand),
    /// The access mode (recovery from a misconfigured policy, e.g. `idp`).
    #[command(subcommand)]
    Mode(ModeCommand),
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

#[derive(Subcommand)]
enum OidcCommand {
    /// Set issuer, client id and secret.
    Set {
        slug: String,
        #[command(flatten)]
        oidc: OidcArgs,
    },
}

#[derive(Subcommand)]
enum OwnerCommand {
    /// The next login with this verified e-mail within 7 days becomes owner (again: renews).
    Add {
        slug: String,
        #[arg(long)]
        email: String,
    },
    /// List the pending owner grants with their expiry.
    List { slug: String },
    /// Delete a pending owner grant.
    Revoke {
        slug: String,
        #[arg(long)]
        email: String,
    },
}

#[derive(Subcommand)]
enum ModeCommand {
    /// Set the access mode (and optionally the open mode's default role and domains).
    Set {
        slug: String,
        #[arg(long, value_enum)]
        mode: ModeArg,
        #[arg(long, value_enum)]
        default_role: Option<DefaultRoleArg>,
        /// Allowed e-mail domain for `open` (repeat; replaces the list). `--allowed-domain ''` clears it.
        #[arg(long = "allowed-domain")]
        allowed_domains: Option<Vec<String>>,
    },
}

/// Thread stack of the runtime (workers and blocking threads): a backstop for
/// the parsers of untrusted input (feed XML, markdown), whose nesting the
/// ingest converter does not bound itself (the default 2 MiB would abort the
/// process on a stack overflow).
const THREAD_STACK: usize = 16 * 1024 * 1024;

fn main() -> Result<()> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_stack_size(THREAD_STACK)
        .build()
        .context("build the Tokio runtime")?
        .block_on(run())
}

async fn run() -> Result<()> {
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
        Command::Gc { dry_run } => {
            init_tracing();
            collect(dry_run).await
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
         {} other",
        c.rows, c.objects, c.kept, c.young, c.other
    );
    Ok(())
}

async fn space(cmd: SpaceCommand) -> Result<()> {
    let cfg = CliConfig::from_env()?;
    migration::up_locked(db::options(cfg.database_url.expose())).await?;
    let db = db::connect(cfg.database_url.expose()).await?;
    let hosts = Hosts::new(&cfg.public_url);
    let key = &cfg.secret_key;
    let private = cfg.allow_private_endpoints;
    let out = match cmd {
        SpaceCommand::Create {
            slug,
            name,
            owner_email,
            oidc,
        } => {
            let skip = oidc.skip_oidc_check;
            let oidc = oidc.config()?;
            let new = cli::NewSpace {
                slug: &slug,
                name: &name,
                oidc: &oidc,
                owner_email: &owner_email,
                skip_oidc_check: skip,
                allow_private_endpoints: private,
            };
            cli::create(&db, &hosts, key, new).await
        }
        SpaceCommand::Oidc(OidcCommand::Set { slug, oidc }) => {
            let skip = oidc.skip_oidc_check;
            let oidc = oidc.config()?;
            let set = cli::SetOidc {
                slug: &slug,
                oidc: &oidc,
                skip_oidc_check: skip,
                allow_private_endpoints: private,
            };
            cli::set_oidc(&db, &hosts, key, set).await
        }
        SpaceCommand::Owner(OwnerCommand::Add { slug, email }) => {
            cli::add_owner(&db, &slug, &email).await
        }
        SpaceCommand::Owner(OwnerCommand::List { slug }) => cli::list_owners(&db, &slug).await,
        SpaceCommand::Owner(OwnerCommand::Revoke { slug, email }) => {
            cli::revoke_owner(&db, &slug, &email).await
        }
        SpaceCommand::Mode(ModeCommand::Set {
            slug,
            mode,
            default_role,
            allowed_domains,
        }) => {
            let mode = match mode {
                ModeArg::InviteOnly => AccessMode::InviteOnly,
                ModeArg::Open => AccessMode::Open,
                ModeArg::Idp => AccessMode::Idp,
            };
            let role = default_role.map(|r| match r {
                DefaultRoleArg::Viewer => Role::Viewer,
                DefaultRoleArg::Editor => Role::Editor,
            });
            let domains =
                allowed_domains.map(|d| d.into_iter().filter(|d| !d.trim().is_empty()).collect());
            cli::set_mode(&db, &slug, mode, role, domains).await
        }
        SpaceCommand::List => cli::list(&db).await,
        SpaceCommand::Delete { slug, yes } => cli::delete(&db, &slug, yes).await,
    };
    db.close().await.context("close the database pool")?;
    print!("{}", out?);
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
    cleanup::spawn(db.clone());
    match &cfg.storage {
        Some(c) => {
            let storage = Storage::new(c)?;
            tracing::info!(kind = storage.kind(), "blob storage");
            media::store::spawn(db.clone(), state.fetcher.clone(), storage.clone());
            attachments::extract::spawn(db.clone(), storage.clone(), std::env::temp_dir());
            gc::spawn(db.clone(), storage.clone());
            state.storage = Some(storage);
        }
        None => tracing::info!(
            "no blob storage: images of `store` sources are proxied, attachments are off"
        ),
    }
    ingest::spawn(db.clone(), state.fetcher.clone(), state.storage.clone());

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
