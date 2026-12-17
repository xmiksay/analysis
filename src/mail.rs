//! Outgoing e-mail (invitations, the settings' test mail), through the SMTP
//! server of the space. SMTP is optional per space: without it the invitation
//! link is only returned to the inviter. A mailer is built per send from the
//! space row (cheap, and never stale after a settings change); the SMTP host is
//! an owner-controlled endpoint, checked by [`egress::check_host`] before the
//! transport is built.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use anyhow::{Context, Result};
use lettre::message::Mailbox;
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};

use crate::app::AppState;
use crate::config::Secret;
use crate::crypto::{Field, open_space_secret};
use crate::egress;
use crate::error::AppError;
use crate::space::repo::SpaceModel;
use crate::space::role::Role;

/// A space's outgoing mail settings.
#[derive(Clone, Debug)]
pub struct SmtpConfig {
    /// `smtp://` or `smtps://user:pass@host:port` (lettre's URL format).
    pub url: Secret,
    /// `Analysis <noreply@example.com>` or a bare address.
    pub from: String,
}

/// Shape checks of an SMTP URL (`smtp://` / `smtps://` with a host).
pub fn url_is_valid(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|u| matches!(u.scheme(), "smtp" | "smtps") && u.has_host())
}

/// A sender address, `Name <a@b.c>` or `a@b.c`.
pub fn from_is_valid(from: &str) -> bool {
    from.parse::<Mailbox>().is_ok()
}

/// The space's SMTP settings, decrypted (a lost key: 503); `None` when it has none.
pub fn smtp_of(state: &AppState, space: &SpaceModel) -> Result<Option<SmtpConfig>, AppError> {
    let (Some(sealed), Some(from)) = (&space.smtp_url, &space.smtp_from) else {
        return Ok(None);
    };
    let url = open_space_secret(&state.key, space, Field::SmtpUrl, sealed)?;
    Ok(Some(SmtpConfig {
        url: Secret::new(url),
        from: from.clone(),
    }))
}

/// The space's mailer (tests: `AppState::mail_override` in place of SMTP);
/// `None` without SMTP.
pub fn mailer_of(
    state: &AppState,
    space: &SpaceModel,
) -> Result<Option<Arc<dyn Mailer>>, AppError> {
    let Some(cfg) = smtp_of(state, space)? else {
        return Ok(None);
    };
    Ok(Some(match &state.mail_override {
        Some(m) => m.clone(),
        None => Arc::new(SmtpMailer::new(&cfg, state.allow_private_endpoints)?),
    }))
}

/// [`mailer_of`] for background sends: a broken configuration is logged, not returned.
pub fn for_space(state: &AppState, space: &SpaceModel) -> Option<Arc<dyn Mailer>> {
    mailer_of(state, space).unwrap_or_else(|e| {
        tracing::warn!(space = %space.slug, error = %e, "SMTP settings unusable");
        None
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mail {
    pub to: String,
    pub subject: String,
    pub body: String,
}

pub type SendFuture<'a> = Pin<Box<dyn Future<Output = Result<()>> + Send + 'a>>;

/// A mail transport; tests plug in a capturing one.
pub trait Mailer: Send + Sync {
    fn send(&self, mail: Mail) -> SendFuture<'_>;
}

pub struct SmtpMailer {
    url: Secret,
    from: Mailbox,
    allow_private: bool,
}

/// `(host, port)` of an SMTP URL to resolve (the port only completes the lookup).
fn smtp_host(raw: &str) -> Result<(String, u16)> {
    // The URL carries the password: the error context never includes it.
    let url = url::Url::parse(raw).context("parse the SMTP URL")?;
    let host = match url.host().context("SMTP URL without host")? {
        url::Host::Domain(d) => d.to_string(),
        url::Host::Ipv4(ip) => ip.to_string(),
        url::Host::Ipv6(ip) => ip.to_string(),
    };
    Ok((host, url.port().unwrap_or(25)))
}

impl SmtpMailer {
    /// `allow_private`: `ANALYSIS__ALLOW_PRIVATE_ENDPOINTS`.
    pub fn new(cfg: &SmtpConfig, allow_private: bool) -> Result<Self> {
        Ok(Self {
            url: cfg.url.clone(),
            from: cfg.from.parse().context("parse the SMTP sender")?,
            allow_private,
        })
    }

    async fn transport(&self) -> Result<AsyncSmtpTransport<Tokio1Executor>> {
        let (host, port) = smtp_host(self.url.expose())?;
        egress::check_host(&host, port, self.allow_private)
            .await
            .context("SMTP host refused")?;
        Ok(
            AsyncSmtpTransport::<Tokio1Executor>::from_url(self.url.expose())
                .context("parse the SMTP URL")?
                .build(),
        )
    }
}

impl Mailer for SmtpMailer {
    fn send(&self, mail: Mail) -> SendFuture<'_> {
        Box::pin(async move {
            let to: Mailbox = mail.to.parse().context("recipient address")?;
            let message = Message::builder()
                .from(self.from.clone())
                .to(to)
                .subject(mail.subject)
                .body(mail.body)
                .context("build the message")?;
            self.transport()
                .await?
                .send(message)
                .await
                .context("SMTP delivery")?;
            Ok(())
        })
    }
}

/// Sends in a spawned task: the request never waits for SMTP, a failure is logged.
pub fn send_in_background(mailer: Option<Arc<dyn Mailer>>, mail: Mail) {
    let Some(mailer) = mailer else { return };
    tokio::spawn(async move {
        // Recipient addresses are personal data: only at DEBUG.
        let to = mail.to.clone();
        match mailer.send(mail).await {
            Ok(()) => tracing::debug!(%to, "invitation e-mail sent"),
            Err(e) => {
                tracing::debug!(%to, "invitation e-mail failed");
                tracing::warn!(error = %format!("{e:#}"), "invitation e-mail failed");
            }
        }
    });
}

fn role_cs(role: Role) -> &'static str {
    match role {
        Role::Viewer => "čtenář",
        Role::Editor => "editor",
        Role::Admin => "správce",
        Role::Owner => "vlastník",
    }
}

/// One bilingual (cs + en) message: the recipient's language is unknown.
pub fn invitation(to: &str, space_name: &str, role: Role, url: &str) -> Mail {
    Mail {
        to: to.to_string(),
        subject: format!("Pozvánka do prostoru {space_name} / Invitation to {space_name}"),
        body: format!(
            "Dobrý den,\n\n\
             byli jste pozváni do prostoru „{space_name}“ v aplikaci Analysis s rolí {}.\n\
             Pozvánku přijmete po přihlášení na tomto odkazu (platí 7 dní, jen jednou):\n\n\
             {url}\n\n\
             ---\n\n\
             Hello,\n\n\
             you have been invited to the space \"{space_name}\" in Analysis as {}.\n\
             Log in and accept the invitation at this link (valid for 7 days, single use):\n\n\
             {url}\n",
            role_cs(role),
            role.as_str(),
        ),
    }
}

/// The settings page's "send test e-mail" message.
pub fn test_mail(to: &str, space_name: &str) -> Mail {
    Mail {
        to: to.to_string(),
        subject: format!("Testovací e-mail / Test e-mail — {space_name}"),
        body: format!(
            "Testovací e-mail z prostoru „{space_name}“ v aplikaci Analysis: SMTP funguje.\n\n\
             ---\n\n\
             Test e-mail from the space \"{space_name}\" in Analysis: SMTP works.\n"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invitation_is_bilingual_and_carries_the_link() {
        let m = invitation("a@example.com", "Acme", Role::Admin, "https://x/invite/t");
        assert_eq!(m.to, "a@example.com");
        assert!(m.subject.contains("Pozvánka") && m.subject.contains("Invitation"));
        assert!(m.body.contains("správce") && m.body.contains(" as admin"));
        assert_eq!(m.body.matches("https://x/invite/t").count(), 2);
    }

    #[test]
    fn test_mail_is_bilingual() {
        let m = test_mail("a@example.com", "Acme");
        assert_eq!(m.to, "a@example.com");
        assert!(m.subject.contains("Acme") && m.body.contains("Testovací"));
    }

    #[test]
    fn smtp_shapes() {
        assert!(url_is_valid("smtps://u:p@mail.example.com:465"));
        assert!(url_is_valid("smtp://mail.example.com"));
        for bad in ["imap://mail.example.com", "smtp:", "mail.example.com"] {
            assert!(!url_is_valid(bad), "{bad}");
        }
        assert!(from_is_valid("Analysis <noreply@example.com>"));
        assert!(!from_is_valid("not an address"));
    }

    #[test]
    fn smtp_mailer_accepts_a_valid_config() {
        let cfg = SmtpConfig {
            url: Secret::new("smtps://u:p@mail.example.com:465"),
            from: "Analysis <noreply@example.com>".into(),
        };
        assert!(SmtpMailer::new(&cfg, false).is_ok());
    }

    #[test]
    fn smtp_host_and_port() {
        let h = |u| smtp_host(u).expect("host");
        assert_eq!(
            h("smtps://u:p@mail.example.com:465"),
            ("mail.example.com".into(), 465)
        );
        assert_eq!(h("smtp://127.0.0.1"), ("127.0.0.1".into(), 25));
        assert_eq!(h("smtp://[::1]:2525"), ("::1".into(), 2525));
    }

    #[tokio::test]
    async fn a_loopback_smtp_host_is_refused_before_connecting() {
        let cfg = SmtpConfig {
            url: Secret::new("smtp://u:p@127.0.0.1:1"),
            from: "a@example.com".into(),
        };
        let mailer = SmtpMailer::new(&cfg, false).expect("mailer");
        let e = mailer
            .send(test_mail("b@example.com", "Acme"))
            .await
            .expect_err("refused");
        let e = format!("{e:#}");
        assert!(e.contains("SMTP host refused"), "{e}");
        assert!(!e.contains("u:p"), "{e}");
    }
}
