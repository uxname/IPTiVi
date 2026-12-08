//! One place that decides which certificates HTTPS trusts.
//!
//! The built-in list (webpki-roots) is frozen into the program when it is built; after a few
//! years new certificate authorities would be rejected and every list download would fail
//! without a clear reason. A TV box keeps its system certificates up to date, so they are used
//! when the system has them; the built-in list stays as the fallback for a bare system.

use ureq::tls::{RootCerts, TlsConfig};

/// Places where Linux distributions keep the ready-made bundle of trusted certificates.
const SYSTEM_BUNDLES: [&str; 4] = [
    "/etc/ssl/certs/ca-certificates.crt",
    "/etc/pki/tls/certs/ca-bundle.crt",
    "/etc/ssl/cert.pem",
    "/etc/ssl/ca-bundle.pem",
];

fn system_has_bundle() -> bool {
    std::env::var_os("SSL_CERT_FILE").is_some_and(|p| std::path::Path::new(&p).is_file())
        || SYSTEM_BUNDLES.iter().any(|p| std::path::Path::new(p).is_file())
}

/// TLS settings for every outgoing request of the program.
pub fn tls() -> TlsConfig {
    let roots = if system_has_bundle() {
        RootCerts::PlatformVerifier
    } else {
        RootCerts::WebPki
    };
    TlsConfig::builder().root_certs(roots).build()
}
