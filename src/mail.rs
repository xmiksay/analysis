//! Outgoing e-mail (invitations, the settings' test mail), through the SMTP
//! server of the space. SMTP is optional per space: without it the invitation
//! link is only returned to the inviter. A mailer is built per send from the
//! space row (cheap, and never stale after a settings change).

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use anyhow::{Context, Result};
use lettre::message::Mailbox;
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};

use crate::app::AppState;
use crate::config::Secret;
use crate::crypto::Field;
use crate::entity::space;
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

/// The space's SMTP settings, decrypted; `None` when it has none.
pub fn smtp_of(state: &AppState, space: &space::Model) -> Result<Option<SmtpConfig>> {
    let (Some(sealed), Some(from)) = (&space.smtp_url, &space.smtp_from) else {
        return Ok(None);
    };
    let url = state.key.decrypt(space.id, Field::SmtpUrl, sealed)?;
    Ok(Some(SmtpConfig {
        url: Secret::new(url),
        from: from.clone(),
    }))
}

/// The space's mailer (tests: `AppState::mail_override` in place of SMTP);
/// `None` without SMTP.
pub fn mailer_of(state: &AppState, space: &space::Model) -> Result<Option<Arc<dyn Mailer>>> {
    let Some(cfg) = smtp_of(state, space)? else {
        return Ok(None);
    };
    Ok(Some(match &state.mail_override {
        Some(m) => m.clone(),
        None => Arc::new(SmtpMailer::new(&cfg)?),
    }))
}

/// [`mailer_of`] for background sends: a broken configuration is logged, not returned.
pub fn for_space(state: &AppState, space: &space::Model) -> Option<Arc<dyn Mailer>> {
    mailer_of(state, space).unwrap_or_else(|e| {
        tracing::warn!(space = %space.slug, error = %format!("{e:#}"), "SMTP settings unusable");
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
    transport: AsyncSmtpTransport<Tokio1Executor>,
    from: Mailbox,
}

impl SmtpMailer {
    pub fn new(cfg: &SmtpConfig) -> Result<Self> {
        // The URL carries the password: the error context never includes it.
        let transport = AsyncSmtpTransport::<Tokio1Executor>::from_url(cfg.url.expose())
            .context("parse the SMTP URL")?
            .build();
        let from = cfg.from.parse().context("parse the SMTP sender")?;
        Ok(Self { transport, from })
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
            self.transport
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
        assert!(SmtpMailer::new(&cfg).is_ok());
    }
}
