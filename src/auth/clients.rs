//! One OIDC client per space, cached with its discovery document and JWKS.
//!
//! An entry remembers the settings it was built from (issuer, client id and
//! the stored ciphertext of the secret, which changes on every save: random
//! nonce). Each use compares them with the space row the request just read, so
//! a change — saved by this process or another replica — rebuilds the client.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use anyhow::Result;
use uuid::Uuid;

use crate::auth::oidc::{Oidc, OidcConfig};
use crate::config::Secret;
use crate::crypto::{Field, SecretKey};
use crate::entity::space;
use crate::host::Hosts;

/// The redirect URI of a space, to be registered at its provider.
pub fn redirect_uri(hosts: &Hosts, slug: &str) -> String {
    format!("{}/api/auth/callback", hosts.space_url(slug))
}

/// The space's OIDC settings with the client secret decrypted.
pub fn config_of(space: &space::Model, key: &SecretKey) -> Result<OidcConfig> {
    Ok(OidcConfig {
        issuer: space.oidc_issuer.clone(),
        client_id: space.oidc_client_id.clone(),
        client_secret: Secret::new(key.decrypt(
            space.id,
            Field::OidcClientSecret,
            &space.oidc_client_secret,
        )?),
    })
}

#[derive(PartialEq, Eq)]
struct Fingerprint {
    issuer: String,
    client_id: String,
    sealed_secret: Vec<u8>,
}

impl Fingerprint {
    fn of(space: &space::Model) -> Self {
        Self {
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
    /// The client of `space` as the row describes it now.
    pub fn get(&self, space: &space::Model, key: &SecretKey, hosts: &Hosts) -> Result<Arc<Oidc>> {
        let fp = Fingerprint::of(space);
        if let Some((cached, oidc)) = self.lock().get(&space.id)
            && *cached == fp
        {
            return Ok(oidc.clone());
        }
        let oidc = Arc::new(Oidc::new(
            config_of(space, key)?,
            redirect_uri(hosts, &space.slug),
        )?);
        self.lock().insert(space.id, (fp, oidc.clone()));
        Ok(oidc)
    }

    /// Drops the cached client (settings changed, space deleted).
    pub fn forget(&self, space_id: Uuid) {
        self.lock().remove(&space_id);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<Uuid, (Fingerprint, Arc<Oidc>)>> {
        // A panic while holding the lock leaves only a cache behind: keep using it.
        self.map.lock().unwrap_or_else(|e| e.into_inner())
    }
}
