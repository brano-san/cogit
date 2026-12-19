//! The one place in the application that opens an HTTP connection (doc/12-risks.md, R-67).

use crate::identity::gravatar_url;
use crate::queue::{Fetched, Source};
use std::io::Read as _;
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(5);
const SIZE: u32 = 64;
/// A 64×64 PNG is a few kilobytes; anything larger is not an avatar.
const MAX_BYTES: u64 = 512 * 1024;

pub struct Gravatar {
    proxy: fn() -> Option<String>,
    agent: parking_lot::Mutex<Option<(Option<String>, ureq::Agent)>>,
}

impl std::fmt::Debug for Gravatar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Gravatar").finish_non_exhaustive()
    }
}

impl Default for Gravatar {
    fn default() -> Self {
        Self::new()
    }
}

impl Gravatar {
    pub fn new() -> Self {
        Self::with_proxy(|| None)
    }

    pub fn with_proxy(proxy: fn() -> Option<String>) -> Self {
        Self {
            proxy,
            agent: parking_lot::Mutex::new(None),
        }
    }

    fn agent(&self) -> Option<ureq::Agent> {
        let target = (self.proxy)();
        let mut cached = self.agent.lock();
        if let Some((old, agent)) = cached.as_ref()
            && old == &target
        {
            return Some(agent.clone());
        }
        let proxy = match target.as_deref() {
            None => ureq::Proxy::try_from_env(),
            Some("") => None,
            Some(url) => Some(
                ureq::Proxy::new(url)
                    .inspect_err(|_| tracing::error!("invalid avatar proxy"))
                    .ok()?,
            ),
        };
        let config = ureq::Agent::config_builder()
            .proxy(proxy)
            .timeout_global(Some(TIMEOUT))
            .user_agent(concat!("cogit/", env!("CARGO_PKG_VERSION")))
            .tls_config(
                ureq::tls::TlsConfig::builder()
                    .unversioned_rustls_crypto_provider(std::sync::Arc::new(ring()))
                    .build(),
            )
            .build();
        let agent = ureq::Agent::new_with_config(config);
        *cached = Some((target, agent.clone()));
        Some(agent)
    }
}

impl Source for Gravatar {
    fn get(&self, email: &str) -> Fetched {
        let Some(agent) = self.agent() else {
            return Fetched::Failed;
        };
        match agent.get(&gravatar_url(email, SIZE)).call() {
            Ok(mut response) => {
                let status = response.status().as_u16();
                let mut body = Vec::new();
                if response
                    .body_mut()
                    .as_reader()
                    .take(MAX_BYTES + 1)
                    .read_to_end(&mut body)
                    .is_err()
                {
                    return Fetched::Failed;
                }
                outcome_for(status, body)
            }
            Err(ureq::Error::StatusCode(status)) => outcome_for(status, Vec::new()),
            // The address is never logged; only that a lookup failed.
            Err(_) => {
                tracing::debug!("an avatar lookup did not complete");
                Fetched::Failed
            }
        }
    }
}

/// Deprecated for lacking post-quantum key exchange, which a public avatar does not need;
/// the updater already builds ring, aws-lc-rs would be a second backend (R-1017).
#[allow(deprecated)]
fn ring() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}

/// Only a 404 means "no picture". Everything else that is not a body is a bad moment,
/// and remembering a bad moment as a miss would blank the author for seven days.
pub fn outcome_for(status: u16, body: Vec<u8>) -> Fetched {
    match status {
        200 if body.len() as u64 > MAX_BYTES => Fetched::Failed,
        200 if !body.is_empty() => Fetched::Image(body),
        200 | 404 => Fetched::Missing,
        _ => Fetched::Failed,
    }
}
