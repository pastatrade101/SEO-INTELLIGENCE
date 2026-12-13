//! Optional, isolated browser rendering. Chromium runs without network or
//! host mounts; only bounded, explicitly approved requests are proxied by
//! the crawler. A missing Docker runtime or image fails closed.
use std::future::Future;
use std::process::Stdio;
use std::time::Duration;

use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use url::Url;
use uuid::Uuid;

const BRIDGE: &str = include_str!("render_bridge.cjs");
const DEFAULT_IMAGE: &str = "seo-intelligence-renderer:local";
const MAX_RESPONSE: usize = 1024 * 1024;
const MAX_PROTOCOL_LINE: usize = 12 * 1024 * 1024;

#[derive(Debug)]
pub struct RenderedPage {
    pub html: String,
    pub requested: u64,
    pub blocked: u64,
}

/// A response returned by the crawler's guarded, paced fetcher.
pub struct Resource {
    pub status: u16,
    pub content_type: Option<String>,
    pub location: Option<String>,
    pub body: Vec<u8>,
}

/// Render a single pre-fetched HTML page. `fetch` must enforce scope,
/// robots.txt, SSRF protection and pacing; it must not follow redirects.
pub async fn render<F, Fut>(
    url: &Url,
    html: &str,
    csp: Option<&str>,
    mut fetch: F,
) -> Result<RenderedPage, String>
where
    F: FnMut(Url) -> Fut,
    Fut: Future<Output = Option<Resource>>,
{
    let name = format!("seo-render-{}", Uuid::new_v4().simple());
    let image = std::env::var("SEO_RENDERER_IMAGE").unwrap_or_else(|_| DEFAULT_IMAGE.into());
    // Do not accept options in place of an image name.
    if image.is_empty() || image.starts_with('-') || image.chars().any(char::is_whitespace) {
        return Err("Invalid renderer image configuration".into());
    }
    let mut child = Command::new("docker")
        .args([
            "run",
            "--rm",
            "-i",
            "--name",
            &name,
            "--network",
            "none",
            "--read-only",
            "--tmpfs",
            "/tmp:rw,nosuid,size=256m",
            "--memory",
            "768m",
            "--cpus",
            "1",
            "--pids-limit",
            "128",
            "--cap-drop",
            "ALL",
            "--security-opt",
            "no-new-privileges",
            "--user",
            "65534:65534",
            "--env",
            "HOME=/tmp",
            "--env",
            "XDG_CONFIG_HOME=/tmp",
            "--env",
            "XDG_CACHE_HOME=/tmp",
            "--entrypoint",
            "node",
            &image,
            "-e",
            BRIDGE,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| "Docker renderer could not be started".to_string())?;
    // When Stop drops this future mid-render, the normal cleanup below never
    // runs; the guard removes the container instead.
    let mut guard = ContainerGuard(Some(name.clone()));
    let Some(mut stdin) = child.stdin.take() else {
        return Err("Renderer input unavailable".into());
    };
    let Some(stdout) = child.stdout.take() else {
        return Err("Renderer output unavailable".into());
    };
    let mut reader = BufReader::new(stdout);
    let result = tokio::time::timeout(Duration::from_secs(45), async {
        let init = json!({"type":"init", "url":url.as_str(), "body":STANDARD.encode(html), "csp":csp});
        stdin.write_all(format!("{init}\n").as_bytes()).await.map_err(|_| "Renderer input failed")?;
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).await.map_err(|_| "Renderer output failed")? == 0 {
                return Err("Renderer stopped before returning a page".to_string());
            }
            if line.len() > MAX_PROTOCOL_LINE { return Err("Renderer output exceeded its limit".to_string()); }
            let message: Value = serde_json::from_str(&line).map_err(|_| "Invalid renderer output")?;
            match message["type"].as_str() {
                Some("request") => {
                    let id = message["id"].as_u64().ok_or("Invalid renderer request")?;
                    let resource = match message["url"].as_str().and_then(|u| Url::parse(u).ok()) {
                        Some(u) => fetch(u).await,
                        None => None,
                    };
                    let reply = if let Some(resource) = resource.filter(|r| r.body.len() <= MAX_RESPONSE) {
                        let mut headers = Vec::new();
                        if let Some(value) = resource.content_type { headers.push(json!({"name":"Content-Type", "value":value})); }
                        if let Some(value) = resource.location { headers.push(json!({"name":"Location", "value":value})); }
                        json!({"type":"response", "id":id, "status":resource.status, "headers":headers, "body":STANDARD.encode(resource.body)})
                    } else { json!({"type":"response", "id":id}) };
                    stdin.write_all(format!("{reply}\n").as_bytes()).await.map_err(|_| "Renderer input failed")?;
                }
                Some("result") => return Ok(RenderedPage {
                    html: message["html"].as_str().ok_or("Rendered HTML missing")?.to_string(),
                    requested: message["requested"].as_u64().unwrap_or(0),
                    blocked: message["blocked"].as_u64().unwrap_or(0),
                }),
                Some("error") => return Err("Browser rendering failed".into()),
                _ => return Err("Unexpected renderer output".into()),
            }
        }
    }).await.unwrap_or_else(|_| Err("Browser rendering timed out".into()));
    let _ = child.kill().await;
    // Killing the CLI alone does not reliably remove its container.
    let _ = Command::new("docker")
        .args(["rm", "-f", &name])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await;
    guard.0 = None;
    result
}

/// Removes a renderer container if its render was abandoned (the future was
/// dropped, for example when a person stopped the crawl).
struct ContainerGuard(Option<String>);

impl Drop for ContainerGuard {
    fn drop(&mut self) {
        if let Some(name) = self.0.take() {
            // Fire and forget: Drop cannot await. std::process keeps working
            // even while the async runtime is shutting down.
            let _ = std::process::Command::new("docker")
                .args(["rm", "-f", &name])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    #[tokio::test]
    async fn isolated_browser_runs_javascript_and_only_receives_approved_resources() {
        if std::env::var_os("SEO_TEST_RENDERER").is_none() {
            return; // The browser image is optional for ordinary builds.
        }
        let calls = Arc::new(AtomicUsize::new(0));
        let origin = Url::parse("https://fixture.example/").expect("fixture URL");
        let result = render(
            &origin,
            "<html><head><title>Raw</title></head><body><div id='app'></div><script src='/app.js'></script></body></html>",
            None,
            |url| {
                let calls = calls.clone();
                async move {
                    calls.fetch_add(1, Ordering::SeqCst);
                    if url.as_str() != "https://fixture.example/app.js" { return None; }
                    Some(Resource {
                        status: 200,
                        content_type: Some("application/javascript".into()),
                        location: None,
                        body: b"document.title='Rendered'; document.querySelector('#app').innerHTML='<h1>JavaScript heading</h1>'; fetch('http://127.0.0.1:9999/private').catch(() => {});".to_vec(),
                    })
                }
            },
        ).await.expect("isolated browser render");
        assert!(
            result.html.contains("JavaScript heading"),
            "{}",
            result.html
        );
        assert!(
            result.html.contains("<title>Rendered</title>"),
            "{}",
            result.html
        );
        assert!(
            result.blocked >= 1,
            "private request must be denied: {result:?}"
        );
        assert!(calls.load(Ordering::SeqCst) >= 2);
    }
}
