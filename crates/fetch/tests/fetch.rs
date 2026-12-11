//! Fetcher behaviour against a local HTTP server. The fixture hostname is
//! mapped to 127.0.0.1 by a static resolver; no real DNS or internet is used.

use std::io::Write;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;

use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect};
use axum::routing::get;
use axum::Router;
use seo_fetch::{FetchConfig, FetchError, Fetcher, IpPolicy, RequestOptions, StaticResolver};
use url::Url;

const HOST: &str = "fixture-site.seo-test.net";
const LOCAL: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

async fn serve() -> SocketAddr {
    let gz = {
        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
        enc.write_all(&vec![0u8; 50 * 1024 * 1024]).expect("gzip");
        enc.finish().expect("gzip")
    };
    let app = Router::new()
        .route("/ok", get(|| async { "hello" }))
        .route("/r1", get(|| async { Redirect::permanent("/r2") }))
        .route("/r2", get(|| async { Redirect::temporary("/ok") }))
        .route("/loop-a", get(|| async { Redirect::temporary("/loop-b") }))
        .route("/loop-b", get(|| async { Redirect::temporary("/loop-a") }))
        .route(
            "/to-metadata",
            get(|| async { Redirect::temporary("http://169.254.169.254/latest/meta-data/") }),
        )
        .route("/big", get(|| async { "x".repeat(100_000) }))
        .route(
            "/bomb",
            get(move || {
                let gz = gz.clone();
                async move { ([(header::CONTENT_ENCODING, "gzip")], gz) }
            }),
        )
        .route(
            "/etag",
            get(|headers: HeaderMap| async move {
                if headers
                    .get(header::IF_NONE_MATCH)
                    .and_then(|v| v.to_str().ok())
                    == Some("\"v1\"")
                {
                    StatusCode::NOT_MODIFIED.into_response()
                } else {
                    ([(header::ETAG, "\"v1\"")], "body").into_response()
                }
            }),
        );
    let listener = tokio::net::TcpListener::bind((LOCAL, 0))
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move { axum::serve(listener, app).await.expect("serve") });
    addr
}

fn fetcher(allow_loopback: bool, max_body: usize) -> Fetcher {
    let config = FetchConfig {
        ip_policy: IpPolicy {
            allowed_private: if allow_loopback {
                vec!["127.0.0.0/8".parse().expect("net")]
            } else {
                vec![]
            },
        },
        allowed_ports: None,
        max_body_bytes: max_body,
        ..FetchConfig::default()
    };
    Fetcher::new(config, Arc::new(StaticResolver::new().with(HOST, LOCAL))).expect("fetcher")
}

fn url(addr: SocketAddr, path: &str) -> Url {
    Url::parse(&format!("http://{HOST}:{}{path}", addr.port())).expect("url")
}

#[tokio::test]
async fn blocks_loopback_by_default() {
    let addr = serve().await;
    let f = fetcher(false, 1024);
    let err = f
        .get(&url(addr, "/ok"), &RequestOptions::default())
        .await
        .expect_err("request should be refused");
    assert!(matches!(err, FetchError::Blocked(_)), "{err:?}");
    let literal = Url::parse(&format!("http://127.0.0.1:{}/ok", addr.port())).expect("url");
    let err = f
        .get(&literal, &RequestOptions::default())
        .await
        .expect_err("request should be refused");
    assert!(matches!(err, FetchError::Blocked(_)), "{err:?}");
    // IPv4-mapped IPv6 literal pointing at loopback.
    let mapped = Url::parse(&format!("http://[::ffff:127.0.0.1]:{}/ok", addr.port())).expect("url");
    let err = f
        .get(&mapped, &RequestOptions::default())
        .await
        .expect_err("request should be refused");
    assert!(matches!(err, FetchError::Blocked(_)), "{err:?}");
}

#[tokio::test]
async fn rejects_bad_schemes_credentials_and_ports() {
    let f = Fetcher::new(FetchConfig::default(), Arc::new(StaticResolver::new())).expect("fetcher");
    for u in [
        "file:///etc/passwd",
        "ftp://example.org/",
        "http://user:pass@example.org/",
        "http://example.org:22/",
    ] {
        let err = f
            .get(&Url::parse(u).expect("url"), &RequestOptions::default())
            .await
            .expect_err("request should be refused");
        assert!(matches!(err, FetchError::Blocked(_)), "{u}: {err:?}");
    }
}

#[tokio::test]
async fn follows_and_records_redirects() {
    let addr = serve().await;
    let f = fetcher(true, 1024);
    let got = f
        .get(&url(addr, "/r1"), &RequestOptions::default())
        .await
        .expect("get");
    assert_eq!(got.response.status, 200);
    assert_eq!(&got.response.body[..], b"hello");
    assert_eq!(got.redirects.len(), 2);
    assert_eq!(got.redirects[0].status, 308);
    assert_eq!(got.redirects[1].status, 307);
    assert!(got.response.url.as_str().ends_with("/ok"));
}

#[tokio::test]
async fn detects_redirect_loops_and_blocked_targets() {
    let addr = serve().await;
    let f = fetcher(true, 1024);
    let err = f
        .get(&url(addr, "/loop-a"), &RequestOptions::default())
        .await
        .expect_err("request should be refused");
    match err {
        FetchError::RedirectLoop { hops } => assert_eq!(hops.len(), 2),
        other => panic!("expected loop, got {other:?}"),
    }
    let err = f
        .get(&url(addr, "/to-metadata"), &RequestOptions::default())
        .await
        .expect_err("request should be refused");
    assert!(matches!(err, FetchError::RedirectBlocked { .. }), "{err:?}");
}

#[tokio::test]
async fn caps_body_size_including_decompressed_bombs() {
    let addr = serve().await;
    let f = fetcher(true, 10_000);
    let got = f
        .get(&url(addr, "/big"), &RequestOptions::default())
        .await
        .expect("get");
    assert!(got.response.truncated);
    assert_eq!(got.response.body.len(), 10_000);

    // 50 MiB of zeros compressed to ~50 KiB: reading stops at the limit.
    let got = f
        .get(&url(addr, "/bomb"), &RequestOptions::default())
        .await
        .expect("get");
    assert!(got.response.truncated);
    assert_eq!(got.response.body.len(), 10_000);
}

#[tokio::test]
async fn conditional_requests() {
    let addr = serve().await;
    let f = fetcher(true, 1024);
    let first = f
        .get(&url(addr, "/etag"), &RequestOptions::default())
        .await
        .expect("get");
    let etag = first.response.header("etag").expect("etag").to_string();
    let opts = RequestOptions {
        if_none_match: Some(etag),
        ..Default::default()
    };
    let second = f.get(&url(addr, "/etag"), &opts).await.expect("get");
    assert_eq!(second.response.status, 304);
}
