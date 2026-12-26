use anyhow::Result;
use rcgen::{CertificateParams, DnType, KeyPair};
use std::sync::Arc;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::rustls::crypto::ring;
use tokio_rustls::rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};

#[allow(deprecated)]
pub fn acceptor(domain: &str) -> Result<TlsAcceptor> {
    let mut params = CertificateParams::new(vec![format!("*.{domain}"), "localhost".into()])?;
    params
        .distinguished_name
        .push(DnType::CommonName, "ChronoDBL");
    let key = KeyPair::generate()?;
    let cert = params.self_signed(&key)?;
    let config = ServerConfig::builder_with_provider(Arc::new(ring::default_provider()))
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(
            vec![cert.der().clone()],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der())),
        )?;
    Ok(TlsAcceptor::from(Arc::new(config)))
}
