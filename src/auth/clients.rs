//! One OIDC client per space, cached with its discovery document and JWKS.
//!
//! An entry remembers the settings it was built from (issuer, client id and
//! the stored ciphertext of the secret, which changes on every save: random
//! nonce). Each use compares them with the space row the request just read, so
//! a change — saved by this process or another replica — rebuilds the client.
//! An entry of a space that no longer exists is evicted when its slug is looked
//! up and not found, or is taken by another space.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use anyhow::Context as _;
use uuid::Uuid;

use crate::auth::oidc::{Oidc, OidcConfig};
use crate::config::Secret;
use crate::crypto::{Field, SecretKey, open_space_secret};
use crate::error::AppError;
use crate::host::Hosts;
use crate::space::repo::SpaceModel;

/// The redirect URI of a space, to be registered at its provider.
pub fn redirect_uri(hosts: &Hosts, slug: &str) -> String {
    format!("{}/api/auth/callback", hosts.space_url(slug))
}

/// The space's OIDC settings with the client secret decrypted (a lost key: 503).
pub fn config_of(space: &SpaceModel, key: &SecretKey) -> Result<OidcConfig, AppError> {
    Ok(OidcConfig {
        issuer: space.oidc_issuer.clone(),
        client_id: space.oidc_client_id.clone(),
        client_secret: Secret::new(open_space_secret(
            key,
            space,
            Field::OidcClientSecret,
            &space.oidc_client_secret,
        )?),
    })
}

#[derive(PartialEq, Eq)]
struct Fingerprint {
    slug: String,
    issuer: String,
    client_id: String,
    sealed_secret: Vec<u8>,
}

impl Fingerprint {
    fn of(space: &SpaceModel) -> Self {
        Self {
            slug: space.slug.clone(),
            issuer: space.oidc_issuer.clone(),
            client_id: space.oidc_client_id.clone(),
            sealed_secret: space.oidc_client_secret.clone(),
        }
    }
}

#[derive(Default)]
pub struct Clients {
    map: Mutex<HashMap<Uuid, (Fingerprint, Arc<Oidc>)>>,
}

impl Clients {
    /// The client of `space` as the row describes it now; `allow_private`:
    /// `ANALYSIS__ALLOW_PRIVATE_ENDPOINTS`.
    pub fn get(
        &self,
        space: &SpaceModel,
        key: &SecretKey,
        hosts: &Hosts,
        allow_private: bool,
    ) -> Result<Arc<Oidc>, AppError> {
        let fp = Fingerprint::of(space);
        if let Some((cached, oidc)) = self.lock().get(&space.id)
            && *cached == fp
        {
            return Ok(oidc.clone());
        }
        let oidc = Oidc::new(
            config_of(space, key)?,
            redirect_uri(hosts, &space.slug),
            allow_private,
        )
        .context("build the OIDC client")?;
        let oidc = Arc::new(oidc);
        let mut map = self.lock();
        // A deleted space whose slug was taken again.
        map.retain(|id, (cached, _)| *id == space.id || cached.slug != space.slug);
        map.insert(space.id, (fp, oidc.clone()));
        Ok(oidc)
    }

    /// Drops the cached client (settings changed, space deleted).
    pub fn forget(&self, space_id: Uuid) {
        self.lock().remove(&space_id);
    }

    /// Drops the client of `slug`, looked up and not found (deleted, e.g. by the CLI).
    pub fn forget_slug(&self, slug: &str) {
        self.lock().retain(|_, (cached, _)| cached.slug != slug);
    }

    pub fn len(&self) -> usize {
        self.lock().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<Uuid, (Fingerprint, Arc<Oidc>)>> {
        // A panic while holding the lock leaves only a cache behind: keep using it.
        self.map.lock().unwrap_or_else(|e| e.into_inner())
    }
}
