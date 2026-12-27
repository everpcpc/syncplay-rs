use anyhow::Result;
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName};
use rustls::{ClientConfig, RootCertStore};
use rustls_native_certs::CertificateResult;
use std::sync::Arc;
use tokio::net::TcpStream;
use tokio_rustls::{client::TlsStream, TlsConnector};

#[derive(Debug, Clone)]
pub struct TlsInfo {
    pub protocol: Option<String>,
}

// NSH and reqwest use ring. Keep the same backend without installing a
// process-wide default or adding a second provider to the desktop binary.
#[expect(
    deprecated,
    reason = "ring lacks post-quantum key exchange but is the host's TLS backend"
)]
pub(super) fn tls_provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// Create a TLS connector with system and bundled Mozilla root certificates.
pub fn create_tls_connector() -> Result<TlsConnector> {
    create_tls_connector_with_extra_roots([])
}

pub fn create_tls_connector_with_extra_roots<I>(extra_roots: I) -> Result<TlsConnector>
where
    I: IntoIterator<Item = CertificateDer<'static>>,
{
    let root_store = build_root_cert_store(rustls_native_certs::load_native_certs(), extra_roots)?;

    let config = ClientConfig::builder_with_provider(tls_provider())
        .with_safe_default_protocol_versions()?
        .with_root_certificates(root_store)
        .with_no_client_auth();

    Ok(TlsConnector::from(Arc::new(config)))
}

fn build_root_cert_store(
    native: CertificateResult,
    extra_roots: impl IntoIterator<Item = CertificateDer<'static>>,
) -> Result<RootCertStore> {
    // A platform store can return both valid certificates and load errors.
    for error in native.errors {
        tracing::warn!("Failed to load a system root certificate: {error}");
    }
    let mut root_store = RootCertStore::empty();
    for cert in native.certs {
        if let Err(error) = root_store.add(cert) {
            tracing::warn!("Skipping unparsable system root certificate: {error}");
        }
    }

    // Public CAs remain available even if the entire OS store is unreadable.
    root_store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    for cert in extra_roots {
        root_store.add(cert)?;
    }
    Ok(root_store)
}

/// Upgrade a TCP stream to TLS.
pub async fn upgrade_to_tls(
    stream: TcpStream,
    domain: &str,
) -> Result<(TlsStream<TcpStream>, TlsInfo)> {
    connect_tls(create_tls_connector()?, stream, domain).await
}

pub(super) async fn connect_tls(
    connector: TlsConnector,
    stream: TcpStream,
    domain: &str,
) -> Result<(TlsStream<TcpStream>, TlsInfo)> {
    let name = ServerName::try_from(domain.to_owned())?;
    let tls_stream = connector.connect(name, stream).await?;
    let protocol = tls_stream
        .get_ref()
        .1
        .protocol_version()
        .map(|version| match version {
            rustls::ProtocolVersion::TLSv1_2 => "TLSv1.2".to_string(),
            rustls::ProtocolVersion::TLSv1_3 => "TLSv1.3".to_string(),
            other => format!("{other:?}"),
        });
    Ok((tls_stream, TlsInfo { protocol }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unreadable_store() -> CertificateResult {
        let mut result = CertificateResult::default();
        result.errors.push(rustls_native_certs::Error {
            context: "reading certificate store",
            kind: rustls_native_certs::ErrorKind::Io {
                inner: std::io::ErrorKind::NotFound.into(),
                path: "missing.pem".into(),
            },
        });
        result
    }

    #[test]
    fn unreadable_native_store_falls_back_to_bundled_roots() {
        let roots = build_root_cert_store(unreadable_store(), []).unwrap();
        assert_eq!(roots.len(), webpki_roots::TLS_SERVER_ROOTS.len());
    }

    #[test]
    fn malformed_native_root_and_load_error_do_not_discard_valid_roots() {
        let mut native = unreadable_store();
        let cert = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
        native.certs.push(b"not a certificate".to_vec().into());
        native.certs.push(cert.serialize_der().unwrap().into());
        let roots = build_root_cert_store(native, []).unwrap();
        assert_eq!(roots.len(), webpki_roots::TLS_SERVER_ROOTS.len() + 1);
    }

    #[test]
    fn malformed_explicit_root_is_rejected() {
        let bad = CertificateDer::from(b"not a certificate".to_vec());
        assert!(build_root_cert_store(CertificateResult::default(), [bad]).is_err());
    }

    #[test]
    fn bundled_roots_include_gts_without_native_roots() {
        let roots = build_root_cert_store(CertificateResult::default(), []).unwrap();
        let gts_root = webpki_roots::TLS_SERVER_ROOTS
            .iter()
            .find(|anchor| {
                anchor
                    .subject
                    .windows(b"GTS Root R1".len())
                    .any(|window| window == b"GTS Root R1")
            })
            .expect("Mozilla roots should include GTS Root R1");
        assert!(roots.roots.contains(gts_root));
    }
}
