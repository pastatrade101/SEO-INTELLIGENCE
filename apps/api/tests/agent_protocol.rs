//! Operations Agent Protocol: enrollment, request signing, replay protection,
//! rotation, revocation and capability declaration.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use axum::http::StatusCode;
use chrono::Utc;
use common::{enroll_agent, nonce, TestApp};
use serde_json::json;

async fn setup() -> (TestApp, uuid::Uuid, uuid::Uuid) {
    let app = TestApp::new().await;
    let org = app.org("agents").await;
    let (_, site) = app
        .site(&app.admin_token, org, "agent-site.example.com")
        .await;
    (app, org, site)
}

fn hb() -> serde_json::Value {
    json!({ "agent_version": "1.4.3", "status": "ok", "details": { "queue_depth": 0 } })
}

#[tokio::test]
async fn enrollment_is_single_use_and_versioned() {
    let (app, org, site) = setup().await;
    let (_, tok) = app
        .call(
            "POST",
            &format!("/api/v1/orgs/{org}/agents/enrollment-tokens"),
            Some(&app.admin_token),
            Some(json!({ "website_id": site, "name": "a" })),
        )
        .await;
    let token = tok["enrollment_token"].as_str().unwrap();
    let enroll = |v: &str| json!({ "enrollment_token": token, "agent_name": "a", "agent_version": "1", "protocol_version": v });

    let (s, b) = app
        .call("POST", "/api/v1/agents/enroll", None, Some(enroll("2")))
        .await;
    assert_eq!(s, StatusCode::UPGRADE_REQUIRED, "{b}");
    let (s, e) = app
        .call("POST", "/api/v1/agents/enroll", None, Some(enroll("1")))
        .await;
    assert_eq!(s, StatusCode::OK, "{e}");
    assert_eq!(e["website_id"], site.to_string());
    assert!(e["secret"].as_str().unwrap().len() > 40);
    let (s, _) = app
        .call("POST", "/api/v1/agents/enroll", None, Some(enroll("1")))
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "token is single-use");

    let (s, _) = app
        .call("POST", "/api/v1/agents/enroll", None,
            Some(json!({ "enrollment_token": "enr_forged", "agent_name": "a", "agent_version": "1", "protocol_version": "1" })))
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);

    // the secret is stored encrypted, never in plaintext
    let stored: Vec<u8> = sqlx::query_scalar("SELECT secret_ciphertext FROM agent_credentials")
        .fetch_one(&app.db.owner)
        .await
        .unwrap();
    let secret = e["secret"].as_str().unwrap().as_bytes();
    assert!(!stored.windows(secret.len()).any(|w| w == secret));
}

#[tokio::test]
async fn expired_enrollment_token_is_rejected() {
    let (app, org, site) = setup().await;
    let (_, tok) = app
        .call(
            "POST",
            &format!("/api/v1/orgs/{org}/agents/enrollment-tokens"),
            Some(&app.admin_token),
            Some(json!({ "website_id": site, "name": "a", "expires_in_seconds": 60 })),
        )
        .await;
    sqlx::query("UPDATE agent_enrollment_tokens SET expires_at = now() - interval '1 second'")
        .execute(&app.db.owner)
        .await
        .unwrap();
    let (s, _) = app
        .call("POST", "/api/v1/agents/enroll", None,
            Some(json!({ "enrollment_token": tok["enrollment_token"], "agent_name": "a", "agent_version": "1", "protocol_version": "1" })))
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn signed_heartbeat_and_rejections() {
    let (app, org, site) = setup().await;
    let agent = enroll_agent(&app, org, site).await;
    let path = "/api/v1/agents/heartbeat";
    let now = Utc::now().timestamp();

    let (s, b) = app.send(agent.request(path, &hb())).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    assert_eq!(b["emergency_stop"], false);
    assert_eq!(b["heartbeat_interval_secs"], 60);

    // replay: identical nonce
    let n = nonce();
    let (s, _) = app
        .send(agent.signed_request("POST", path, &hb(), now, &n))
        .await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = app
        .send(agent.signed_request("POST", path, &hb(), now, &n))
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "replayed nonce");

    // stale and future timestamps
    let (s, _) = app
        .send(agent.signed_request("POST", path, &hb(), now - 301, &nonce()))
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, _) = app
        .send(agent.signed_request("POST", path, &hb(), now + 301, &nonce()))
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);

    // tampered body: sign one body, send another
    let mut req = agent.signed_request("POST", path, &hb(), now, &nonce());
    *req.body_mut() =
        axum::body::Body::from(json!({ "agent_version": "9.9.9", "status": "ok" }).to_string());
    let (s, _) = app.send(req).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);

    // signature for a different path
    let mut req = agent.signed_request("POST", "/api/v1/agents/capabilities", &hb(), now, &nonce());
    *req.uri_mut() = path.parse().unwrap();
    let (s, _) = app.send(req).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);

    // wrong secret
    let forged = common::AgentClient {
        key_id: agent.key_id.clone(),
        secret: "oaps_guess".into(),
        agent_id: agent.agent_id,
    };
    let (s, _) = app.send(forged.request(path, &hb())).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);

    // a session token is not an agent credential
    let (s, _) = app
        .call("POST", path, Some(&app.admin_token), Some(hb()))
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);

    // oversized diagnostic details
    let big = json!({ "agent_version": "1", "status": "degraded", "details": { "blob": "x".repeat(9000) } });
    let (s, _) = app.send(agent.request(path, &big)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    // heartbeat is visible to administrators
    let (_, detail) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{org}/agents/{}", agent.agent_id),
            Some(&app.admin_token),
            None,
        )
        .await;
    assert_eq!(detail["connection"], "connected");
    assert_eq!(detail["health"], "ok");
    assert_eq!(detail["agent_version"], "1.4.3");
}

#[tokio::test]
async fn capabilities_are_validated_and_replaced() {
    let (app, org, site) = setup().await;
    let agent = enroll_agent(&app, org, site).await;
    let path = "/api/v1/agents/capabilities";
    let caps = json!({ "capabilities": [
        { "name": "seo.meta.read", "version": "1", "risk": "read" },
        { "name": "seo.meta.write", "version": "1", "risk": "low" },
        { "name": "cms.page.publish", "version": "2", "risk": "high" }
    ]});
    let (s, b) = app.send(agent.request(path, &caps)).await;
    assert_eq!((s, b["accepted"].as_u64()), (StatusCode::OK, Some(3)));

    let (s, _) = app
        .send(agent.request(
            path,
            &json!({ "capabilities": [{ "name": "Shell.Exec", "version": "1", "risk": "high" }] }),
        ))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let dup = json!({ "capabilities": [{ "name": "a.b", "version": "1", "risk": "read" }, { "name": "a.b", "version": "1", "risk": "read" }] });
    let (s, _) = app.send(agent.request(path, &dup)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    let (s, _) = app.send(agent.request(path, &json!({ "capabilities": [{ "name": "seo.meta.read", "version": "1", "risk": "read" }] }))).await;
    assert_eq!(s, StatusCode::OK);
    let (_, detail) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{org}/agents/{}", agent.agent_id),
            Some(&app.admin_token),
            None,
        )
        .await;
    assert_eq!(
        detail["capabilities"].as_array().unwrap().len(),
        1,
        "set replaced, not merged"
    );
}

#[tokio::test]
async fn rotation_overlap_and_revocation() {
    let (app, org, site) = setup().await;
    let old = enroll_agent(&app, org, site).await;
    let (s, r) = app
        .send(old.request("/api/v1/agents/credentials/rotate", &json!({})))
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    let new = common::AgentClient {
        key_id: r["key_id"].as_str().unwrap().into(),
        secret: r["secret"].as_str().unwrap().into(),
        agent_id: old.agent_id,
    };
    assert_ne!(new.key_id, old.key_id);

    // both work during the overlap window
    for c in [&old, &new] {
        let (s, _) = app.send(c.request("/api/v1/agents/heartbeat", &hb())).await;
        assert_eq!(s, StatusCode::OK);
    }
    // once the overlap ends, only the new one works
    sqlx::query(
        "UPDATE agent_credentials SET expires_at = now() - interval '1 second' WHERE key_id = $1",
    )
    .bind(&old.key_id)
    .execute(&app.db.owner)
    .await
    .unwrap();
    let (s, _) = app
        .send(old.request("/api/v1/agents/heartbeat", &hb()))
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, _) = app
        .send(new.request("/api/v1/agents/heartbeat", &hb()))
        .await;
    assert_eq!(s, StatusCode::OK);

    // revocation is immediate
    let (s, rv) = app
        .call(
            "POST",
            &format!("/api/v1/orgs/{org}/agents/{}/revoke", old.agent_id),
            Some(&app.admin_token),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(rv["credentials_revoked"], 2);
    let (s, _) = app
        .send(new.request("/api/v1/agents/heartbeat", &hb()))
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn emergency_stop_reaches_agents() {
    let (app, org, site) = setup().await;
    let agent = enroll_agent(&app, org, site).await;
    let stop = |b: serde_json::Value| b["emergency_stop"].as_bool().unwrap();

    let (_, b) = app
        .send(agent.request("/api/v1/agents/heartbeat", &hb()))
        .await;
    assert!(!stop(b));
    let (s, _) = app
        .call(
            "PUT",
            "/api/v1/admin/emergency-stop",
            Some(&app.admin_token),
            Some(json!({ "active": true })),
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (_, b) = app
        .send(agent.request("/api/v1/agents/heartbeat", &hb()))
        .await;
    assert!(stop(b), "global stop");
    app.call(
        "PUT",
        "/api/v1/admin/emergency-stop",
        Some(&app.admin_token),
        Some(json!({ "active": false })),
    )
    .await;

    let (_, projects) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{org}/projects"),
            Some(&app.admin_token),
            None,
        )
        .await;
    let pid = projects["items"][0]["id"].as_str().unwrap();
    app.call(
        "PATCH",
        &format!("/api/v1/orgs/{org}/projects/{pid}"),
        Some(&app.admin_token),
        Some(json!({ "emergency_stop": true })),
    )
    .await;
    let (_, b) = app
        .send(agent.request("/api/v1/agents/heartbeat", &hb()))
        .await;
    assert!(stop(b), "project stop");
}

#[tokio::test]
async fn agent_requests_are_rate_limited_per_key() {
    let app = TestApp::with_limits(common::Limits {
        login_per_minute: 1000,
        agent_per_minute: 2,
    })
    .await;
    let org = app.org("rl").await;
    let (_, site) = app.site(&app.admin_token, org, "rl.example.com").await;
    let agent = enroll_agent(&app, org, site).await;
    let mut codes = vec![];
    for _ in 0..3 {
        codes.push(
            app.send(agent.request("/api/v1/agents/heartbeat", &hb()))
                .await
                .0,
        );
    }
    assert_eq!(
        codes,
        vec![
            StatusCode::OK,
            StatusCode::OK,
            StatusCode::TOO_MANY_REQUESTS
        ]
    );
}
