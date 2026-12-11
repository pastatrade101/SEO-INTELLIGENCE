//! Acceptance criterion #19 (strict tenant isolation) and role-based access.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use axum::http::StatusCode;
use common::TestApp;
use seo_db::TenantTx;
use serde_json::json;
use uuid::Uuid;

#[tokio::test]
async fn row_level_security_holds_even_without_query_filters() {
    let app = TestApp::new().await;
    let t = app.admin_token.clone();
    let org_a = app.org("tenant-a").await;
    let org_b = app.org("tenant-b").await;
    app.site(&t, org_a, "a.example.com").await;
    app.site(&t, org_b, "b.example.com").await;
    let pool = &app.db.app; // the API's runtime role (no BYPASSRLS)

    // No tenant bound: nothing is visible (fail closed).
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM websites")
        .fetch_one(pool)
        .await
        .unwrap();
    assert_eq!(n, 0);

    // Tenant A bound: an unfiltered query only sees A's rows.
    let mut tx = TenantTx::begin(pool, org_a).await.unwrap();
    let domains: Vec<String> = sqlx::query_scalar("SELECT primary_domain FROM websites")
        .fetch_all(tx.conn())
        .await
        .unwrap();
    assert_eq!(domains, vec!["a.example.com"]);
    let orgs: Vec<Uuid> = sqlx::query_scalar("SELECT DISTINCT organization_id FROM projects")
        .fetch_all(tx.conn())
        .await
        .unwrap();
    assert_eq!(orgs, vec![org_a]);

    // Writing a row for tenant B from tenant A's transaction is refused.
    let ws_b: Uuid = {
        let mut txb = TenantTx::begin(pool, org_b).await.unwrap();
        sqlx::query_scalar("SELECT id FROM workspaces")
            .fetch_one(txb.conn())
            .await
            .unwrap()
    };
    let err =
        sqlx::query("INSERT INTO workspaces (id, organization_id, name) VALUES ($1, $2, 'evil')")
            .bind(Uuid::now_v7())
            .bind(org_b)
            .execute(tx.conn())
            .await
            .unwrap_err();
    assert!(err.to_string().contains("row-level security"), "{err}");
    drop(tx);

    // Updating or deleting B's rows from A's context affects nothing.
    let mut tx = TenantTx::begin(pool, org_a).await.unwrap();
    let n = sqlx::query("UPDATE workspaces SET name = 'pwned' WHERE id = $1")
        .bind(ws_b)
        .execute(tx.conn())
        .await
        .unwrap()
        .rows_affected();
    assert_eq!(n, 0);
    let n = sqlx::query("DELETE FROM workspaces WHERE id = $1")
        .bind(ws_b)
        .execute(tx.conn())
        .await
        .unwrap()
        .rows_affected();
    assert_eq!(n, 0);
    tx.commit().await.unwrap();

    // A child row cannot reference a parent from another tenant even when
    // RLS context is set to the child's tenant (composite foreign keys).
    let mut tx = TenantTx::begin(pool, org_a).await.unwrap();
    let err = sqlx::query(
        "INSERT INTO projects (id, organization_id, workspace_id, name) VALUES ($1, $2, $3, 'x')",
    )
    .bind(Uuid::now_v7())
    .bind(org_a)
    .bind(ws_b)
    .execute(tx.conn())
    .await
    .unwrap_err();
    assert!(err.to_string().contains("foreign key"), "{err}");
}

#[tokio::test]
async fn api_never_crosses_organizations() {
    let app = TestApp::new().await;
    let org_a = app.org("org-a").await;
    let org_b = app.org("org-b").await;
    let alice = app.member(org_a, "alice@example.com", "owner").await;
    let bob = app.member(org_b, "bob@example.com", "owner").await;
    let (proj_a, site_a) = app.site(&alice, org_a, "alice.example.com").await;
    let (_, site_b) = app.site(&bob, org_b, "bob.example.com").await;

    // Bob cannot see org A at all; non-members get 404, not 403.
    for path in [
        format!("/api/v1/orgs/{org_a}"),
        format!("/api/v1/orgs/{org_a}/websites"),
        format!("/api/v1/orgs/{org_a}/websites/{site_a}"),
        format!("/api/v1/orgs/{org_a}/projects/{proj_a}"),
        format!("/api/v1/orgs/{org_a}/audit-logs"),
        format!("/api/v1/orgs/{org_a}/members"),
    ] {
        let (s, _) = app.call("GET", &path, Some(&bob), None).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{path}");
    }

    // Bob cannot reach A's website through his own organization's path.
    let (s, _) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{org_b}/websites/{site_a}"),
            Some(&bob),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = app
        .call(
            "PATCH",
            &format!("/api/v1/orgs/{org_b}/websites/{site_a}"),
            Some(&bob),
            Some(json!({ "name": "pwned" })),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = app
        .call(
            "POST",
            &format!("/api/v1/orgs/{org_b}/websites/{site_a}/domains"),
            Some(&bob),
            Some(json!({ "hostname": "evil.example.com", "kind": "alias" })),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // Bob cannot create a project in A's workspace via his own org.
    let (_, ws_a) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{org_a}/workspaces"),
            Some(&alice),
            None,
        )
        .await;
    let (s, _) = app
        .call(
            "POST",
            &format!("/api/v1/orgs/{org_b}/projects"),
            Some(&bob),
            Some(json!({ "workspace_id": ws_a["items"][0]["id"], "name": "steal" })),
        )
        .await;
    assert_eq!(
        s,
        StatusCode::BAD_REQUEST,
        "foreign workspace is an invalid reference"
    );

    // Bob cannot mint an agent enrollment token for A's website.
    let (s, _) = app
        .call(
            "POST",
            &format!("/api/v1/orgs/{org_b}/agents/enrollment-tokens"),
            Some(&bob),
            Some(json!({ "website_id": site_a, "name": "x" })),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // Listings only contain the caller's data.
    let (_, list) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{org_b}/websites"),
            Some(&bob),
            None,
        )
        .await;
    let ids: Vec<&str> = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec![site_b.to_string()]);
    let (_, orgs) = app.call("GET", "/api/v1/orgs", Some(&bob), None).await;
    assert_eq!(orgs["items"].as_array().unwrap().len(), 1);

    // Same domain may exist in two different organizations (separate clients).
    let (_, ws_b) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{org_b}/projects"),
            Some(&bob),
            None,
        )
        .await;
    let (s, _) = app
        .call("POST", &format!("/api/v1/orgs/{org_b}/websites"), Some(&bob),
            Some(json!({ "project_id": ws_b["items"][0]["id"], "name": "x", "primary_domain": "alice.example.com" })))
        .await;
    assert_eq!(s, StatusCode::CREATED);
}

#[tokio::test]
async fn role_permissions_are_enforced() {
    let app = TestApp::new().await;
    let org = app.org("roles").await;
    let owner = app.member(org, "owner@example.com", "owner").await;
    let viewer = app.member(org, "viewer@example.com", "viewer").await;
    let editor = app.member(org, "editor@example.com", "editor").await;
    let admin = app.member(org, "admin2@example.com", "admin").await;
    let (_, site) = app.site(&owner, org, "roles.example.com").await;

    // viewer: read only
    let (s, _) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{org}/websites/{site}"),
            Some(&viewer),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let (s, b) = app
        .call(
            "POST",
            &format!("/api/v1/orgs/{org}/workspaces"),
            Some(&viewer),
            Some(json!({ "name": "nope" })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{b}");
    let (s, _) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{org}/audit-logs"),
            Some(&viewer),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    // editor: manages projects but not agents or members
    let (s, _) = app
        .call(
            "POST",
            &format!("/api/v1/orgs/{org}/workspaces"),
            Some(&editor),
            Some(json!({ "name": "editor-ws" })),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED);
    let (s, _) = app
        .call(
            "POST",
            &format!("/api/v1/orgs/{org}/agents/enrollment-tokens"),
            Some(&editor),
            Some(json!({ "website_id": site, "name": "x" })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = app
        .call(
            "PUT",
            &format!("/api/v1/orgs/{org}/members"),
            Some(&editor),
            Some(json!({ "email": "viewer@example.com", "role": "admin" })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    // admin: cannot escalate anyone (including themselves) to owner, cannot touch owners
    let (s, _) = app
        .call(
            "PUT",
            &format!("/api/v1/orgs/{org}/members"),
            Some(&admin),
            Some(json!({ "email": "admin2@example.com", "role": "owner" })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = app
        .call(
            "PUT",
            &format!("/api/v1/orgs/{org}/members"),
            Some(&admin),
            Some(json!({ "email": "owner@example.com", "role": "viewer" })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = app
        .call(
            "PUT",
            &format!("/api/v1/orgs/{org}/members"),
            Some(&admin),
            Some(json!({ "email": "viewer@example.com", "role": "editor" })),
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = app
        .call(
            "PATCH",
            &format!("/api/v1/orgs/{org}"),
            Some(&admin),
            Some(json!({ "emergency_stop": true })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "org settings are owner-only");

    // owners: the last owner cannot be removed or demoted
    let (_, members) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{org}/members"),
            Some(&owner),
            None,
        )
        .await;
    let owner_ids: Vec<String> = members["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["role"] == "owner")
        .map(|m| m["user_id"].as_str().unwrap().to_string())
        .collect();
    // the platform admin created the org and is also an owner; remove them first
    for id in &owner_ids[..owner_ids.len() - 1] {
        let (s, _) = app
            .call(
                "DELETE",
                &format!("/api/v1/orgs/{org}/members/{id}"),
                Some(&owner),
                None,
            )
            .await;
        assert_eq!(s, StatusCode::NO_CONTENT);
    }
    let last = owner_ids.last().unwrap();
    let (s, _) = app
        .call(
            "DELETE",
            &format!("/api/v1/orgs/{org}/members/{last}"),
            Some(&owner),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, _) = app
        .call(
            "PUT",
            &format!("/api/v1/orgs/{org}/members"),
            Some(&owner),
            Some(json!({ "email": "owner@example.com", "role": "viewer" })),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
}

#[tokio::test]
async fn audit_log_is_append_only() {
    let app = TestApp::new().await;
    let org = app.org("audit").await;
    for pool in [&app.db.app, &app.db.worker, &app.db.owner] {
        let mut tx = TenantTx::begin(pool, org).await.unwrap();
        let err = sqlx::query("UPDATE audit_logs SET action = 'tampered'")
            .execute(tx.conn())
            .await;
        // Either zero rows visible (RLS) or rejected by the trigger; never modified.
        if let Ok(r) = err {
            assert_eq!(r.rows_affected(), 0);
        }
        drop(tx);
        let mut tx = TenantTx::begin(pool, org).await.unwrap();
        let del = sqlx::query("DELETE FROM audit_logs")
            .execute(tx.conn())
            .await;
        if let Ok(r) = del {
            assert_eq!(r.rows_affected(), 0);
        }
    }
    // the owner role sees every row (no RLS bypass needed for the check) and is still refused
    let err = sqlx::query("UPDATE audit_logs SET action = 'tampered'")
        .execute(&app.db.owner)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("append-only"), "{err}");
}

#[tokio::test]
async fn runtime_role_checks() {
    let app = TestApp::new().await;
    assert!(
        seo_db::check_runtime_role(&app.db.app, seo_db::RuntimeRole::Api)
            .await
            .is_ok()
    );
    assert!(
        seo_db::check_runtime_role(&app.db.worker, seo_db::RuntimeRole::Api)
            .await
            .is_err(),
        "BYPASSRLS role refused for the API"
    );
    assert!(
        seo_db::check_runtime_role(&app.db.worker, seo_db::RuntimeRole::Worker)
            .await
            .is_ok()
    );
    assert!(
        seo_db::check_runtime_role(&app.db.app, seo_db::RuntimeRole::Worker)
            .await
            .is_err()
    );
}
