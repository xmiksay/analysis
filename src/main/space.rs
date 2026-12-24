//! `analysis space …`: the arguments and their dispatch to
//! [`analysis::space::cli`].

use std::io::IsTerminal;

use analysis::auth::oidc::OidcConfig;
use analysis::config::{CliConfig, Secret};
use analysis::host::Hosts;
use analysis::space::access::AccessMode;
use analysis::space::cli;
use analysis::space::role::Role;
use analysis::{db, migration};
use anyhow::{Context, Result};
use clap::{Args, Subcommand, ValueEnum};

/// The OIDC client secret: a flag (or `OIDC_CLIENT_SECRET`) or, kept out of
/// the shell history, one line on stdin.
#[derive(Args)]
#[group(required = true, multiple = false)]
pub struct SecretArg {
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
pub struct OidcArgs {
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
            None => read_secret("OIDC client secret")?,
        };
        Ok(OidcConfig {
            issuer: self.issuer.trim().to_string(),
            client_id: self.client_id,
            client_secret: Secret::new(secret.trim()),
        })
    }
}

/// One line of stdin; typed at a terminal, without echo.
fn read_secret(what: &str) -> Result<String> {
    if std::io::stdin().is_terminal() {
        return rpassword::prompt_password(format!("{what}: "))
            .with_context(|| format!("read the {what} from the terminal"));
    }
    let mut line = String::new();
    std::io::stdin()
        .read_line(&mut line)
        .with_context(|| format!("read the {what} from stdin"))?;
    Ok(line)
}

#[derive(Clone, Copy, ValueEnum)]
pub enum ModeArg {
    InviteOnly,
    Open,
    Idp,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum DefaultRoleArg {
    Viewer,
    Editor,
}

#[derive(Subcommand)]
pub enum SpaceCommand {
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
    /// API keys of the series connector providers (fred, arad, tiingo, twelvedata).
    #[command(subcommand)]
    ConnectorKey(ConnectorKeyCommand),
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
pub enum OidcCommand {
    /// Set issuer, client id and secret.
    Set {
        slug: String,
        #[command(flatten)]
        oidc: OidcArgs,
    },
}

#[derive(Subcommand)]
pub enum OwnerCommand {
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
pub enum ConnectorKeyCommand {
    /// Store (or replace) a provider's key, read from stdin (kept out of the shell history).
    Set {
        slug: String,
        /// fred, arad, tiingo or twelvedata.
        provider: String,
        /// Read the key from the first line of stdin (a terminal: prompted, not echoed).
        #[arg(long, required = true)]
        stdin: bool,
    },
    /// Delete a provider's key (its series then fail with `key_missing`).
    Unset { slug: String, provider: String },
    /// The providers with a key (never the keys).
    List { slug: String },
}

#[derive(Subcommand)]
pub enum ModeCommand {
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

/// Runs a `space` subcommand.
pub async fn run(cmd: SpaceCommand) -> Result<()> {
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
        SpaceCommand::ConnectorKey(ConnectorKeyCommand::Set { slug, provider, .. }) => {
            let secret = read_secret("API key")?;
            cli::set_connector_key(&db, key, &slug, &provider, &secret).await
        }
        SpaceCommand::ConnectorKey(ConnectorKeyCommand::Unset { slug, provider }) => {
            cli::unset_connector_key(&db, &slug, &provider).await
        }
        SpaceCommand::ConnectorKey(ConnectorKeyCommand::List { slug }) => {
            cli::list_connector_keys(&db, &slug).await
        }
        SpaceCommand::List => cli::list(&db).await,
        SpaceCommand::Delete { slug, yes } => cli::delete(&db, &slug, yes).await,
    };
    db.close().await.context("close the database pool")?;
    print!("{}", out?);
    Ok(())
}
