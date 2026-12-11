//! Client tests against the local mock (TEST FIXTURE data, not real Google).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::Duration;

use chrono::NaiveDate;
use seo_core::Secret;
use seo_fetch::{FetchConfig, Fetcher, IpPolicy, StaticResolver};
use seo_google::mock::{Fact, MockGoogle};
use seo_google::{pkce_pair, GoogleClient, GoogleError, SearchAnalyticsRequest};

const HOST: &str = "google-mock.net";

async fn setup() -> (MockGoogle, GoogleClient) {
    let mock = MockGoogle::start(HOST).await.unwrap();
    let fetcher = Fetcher::new(
        FetchConfig {
            ip_policy: IpPolicy {
                allowed_private: vec!["127.0.0.0/8".parse().unwrap()],
            },
            allowed_ports: None,
            ..FetchConfig::default()
        },
        Arc::new(StaticResolver::new().with(HOST, "127.0.0.1".parse().unwrap())),
    )
    .unwrap();
    let client = GoogleClient::new(
        fetcher,
        mock.endpoints(),
        "client-id".into(),
        Secret::new("client-secret".into()),
        "https://app.example.org/oauth/google/callback".into(),
    )
    .with_min_interval(Duration::from_millis(1));
    (mock, client)
}

fn d(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}

#[tokio::test]
async fn pkce_exchange_refresh_and_revocation() {
    let (mock, client) = setup().await;
    let (verifier, challenge) = pkce_pair();
    mock.expect_code("code-1", &challenge);

    // Wrong verifier is rejected and burns the code (single use).
    let bad = client
        .exchange_code("code-1", "not-the-verifier")
        .await
        .unwrap_err();
    assert!(matches!(bad, GoogleError::Reauth(_)), "{bad:?}");
    mock.expect_code("code-1", &challenge);

    let tokens = client.exchange_code("code-1", &verifier).await.unwrap();
    let refresh = tokens.refresh_token.clone().expect("refresh token");
    assert!(format!("{tokens:?}").contains("[redacted]"));
    assert!(!format!("{:?}", tokens.access_token).contains("mock-access"));

    let at = client.access_token(refresh.expose()).await.unwrap();
    mock.add_site("sc-domain:example.org", "siteOwner");
    let sites = client.list_sites(&at).await.unwrap();
    assert_eq!(sites[0].site_url, "sc-domain:example.org");

    mock.revoke_all();
    assert!(matches!(
        client.list_sites(&at).await,
        Err(GoogleError::Reauth(_))
    ));
    assert!(matches!(
        client.access_token(refresh.expose()).await,
        Err(GoogleError::Reauth(_))
    ));
}

#[tokio::test]
async fn search_analytics_paginates_and_maps_errors() {
    let (mock, client) = setup().await;
    let (verifier, challenge) = pkce_pair();
    mock.expect_code("c", &challenge);
    let at = client
        .exchange_code("c", &verifier)
        .await
        .unwrap()
        .access_token;
    let site = "https://www.example.org/";
    mock.add_site(site, "siteFullUser");
    let facts: Vec<Fact> = (0..7)
        .map(|i| Fact {
            date: d("2026-11-01"),
            page: format!("https://www.example.org/p{i}"),
            query: format!("q{i}"),
            country: "tza".into(),
            device: "MOBILE".into(),
            appearance: None,
            clicks: f64::from(i),
            impressions: 10.0 * f64::from(i + 1),
            position: 3.0,
        })
        .collect();
    mock.set_facts(site, facts);

    let mut req =
        SearchAnalyticsRequest::new(d("2026-11-01"), d("2026-11-01"), vec!["date", "page"]);
    req.row_limit = 3;
    let (rows, calls) = client
        .search_analytics_all(&at, site, &req, 1000)
        .await
        .unwrap();
    assert_eq!(rows.len(), 7);
    assert_eq!(calls, 3);
    assert_eq!(rows[0].keys[0], "2026-11-01");
    // Final data only.
    assert_eq!(mock.queries()[0]["dataState"], "final");

    let (capped, _) = client
        .search_analytics_all(&at, site, &req, 4)
        .await
        .unwrap();
    assert_eq!(capped.len(), 4);

    mock.throttle_next(1);
    let e = client.search_analytics(&at, site, &req).await.unwrap_err();
    assert!(matches!(e, GoogleError::RateLimited(_)) && e.is_retryable());

    let e = client
        .search_analytics(&at, "https://other.example/", &req)
        .await
        .unwrap_err();
    assert!(matches!(e, GoogleError::Forbidden(_)) && !e.is_retryable());
}
