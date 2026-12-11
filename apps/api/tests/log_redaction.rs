//! Threat T13: secrets never appear in logs. In its own test binary because
//! it installs a global tracing subscriber.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use axum::http::StatusCode;
use common::{TestApp, PASSWORD};
use serde_json::json;

#[tokio::test]
async fn secrets_never_appear_in_logs() {
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct Buf(Arc<Mutex<Vec<u8>>>);
    impl std::io::Write for Buf {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    let buf = Buf::default();
    let writer = buf.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_writer(move || writer.clone())
        .finish();
    // Global (not thread-local) so callsite interest is never cached as disabled.
    tracing::subscriber::set_global_default(subscriber).unwrap();

    let app = TestApp::new().await;
    let org = app.org("logs").await;
    let (_, site) = app.site(&app.admin_token, org, "logs.example.com").await;
    let agent = common::enroll_agent(&app, org, site).await;
    let (s, _) = app
        .send(agent.request(
            "/api/v1/agents/heartbeat",
            &json!({ "agent_version": "1", "status": "ok" }),
        ))
        .await;
    assert_eq!(s, StatusCode::OK);

    let logs = String::from_utf8(buf.0.lock().unwrap().clone()).unwrap();
    assert!(
        logs.contains("/api/v1/agents/heartbeat"),
        "request logging is active"
    );
    for secret in [app.admin_token.as_str(), PASSWORD, agent.secret.as_str()] {
        assert!(!logs.contains(secret), "secret leaked into logs");
    }
}
