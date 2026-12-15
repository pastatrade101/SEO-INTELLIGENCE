//! Test-message checks against a local site and a local IMAP server. The IMAP
//! fixture searches raw message text only (no decoding), like some real
//! servers, so a quoted-printable confirmation is found by the fallback.

use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Json, Router};
use seo_fetch::{FetchConfig, Fetcher, IpPolicy, StaticResolver};
use seo_monitoring::*;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

const HOST: &str = "forms.fixture-seo.net";
const LOCAL: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
const MAILBOX: &str = "monitor@fixture-seo.net";

type Store = Arc<Mutex<Vec<(u32, String)>>>;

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

/// A thank-you e-mail as a site would send it: quoted-printable, with a soft
/// line break in the middle of the echoed subject.
fn thank_you(subject: &str) -> String {
    let encoded = subject.replace('–', "=E2=80=93");
    let (a, b) = encoded.split_at(encoded.len() / 2);
    format!(
        "From: Site <hello@fixture-seo.net>\r\nTo: {MAILBOX}\r\nSubject: We received your message\r\n\
         Content-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\n\
         Thank you. Subject: {a}=\r\n{b}\r\n"
    )
}

#[derive(Clone)]
struct Site {
    store: Store,
    posts: Arc<Mutex<Vec<Value>>>,
}

async fn site_fixture(store: Store) -> (u16, Arc<Mutex<Vec<Value>>>) {
    let posts = Arc::new(Mutex::new(Vec::new()));
    let state = Site {
        store,
        posts: posts.clone(),
    };
    let app = Router::new()
        .route(
            "/api/contact",
            post(
                |State(s): State<Site>, Json(body): Json<Value>| async move {
                    s.posts.lock().expect("lock").push(body.clone());
                    let subject = body["subject"].as_str().unwrap_or_default().to_string();
                    let mut store = s.store.lock().expect("lock");
                    let uid = store.last().map_or(1, |(u, _)| u + 1);
                    store.push((uid, thank_you(&subject)));
                    (StatusCode::CREATED, Json(json!({"data": {"id": uid}})))
                },
            ),
        )
        .route(
            "/api/quiet",
            // Like a spam filter that answers "sent" and e-mails nobody.
            post(
                |State(s): State<Site>, Json(body): Json<Value>| async move {
                    s.posts.lock().expect("lock").push(body);
                    (StatusCode::CREATED, Json(json!({"ok": true})))
                },
            ),
        )
        .route(
            "/api/refuse",
            post(|| async {
                (
                    StatusCode::UNPROCESSABLE_ENTITY,
                    Json(json!({"message": "Email is invalid"})),
                )
            }),
        )
        .with_state(state);
    let l = tokio::net::TcpListener::bind((LOCAL, 0))
        .await
        .expect("bind");
    let port = l.local_addr().expect("addr").port();
    tokio::spawn(async move { axum::serve(l, app).await.expect("serve") });
    (port, posts)
}

/// A tiny IMAP server: LOGIN, EXAMINE, NOOP, UID SEARCH, UID FETCH, LOGOUT.
async fn imap_fixture(store: Store) -> u16 {
    let l = tokio::net::TcpListener::bind((LOCAL, 0))
        .await
        .expect("bind");
    let port = l.local_addr().expect("addr").port();
    tokio::spawn(async move {
        loop {
            let Ok((sock, _)) = l.accept().await else {
                return;
            };
            let store = store.clone();
            tokio::spawn(async move {
                let (r, mut w) = sock.into_split();
                let mut r = BufReader::new(r);
                w.write_all(b"* OK fixture ready\r\n").await.ok();
                let mut line = String::new();
                while r.read_line(&mut line).await.unwrap_or(0) > 0 {
                    let cmd = line.trim_end().to_string();
                    line.clear();
                    let (tag, rest) = cmd.split_once(' ').unwrap_or((&cmd, ""));
                    let reply = |s: &str| format!("{s}\r\n");
                    let out = if rest.starts_with("LOGIN") {
                        if rest.ends_with("\"secret\"") {
                            reply(&format!("{tag} OK signed in"))
                        } else {
                            reply(&format!(
                                "{tag} NO [AUTHENTICATIONFAILED] Authentication failed."
                            ))
                        }
                    } else if rest.starts_with("EXAMINE") {
                        let next = store.lock().expect("lock").last().map_or(1, |(u, _)| u + 1);
                        format!("* OK [UIDNEXT {next}] next\r\n{tag} OK [READ-ONLY] done\r\n")
                    } else if rest.starts_with("UID SEARCH") {
                        let msgs = store.lock().expect("lock").clone();
                        let uids: Vec<u32> = if let Some(i) = rest.find("TEXT \"") {
                            let needle = rest[i + 6..].trim_end_matches('"').to_ascii_lowercase();
                            msgs.iter()
                                .filter(|(_, m)| m.to_ascii_lowercase().contains(&needle))
                                .map(|(u, _)| *u)
                                .collect()
                        } else {
                            let from: u32 = rest
                                .trim_start_matches("UID SEARCH UID ")
                                .trim_end_matches(":*")
                                .parse()
                                .unwrap_or(1);
                            let mut u: Vec<u32> = msgs
                                .iter()
                                .map(|(u, _)| *u)
                                .filter(|u| *u >= from)
                                .collect();
                            if u.is_empty() {
                                u.extend(msgs.last().map(|(u, _)| *u));
                            }
                            u
                        };
                        let list: Vec<String> = uids.iter().map(u32::to_string).collect();
                        format!("* SEARCH {}\r\n{tag} OK search done\r\n", list.join(" "))
                    } else if rest.starts_with("UID FETCH") {
                        let uid: u32 = rest
                            .split_whitespace()
                            .nth(2)
                            .and_then(|n| n.parse().ok())
                            .unwrap_or(0);
                        let msg = store
                            .lock()
                            .expect("lock")
                            .iter()
                            .find(|(u, _)| *u == uid)
                            .map(|(_, m)| m.clone());
                        match msg {
                            Some(m) if rest.contains("BODY.PEEK") => format!(
                                "* {uid} FETCH (UID {uid} BODY[]<0> {{{}}}\r\n{m})\r\n{tag} OK fetched\r\n",
                                m.len()
                            ),
                            Some(_) => {
                                let now = chrono::Utc::now().format("%d-%b-%Y %H:%M:%S +0000");
                                format!("* {uid} FETCH (UID {uid} INTERNALDATE \"{now}\")\r\n{tag} OK fetched\r\n")
                            }
                            None => reply(&format!("{tag} OK nothing")),
                        }
                    } else if rest.starts_with("LOGOUT") {
                        let _ = w
                            .write_all(format!("* BYE\r\n{tag} OK bye\r\n").as_bytes())
                            .await;
                        return;
                    } else {
                        reply(&format!("{tag} OK done"))
                    };
                    if w.write_all(out.as_bytes()).await.is_err() {
                        return;
                    }
                }
            });
        }
    });
    port
}

fn inbox(port: u16, password: &str) -> ImapInbox {
    ImapInbox::new(
        ImapSettings {
            host: "127.0.0.1".into(),
            port,
            tls: false,
            user: MAILBOX.into(),
            password: password.into(),
            address: MAILBOX.into(),
        },
        default_roots(),
    )
}

fn config(page: &str) -> SubmitConfig {
    serde_json::from_value(json!({
        "page": page,
        "fields": {
            "full_name": "Site Monitor (test)",
            "email": "{mailbox}",
            "subject": "SITE MONITOR TEST – please ignore ({ref})",
            "message": "Automatic weekly test of the contact form. Reference {ref}."
        },
        "wait_seconds": 1,
        "consent": {"agreed_by": "Client owner", "agreed_on": "2026-12-15", "how": "WhatsApp"}
    }))
    .expect("config")
}

const POLL: Duration = Duration::from_millis(50);

#[tokio::test]
async fn a_confirmed_test_passes_and_is_never_sent_twice() {
    let store: Store = Arc::new(Mutex::new(vec![(
        7,
        "From: old@example.com\r\n\r\nAn older message.\r\n".to_string(),
    )]));
    let (site, posts) = site_fixture(store.clone()).await;
    let imap = imap_fixture(store.clone()).await;
    let f = fetcher();
    let ib = inbox(imap, "secret");
    let page = format!("http://{HOST}:{site}/contact");
    let target = format!("http://{HOST}:{site}/api/contact");

    let r = check_submit(&f, &target, &config(&page), Some(&ib), "SM-1A2B3C4D", POLL).await;
    assert_eq!(r.outcome, "up", "{:?}", r.error);
    assert_eq!(r.status_code, Some(201));
    assert!(
        r.details["arrived_after_seconds"].is_number(),
        "{}",
        r.details
    );
    {
        let posts = posts.lock().expect("lock");
        assert_eq!(posts.len(), 1);
        assert_eq!(posts[0]["email"], MAILBOX);
        assert_eq!(
            posts[0]["subject"],
            "SITE MONITOR TEST – please ignore (SM-1A2B3C4D)"
        );
    }

    // The same run again (a retried job): the inbox already has it, nothing is sent.
    let again = check_submit(&f, &target, &config(&page), Some(&ib), "SM-1A2B3C4D", POLL).await;
    assert_eq!(again.outcome, "up", "{:?}", again.error);
    assert!(
        again.details["already_confirmed_at"].is_string(),
        "{}",
        again.details
    );
    assert_eq!(posts.lock().expect("lock").len(), 1);
}

#[tokio::test]
async fn silence_refusals_and_inbox_trouble_are_reported() {
    let store: Store = Arc::new(Mutex::new(Vec::new()));
    let (site, posts) = site_fixture(store.clone()).await;
    let imap = imap_fixture(store.clone()).await;
    let f = fetcher();
    let page = format!("http://{HOST}:{site}/contact");

    // Accepted, but no e-mail comes.
    let quiet = check_submit(
        &f,
        &format!("http://{HOST}:{site}/api/quiet"),
        &config(&page),
        Some(&inbox(imap, "secret")),
        "SM-00000001",
        POLL,
    )
    .await;
    assert_eq!(quiet.outcome, "down");
    let e = quiet.error.unwrap_or_default();
    assert!(
        e.contains("accepted the test message (HTTP 201)")
            && e.contains("did not reach the monitor inbox"),
        "{e}"
    );

    // Refused, with the handler's reason.
    let refused = check_submit(
        &f,
        &format!("http://{HOST}:{site}/api/refuse"),
        &config(&page),
        Some(&inbox(imap, "secret")),
        "SM-00000002",
        POLL,
    )
    .await;
    assert_eq!(refused.outcome, "down");
    assert_eq!(refused.status_code, Some(422));
    assert!(refused
        .error
        .unwrap_or_default()
        .contains("HTTP 422: Email is invalid"));

    // Our inbox refuses the sign-in: degraded, and nothing is sent.
    let before = posts.lock().expect("lock").len();
    let locked = check_submit(
        &f,
        &format!("http://{HOST}:{site}/api/contact"),
        &config(&page),
        Some(&inbox(imap, "wrong")),
        "SM-00000003",
        POLL,
    )
    .await;
    assert_eq!(locked.outcome, "degraded");
    let e = locked.error.unwrap_or_default();
    assert!(
        e.contains("sign-in refused (Authentication failed.)")
            && e.ends_with("so no test message was sent"),
        "{e}"
    );
    assert_eq!(posts.lock().expect("lock").len(), before);

    // No inbox configured at all.
    let none = check_submit(
        &f,
        &format!("http://{HOST}:{site}/api/contact"),
        &config(&page),
        None,
        "SM-00000004",
        POLL,
    )
    .await;
    assert_eq!(none.outcome, "degraded");
    assert_eq!(posts.lock().expect("lock").len(), before);
}
