//! startTLS certificate loading and rotation, mirroring upstream
//! `SyncFactory._allowTLSconnections` / `updateTLSContextFactory`.
//!
//! Expects a Let's Encrypt-style directory containing `privkey.pem`,
//! `cert.pem`, and (optionally) `chain.pem`.

use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::ServerConfig;
use tokio_rustls::TlsAcceptor;

use crate::constants::TLS_CERT_ROTATION_MAX_RETRIES;

pub struct TlsState {
    dir: PathBuf,
    acceptor: Option<TlsAcceptor>,
    last_edit_cert_time: Option<SystemTime>,
    attempts: u32,
}

impl TlsState {
    pub fn disabled() -> Self {
        Self {
            dir: PathBuf::new(),
            acceptor: None,
            last_edit_cert_time: None,
            attempts: 0,
        }
    }

    pub fn load(dir: impl Into<PathBuf>) -> Self {
        let mut state = Self {
            dir: dir.into(),
            acceptor: None,
            last_edit_cert_time: None,
            attempts: 0,
        };
        state.reload();
        state
    }

    pub fn is_enabled(&self) -> bool {
        self.acceptor.is_some()
    }

    /// Return the acceptor to use for a new startTLS request, reloading
    /// certificates first if `cert.pem` changed on disk (like upstream).
    pub fn acceptor_for_new_connection(&mut self) -> Option<TlsAcceptor> {
        let current = self.current_cert_mtime();
        if current.is_some() && current != self.last_edit_cert_time {
            self.reload();
            self.attempts = self.attempts.saturating_add(1);
            if self.attempts >= TLS_CERT_ROTATION_MAX_RETRIES && self.acceptor.is_none() {
                tracing::warn!("TLS certificate reload retry limit reached; disabling TLS");
            }
        }
        self.acceptor.clone()
    }

    fn current_cert_mtime(&self) -> Option<SystemTime> {
        std::fs::metadata(self.dir.join("cert.pem"))
            .and_then(|m| m.modified())
            .ok()
    }

    fn reload(&mut self) {
        match load_acceptor(&self.dir) {
            Ok(acceptor) => {
                self.acceptor = Some(acceptor);
                self.last_edit_cert_time = self.current_cert_mtime();
                self.attempts = 0;
                tracing::info!(dir = %self.dir.display(), "TLS support is enabled");
            }
            Err(error) => {
                self.acceptor = None;
                self.last_edit_cert_time = None;
                tracing::error!("Error while loading the TLS certificates: {error:#}");
                tracing::warn!("TLS support is not enabled");
            }
        }
    }
}

fn load_acceptor(dir: &Path) -> anyhow::Result<TlsAcceptor> {
    let key = load_private_key(&dir.join("privkey.pem"))?;
    let mut certs = load_certs(&dir.join("cert.pem"))?;
    anyhow::ensure!(!certs.is_empty(), "cert.pem contains no certificates");
    let chain_path = dir.join("chain.pem");
    if chain_path.is_file() {
        certs.extend(load_certs(&chain_path)?);
    }
    #[allow(
        deprecated,
        reason = "ring lacks post-quantum key exchange but matches syncplay-core's TLS backend"
    )]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(certs, key)?;
    Ok(TlsAcceptor::from(Arc::new(config)))
}

fn load_certs(path: &Path) -> anyhow::Result<Vec<CertificateDer<'static>>> {
    let file = File::open(path)?;
    let mut reader = BufReader::new(file);
    let certs = rustls_pemfile::certs(&mut reader).collect::<Result<Vec<_>, _>>()?;
    Ok(certs)
}

fn load_private_key(path: &Path) -> anyhow::Result<PrivateKeyDer<'static>> {
    let file = File::open(path)?;
    let mut reader = BufReader::new(file);
    let key = rustls_pemfile::private_key(&mut reader)?
        .ok_or_else(|| anyhow::anyhow!("privkey.pem contains no private key"))?;
    Ok(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_cert_dir(dir: &Path, cn: &str) -> CertificateDer<'static> {
        let certified = rcgen::generate_simple_self_signed(vec![cn.to_string()]).unwrap();
        std::fs::write(dir.join("cert.pem"), certified.cert.pem()).unwrap();
        std::fs::write(
            dir.join("privkey.pem"),
            certified.signing_key.serialize_pem(),
        )
        .unwrap();
        certified.cert.der().clone()
    }

    #[test]
    fn missing_directory_disables_tls() {
        let state = TlsState::load("/nonexistent/syncplay-tls-dir");
        assert!(!state.is_enabled());
    }

    #[test]
    fn loads_cert_and_key_and_reloads_on_rotation() {
        let dir = tempfile::tempdir().unwrap();
        write_cert_dir(dir.path(), "first.example");
        let mut state = TlsState::load(dir.path());
        assert!(state.is_enabled());

        // Rotate the certificate and ensure mtime moves forward.
        std::thread::sleep(std::time::Duration::from_millis(20));
        write_cert_dir(dir.path(), "second.example");
        let new_mtime = std::fs::metadata(dir.path().join("cert.pem"))
            .unwrap()
            .modified()
            .unwrap();
        if state.last_edit_cert_time == Some(new_mtime) {
            // Filesystem timestamp granularity may be coarse; force a difference.
            state.last_edit_cert_time = None;
        }
        assert!(state.acceptor_for_new_connection().is_some());
    }
}
