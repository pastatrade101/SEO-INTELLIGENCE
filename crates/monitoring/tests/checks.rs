//! Monitor checks against local fixtures: an HTTP server, a TLS server with
//! a generated certificate, and static DNS answers. No real network.

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;

use axum::routing::get;
use axum::Router;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use seo_fetch::{FetchConfig, Fetcher, IpPolicy, StaticResolver};
use seo_monitoring::*;

const HOST: &str = "status.fixture-seo.net";
const LOCAL: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

fn fetcher() -> Fetcher {
    Fetcher::new(
        FetchConfig {
            ip_policy: IpPolicy {
                allowed_private: vec!["127.0.0.0/8".parse().expect("net")],
            },
            allowed_ports: None,
            ..FetchConfig::default()
        },
        Arc::new(StaticResolver::new().with(HOST, LOCAL)),
    )
    .expect("fetcher")
}

async fn http_fixture() -> u16 {
    let app = Router::new()
        .route("/ok", get(|| async { "service healthy" }))
        .route("/fail", get(|| async { (axum::http::StatusCode::SERVICE_UNAVAILABLE, "down") }))
        .route("/robots.txt", get(|| async { "User-agent: *\nDisallow: /\n" }))
        .route("/sitemap.xml", get(|| async { r#"<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9"><url><loc>https://x.org/a</loc></url></urlset>"# }));
    let l = tokio::net::TcpListener::bind((LOCAL, 0))
        .await
        .expect("bind");
    let port = l.local_addr().expect("addr").port();
    tokio::spawn(async move { axum::serve(l, app).await.expect("serve") });
    port
}

#[tokio::test]
async fn http_checks() {
    let port = http_fixture().await;
    let f = fetcher();
    let ok = check_http(
        &f,
        &format!("http://{HOST}:{port}/ok"),
        &HttpConfig {
            must_contain: Some("healthy".into()),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(ok.outcome, "up", "{:?}", ok.error);
    assert_eq!(ok.status_code, Some(200));

    let fail = check_http(
        &f,
        &format!("http://{HOST}:{port}/fail"),
        &HttpConfig::default(),
    )
    .await;
    assert_eq!(fail.outcome, "down");
    assert_eq!(fail.status_code, Some(503));

    let text = check_http(
        &f,
        &format!("http://{HOST}:{port}/ok"),
        &HttpConfig {
            must_contain: Some("absent".into()),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(text.outcome, "down");

    // Private addresses stay blocked for monitors too.
    let blocked = check_http(
        &Fetcher::new(FetchConfig::default(), Arc::new(StaticResolver::new())).expect("f"),
        "http://127.0.0.1/",
        &HttpConfig::default(),
    )
    .await;
    assert_eq!(blocked.outcome, "down");
    assert_eq!(blocked.error.as_deref(), Some("blocked"));
}

#[tokio::test]
async fn robots_and_sitemap_checks() {
    let port = http_fixture().await;
    let f = fetcher();
    let r = check_robots(&f, &format!("http://{HOST}:{port}/robots.txt")).await;
    assert_eq!(r.outcome, "up");
    assert!(r.fingerprint.is_some());
    assert_eq!(r.details["blocks_root"], true);
    let s = check_sitemap(&f, &format!("http://{HOST}:{port}/sitemap.xml")).await;
    assert_eq!(s.outcome, "up");
    assert_eq!(s.details["entries"], 1);
    let missing = check_sitemap(&f, &format!("http://{HOST}:{port}/nope.xml")).await;
    assert_eq!(missing.outcome, "down");
}

async fn tls_fixture(days_valid: i64) -> (u16, CertificateDer<'static>) {
    let mut params = rcgen::CertificateParams::new(vec![HOST.to_string()]).expect("params");
    use chrono::Datelike;
    let (b, a) = (
        chrono::Utc::now() - chrono::Duration::days(2),
        chrono::Utc::now() + chrono::Duration::days(days_valid),
    );
    params.not_before = rcgen::date_time_ymd(b.year(), b.month() as u8, b.day() as u8);
    params.not_after = rcgen::date_time_ymd(a.year(), a.month() as u8, a.day() as u8);
    let key = rcgen::KeyPair::generate().expect("key");
    let cert = params.self_signed(&key).expect("cert");
    let der = CertificateDer::from(cert.der().to_vec());
    let pk = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der()));
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("versions")
        .with_no_client_auth()
        .with_single_cert(vec![der.clone()], pk)
        .expect("server config");
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
    let l = tokio::net::TcpListener::bind((LOCAL, 0))
        .await
        .expect("bind");
    let port = l.local_addr().expect("addr").port();
    tokio::spawn(async move {
        while let Ok((s, _)) = l.accept().await {
            let a = acceptor.clone();
            tokio::spawn(async move {
                let _ = a.accept(s).await;
            });
        }
    });
    (port, der)
}

#[tokio::test]
async fn tls_certificate_checks() {
    let f = fetcher();
    // Valid for 90 days, trusted through a custom root store.
    let (port, der) = tls_fixture(90).await;
    let mut roots = rustls::RootCertStore::empty();
    roots.add(der).expect("root");
    let cfg = SslConfig {
        port: Some(port),
        warn_days: Some(14),
    };
    let r = check_ssl(&f, HOST, &cfg, Arc::new(roots)).await;
    assert_eq!(r.outcome, "up", "{:?} {}", r.error, r.details);
    assert_eq!(r.details["verification"], "valid");
    assert!(r.details["days_remaining"].as_i64().expect("days") >= 89);
    assert!(r.fingerprint.is_some());

    // Expiring in 5 days: degraded.
    let (port, der) = tls_fixture(5).await;
    let mut roots = rustls::RootCertStore::empty();
    roots.add(der).expect("root");
    let r = check_ssl(
        &f,
        HOST,
        &SslConfig {
            port: Some(port),
            warn_days: Some(14),
        },
        Arc::new(roots),
    )
    .await;
    assert_eq!(r.outcome, "degraded", "{:?}", r.error);

    // Self-signed against the public roots: down, but details are still read.
    let (port, _) = tls_fixture(90).await;
    let r = check_ssl(
        &f,
        HOST,
        &SslConfig {
            port: Some(port),
            warn_days: None,
        },
        default_roots(),
    )
    .await;
    assert_eq!(r.outcome, "down");
    assert_ne!(r.details["verification"], "valid");
    assert!(r.details["not_after"].is_string());
}

#[tokio::test]
async fn dns_change_detection() {
    let dns = StaticDns::default();
    let key = |t: &str| ("www.fixture-seo.net".to_string(), t.to_string());
    dns.records
        .lock()
        .expect("lock")
        .insert(key("A"), vec!["203.0.113.10".into()]);
    let first = check_dns(&dns, "www.fixture-seo.net", &DnsConfig::default()).await;
    assert_eq!(first.outcome, "up");
    let again = check_dns(&dns, "www.fixture-seo.net", &DnsConfig::default()).await;
    assert_eq!(first.fingerprint, again.fingerprint);
    dns.records
        .lock()
        .expect("lock")
        .insert(key("A"), vec!["198.51.100.7".into()]);
    let changed = check_dns(&dns, "www.fixture-seo.net", &DnsConfig::default()).await;
    assert_ne!(first.fingerprint, changed.fingerprint);
    let none = check_dns(&dns, "missing.fixture-seo.net", &DnsConfig::default()).await;
    assert_eq!(none.outcome, "down");
}
