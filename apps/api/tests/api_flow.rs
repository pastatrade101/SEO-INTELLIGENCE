//! Acceptance criterion #1 (register multiple independent websites) plus
//! authentication, validation and API contract checks.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use axum::http::StatusCode;
use common::{TestApp, PASSWORD};
use serde_json::json;

#[tokio::test]
async fn health_endpoints() {
    let app = TestApp::new().await;
    let (s, b) = app.call("GET", "/health/live", None, None).await;
    assert_eq!((s, b["status"].as_str()), (StatusCode::OK, Some("ok")));
    let (s, b) = app.call("GET", "/health/ready", None, None).await;
    assert_eq!((s, b["database"].as_str()), (StatusCode::OK, Some("ok")));
}

#[tokio::test]
async fn login_logout_and_session_checks() {
    let app = TestApp::new().await;
    // wrong password and unknown user give the same response
    let (s1, b1) = app
        .call(
            "POST",
            "/api/v1/auth/login",
            None,
            Some(json!({ "email": "admin@example.com", "password": "wrong password!!" })),
        )
        .await;
    let (s2, b2) = app
        .call(
            "POST",
            "/api/v1/auth/login",
            None,
            Some(json!({ "email": "nobody@example.com", "password": PASSWORD })),
        )
        .await;
    assert_eq!(s1, StatusCode::UNAUTHORIZED);
    assert_eq!((s1, b1), (s2, b2));

    let (s, me) = app
        .call("GET", "/api/v1/auth/me", Some(&app.admin_token), None)
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(me["email"], "admin@example.com");
    assert!(me.get("password_hash").is_none());

    // case-insensitive email
    let token = app.login("ADMIN@example.com").await;
    let (s, _) = app
        .call("POST", "/api/v1/auth/logout", Some(&token), None)
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = app.call("GET", "/api/v1/auth/me", Some(&token), None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "revoked session must not work");

    for bad in ["", "ses_doesnotexist", "Bearer", "enr_abc"] {
        let (s, _) = app.call("GET", "/api/v1/auth/me", Some(bad), None).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED);
    }
}

#[tokio::test]
async fn login_is_rate_limited() {
    let app = TestApp::with_limits(common::Limits {
        login_per_minute: 3,
        agent_per_minute: 100,
    })
    .await;
    // TestApp::with_limits already used one attempt to log the admin in.
    let mut statuses = vec![];
    for _ in 0..4 {
        let (s, _) = app
            .call(
                "POST",
                "/api/v1/auth/login",
                None,
                Some(json!({ "email": "x@example.com", "password": "whatever-long-pw" })),
            )
            .await;
        statuses.push(s);
    }
    assert!(
        statuses.contains(&StatusCode::TOO_MANY_REQUESTS),
        "{statuses:?}"
    );
}

#[tokio::test]
async fn register_multiple_independent_websites() {
    let app = TestApp::new().await;
    let t = app.admin_token.clone();
    let org = app.org("safari-group").await;
    let (project, site_a) = app.site(&t, org, "www.serengeti-tours.com").await;
    let (_, site_b) = app.site(&t, org, "kilimanjaro-climbs.co.tz").await;
    assert_ne!(site_a, site_b);

    let (s, w) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{org}/websites/{site_a}"),
            Some(&t),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        w["optimization_level"], "monitor",
        "new websites default to monitor-only"
    );
    assert_eq!(w["crawl_config"]["max_pages"], 5000);
    assert_eq!(w["project_id"], project.to_string());

    // primary domain is recorded as a domain row
    let (_, domains) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{org}/websites/{site_a}/domains"),
            Some(&t),
            None,
        )
        .await;
    assert_eq!(domains[0]["hostname"], "www.serengeti-tours.com");
    assert_eq!(domains[0]["kind"], "primary");

    // aliases and environments
    let (s, _) = app
        .call(
            "POST",
            &format!("/api/v1/orgs/{org}/websites/{site_a}/domains"),
            Some(&t),
            Some(json!({ "hostname": "serengeti-tours.com", "kind": "redirect" })),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED);
    let (s, env) = app
        .call("POST", &format!("/api/v1/orgs/{org}/websites/{site_a}/environments"), Some(&t),
            Some(json!({ "name": "staging", "kind": "staging", "base_url": "https://staging.serengeti-tours.com/" })))
        .await;
    assert_eq!(s, StatusCode::CREATED, "{env}");
    assert_eq!(env["base_url"], "https://staging.serengeti-tours.com");

    // same domain twice in one org conflicts
    let (_, ws) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{org}/workspaces"),
            Some(&t),
            None,
        )
        .await;
    let (_, p) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{org}/projects"),
            Some(&t),
            None,
        )
        .await;
    let _ = ws;
    let (s, b) = app
        .call("POST", &format!("/api/v1/orgs/{org}/websites"), Some(&t),
            Some(json!({ "project_id": p["items"][0]["id"], "name": "dup", "primary_domain": "WWW.Serengeti-Tours.com" })))
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "{b}");

    // filtering and search
    let (_, list) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{org}/websites?q=kilimanjaro"),
            Some(&t),
            None,
        )
        .await;
    assert_eq!(list["items"].as_array().unwrap().len(), 1);
    let (_, list) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{org}/websites?q=%25"),
            Some(&t),
            None,
        )
        .await;
    assert_eq!(
        list["items"].as_array().unwrap().len(),
        0,
        "LIKE wildcards are escaped"
    );

    // audit trail exists
    let (_, logs) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{org}/audit-logs?action=website."),
            Some(&t),
            None,
        )
        .await;
    assert!(logs["items"].as_array().unwrap().len() >= 3);
}

#[tokio::test]
async fn website_validation() {
    let app = TestApp::new().await;
    let t = app.admin_token.clone();
    let org = app.org("validation").await;
    let (project, site) = app.site(&t, org, "valid.example.org").await;
    let url = format!("/api/v1/orgs/{org}/websites");

    for (domain, why) in [
        ("localhost", "single label"),
        ("10.0.0.5", "ip"),
        ("metadata.google.internal", "internal tld"),
        ("bad_host.com", "underscore"),
    ] {
        let (s, b) = app
            .call(
                "POST",
                &url,
                Some(&t),
                Some(json!({ "project_id": project, "name": "x", "primary_domain": domain })),
            )
            .await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{why}: {b}");
        assert_eq!(b["error"]["fields"][0]["field"], "primary_domain");
    }

    // several errors reported together
    let (s, b) = app
        .call("POST", &url, Some(&t), Some(json!({
            "project_id": project, "name": "", "primary_domain": "ok.example.net", "industry": "casino",
            "target_countries": ["Tanzania"], "crawl_config": { "max_pages": 0 }
        })))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let fields: Vec<&str> = b["error"]["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["field"].as_str().unwrap())
        .collect();
    for f in [
        "name",
        "industry",
        "target_countries",
        "crawl_config.max_pages",
    ] {
        assert!(fields.contains(&f), "missing {f} in {fields:?}");
    }

    // unknown crawl option rejected (no silent acceptance of settings we do not honour)
    let (s, _) = app
        .call("POST", &url, Some(&t), Some(json!({ "project_id": project, "name": "x", "primary_domain": "x.example.net", "crawl_config": { "ignore_robots": true } })))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    // autopilot cannot be enabled yet; approval_required can
    let site_url = format!("/api/v1/orgs/{org}/websites/{site}");
    let (s, _) = app
        .call(
            "PATCH",
            &site_url,
            Some(&t),
            Some(json!({ "optimization_level": "autopilot" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, w) = app.call("PATCH", &site_url, Some(&t), Some(json!({ "optimization_level": "approval_required", "target_languages": ["en", "sw"] }))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(w["optimization_level"], "approval_required");
    assert_eq!(w["target_languages"], json!(["en", "sw"]));

    // environments must use public hosts
    let (s, _) = app
        .call("POST", &format!("{site_url}/environments"), Some(&t), Some(json!({ "name": "local", "kind": "development", "base_url": "http://127.0.0.1:3000" })))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    // a foreign-key reference to a project that does not exist
    let (s, _) = app
        .call("POST", &url, Some(&t), Some(json!({ "project_id": uuid::Uuid::now_v7(), "name": "x", "primary_domain": "y.example.net" })))
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn keyset_pagination() {
    let app = TestApp::new().await;
    let t = app.admin_token.clone();
    let org = app.org("paging").await;
    for i in 0..5 {
        let (s, _) = app
            .call(
                "POST",
                &format!("/api/v1/orgs/{org}/workspaces"),
                Some(&t),
                Some(json!({ "name": format!("ws{i}") })),
            )
            .await;
        assert_eq!(s, StatusCode::CREATED);
    }
    let mut names = vec![];
    let mut cursor: Option<String> = None;
    loop {
        let uri = match &cursor {
            Some(c) => format!("/api/v1/orgs/{org}/workspaces?limit=2&cursor={c}"),
            None => format!("/api/v1/orgs/{org}/workspaces?limit=2"),
        };
        let (_, page) = app.call("GET", &uri, Some(&t), None).await;
        for w in page["items"].as_array().unwrap() {
            names.push(w["name"].as_str().unwrap().to_string());
        }
        match page["next_cursor"].as_str() {
            Some(c) => cursor = Some(c.to_string()),
            None => break,
        }
    }
    assert_eq!(names, vec!["ws0", "ws1", "ws2", "ws3", "ws4"]);
    let (s, _) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{org}/workspaces?cursor=!!"),
            Some(&t),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn openapi_document_lists_every_route() {
    let app = TestApp::new().await;
    let (s, doc) = app.call("GET", "/api/v1/openapi.json", None, None).await;
    assert_eq!(s, StatusCode::OK);
    let paths = doc["paths"].as_object().unwrap();
    for p in [
        "/api/v1/auth/login",
        "/api/v1/orgs",
        "/api/v1/orgs/{org_id}/websites",
        "/api/v1/orgs/{org_id}/websites/{website_id}",
        "/api/v1/orgs/{org_id}/agents/enrollment-tokens",
        "/api/v1/agents/enroll",
        "/api/v1/agents/heartbeat",
        "/api/v1/agents/capabilities",
        "/api/v1/agents/credentials/rotate",
        "/api/v1/orgs/{org_id}/jobs/{job_id}/cancel",
        "/api/v1/orgs/{org_id}/audit-logs",
    ] {
        assert!(paths.contains_key(p), "missing {p}");
    }
    assert!(doc["components"]["securitySchemes"]["session"].is_object());
    assert!(doc["components"]["schemas"]["Website"].is_object());
}

#[tokio::test]
async fn admin_creates_users_with_password_policy() {
    let app = TestApp::new().await;
    let t = app.admin_token.clone();
    let (s, b) = app
        .call(
            "POST",
            "/api/v1/admin/users",
            Some(&t),
            Some(json!({ "email": "ops@example.com", "display_name": "Ops", "password": "short" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{b}");
    let (s, u) = app
        .call(
            "POST",
            "/api/v1/admin/users",
            Some(&t),
            Some(
                json!({ "email": "Ops@Example.com", "display_name": "Ops", "password": PASSWORD }),
            ),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(u["email"], "ops@example.com");
    assert!(!u["is_platform_admin"].as_bool().unwrap());
    let (s, _) = app
        .call(
            "POST",
            "/api/v1/admin/users",
            Some(&t),
            Some(
                json!({ "email": "ops@example.com", "display_name": "Ops", "password": PASSWORD }),
            ),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);

    // a regular user cannot create users or organizations
    let ops = app.login("ops@example.com").await;
    let (s, _) = app
        .call(
            "POST",
            "/api/v1/admin/users",
            Some(&ops),
            Some(json!({ "email": "x@example.com", "display_name": "X", "password": PASSWORD })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = app
        .call(
            "POST",
            "/api/v1/orgs",
            Some(&ops),
            Some(json!({ "name": "x", "slug": "xx" })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
}
