//! A mailer that records instead of sending (no SMTP server in tests).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use analysis::mail::{Mail, Mailer, SendFuture};

#[derive(Default)]
pub struct Captured {
    sent: Mutex<Vec<Mail>>,
}

impl Captured {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn sent(&self) -> Vec<Mail> {
        self.sent.lock().expect("mail log").clone()
    }

    /// Waits (≤ 2 s) until `n` mails were sent: the app sends in a spawned task.
    pub async fn wait_for(&self, n: usize) -> Vec<Mail> {
        for _ in 0..200 {
            if self.sent().len() >= n {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        self.sent()
    }
}

impl Mailer for Captured {
    fn send(&self, mail: Mail) -> SendFuture<'_> {
        self.sent.lock().expect("mail log").push(mail);
        Box::pin(async { Ok(()) })
    }
}
