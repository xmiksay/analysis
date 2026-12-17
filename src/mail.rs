//! Outgoing e-mail (invitations only). SMTP is optional: without it the
//! invitation link is only returned to the inviter.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use anyhow::{Context, Result};
use lettre::message::Mailbox;
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};

use crate::config::SmtpConfig;
use crate::space::role::Role;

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
            .context("parse ANALYSIS__SMTP_URL")?
            .build();
        let from = cfg.from.parse().context("parse ANALYSIS__SMTP_FROM")?;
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
    fn smtp_mailer_accepts_a_valid_config() {
        let cfg = SmtpConfig {
            url: crate::config::Secret::new("smtps://u:p@mail.example.com:465"),
            from: "Analysis <noreply@example.com>".into(),
        };
        assert!(SmtpMailer::new(&cfg).is_ok());
    }
}
