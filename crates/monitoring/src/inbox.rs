//! The monitor inbox: a small, read-only IMAP reader that confirms a site's
//! form sent its confirmation e-mail.
//!
//! It signs in, opens INBOX with EXAMINE (read-only: nothing is marked read,
//! moved or deleted) and looks for a test message's reference. The server's
//! own search runs first. Some servers do not decode encoded bodies
//! (quoted-printable, base64) when searching, so when that finds nothing the
//! reader decodes, at most, the ten newest messages that arrived after the
//! test was sent, and never reads older mail.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use base64::Engine as _;
use chrono::{DateTime, Utc};
use rustls::pki_types::ServerName;
use rustls::RootCertStore;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};

/// How long one answer from the server may take.
const READ_TIMEOUT: Duration = Duration::from_secs(30);
/// Messages decoded by the fallback search, newest first.
const FALLBACK_MESSAGES: usize = 10;
/// Bytes of each message read by the fallback search.
const FALLBACK_BYTES: usize = 256 * 1024;

/// A mailbox the monitor can read.
#[async_trait]
pub trait Inbox: Send + Sync {
    /// The address test messages give as the sender's e-mail, so the site's
    /// confirmation e-mail comes here.
    fn address(&self) -> &str;
    /// Signs in and opens the inbox read-only.
    async fn open(&self) -> Result<Box<dyn InboxSession>, String>;
}

/// An open, read-only inbox.
#[async_trait]
pub trait InboxSession: Send {
    /// The UID the next message to arrive will get, when the server says.
    fn next_uid(&self) -> Option<u32>;
    /// When a message containing `reference` arrived, if one has. Searches
    /// mail from yesterday on; with `new_from_uid`, also decodes the newest
    /// messages with that UID or higher.
    async fn find(
        &mut self,
        reference: &str,
        new_from_uid: Option<u32>,
    ) -> Result<Option<DateTime<Utc>>, String>;
    /// Signs out (best effort).
    async fn close(self: Box<Self>);
}

/// Where the monitor inbox is and how to sign in.
#[derive(Clone)]
pub struct ImapSettings {
    pub host: String,
    pub port: u16,
    /// TLS from the first byte (port 993). Off only for local tests.
    pub tls: bool,
    pub user: String,
    pub password: String,
    /// The inbox's e-mail address (usually the same as `user`).
    pub address: String,
}

impl std::fmt::Debug for ImapSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImapSettings")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("tls", &self.tls)
            .field("user", &self.user)
            .field("password", &"***")
            .field("address", &self.address)
            .finish()
    }
}

/// The monitor inbox over IMAP.
pub struct ImapInbox {
    settings: ImapSettings,
    roots: Arc<RootCertStore>,
}

impl ImapInbox {
    pub fn new(settings: ImapSettings, roots: Arc<RootCertStore>) -> Self {
        Self { settings, roots }
    }
}

#[async_trait]
impl Inbox for ImapInbox {
    fn address(&self) -> &str {
        &self.settings.address
    }

    async fn open(&self) -> Result<Box<dyn InboxSession>, String> {
        let s = &self.settings;
        let tcp = tokio::time::timeout(
            Duration::from_secs(20),
            tokio::net::TcpStream::connect((s.host.as_str(), s.port)),
        )
        .await
        .map_err(|_| format!("{} did not answer", s.host))?
        .map_err(|e| format!("cannot connect to {}: {e}", s.host))?;
        if !s.tls {
            return Session::start(tcp, s).await;
        }
        #[allow(deprecated)] // ring, as across the workspace
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let config = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|e| format!("tls config: {e}"))?
            .with_root_certificates(self.roots.clone())
            .with_no_client_auth();
        let name =
            ServerName::try_from(s.host.clone()).map_err(|_| "invalid inbox host".to_string())?;
        let tls = tokio::time::timeout(
            Duration::from_secs(20),
            tokio_rustls::TlsConnector::from(Arc::new(config)).connect(name, tcp),
        )
        .await
        .map_err(|_| format!("{} did not complete the secure connection", s.host))?
        .map_err(|e| format!("secure connection to {} failed: {e}", s.host))?;
        Session::start(tls, s).await
    }
}

struct Session<S> {
    io: BufReader<S>,
    tag: u32,
    next_uid: Option<u32>,
}

/// One part of a command: plain text, or a string sent as an IMAP string.
enum Part<'a> {
    Raw(&'a str),
    Str(&'a str),
}

impl<S: AsyncRead + AsyncWrite + Unpin + Send + 'static> Session<S> {
    async fn start(stream: S, s: &ImapSettings) -> Result<Box<dyn InboxSession>, String> {
        let mut session = Session {
            io: BufReader::new(stream),
            tag: 0,
            next_uid: None,
        };
        let greeting = session.read_line().await?;
        if !(greeting.starts_with("* OK") || greeting.starts_with("* PREAUTH")) {
            return Err("the inbox server refused the connection".into());
        }
        session
            .command(&[
                Part::Raw("LOGIN "),
                Part::Str(&s.user),
                Part::Raw(" "),
                Part::Str(&s.password),
            ])
            .await
            .map_err(|e| format!("sign-in refused ({e})"))?;
        let lines = session.command(&[Part::Raw("EXAMINE INBOX")]).await?;
        session.next_uid = lines.iter().find_map(|l| {
            let i = l.find("[UIDNEXT ")? + "[UIDNEXT ".len();
            l[i..].split(']').next()?.trim().parse().ok()
        });
        Ok(Box::new(session))
    }

    async fn read_line(&mut self) -> Result<String, String> {
        let mut buf = Vec::new();
        let n = tokio::time::timeout(READ_TIMEOUT, self.io.read_until(b'\n', &mut buf))
            .await
            .map_err(|_| "the inbox server stopped answering".to_string())?
            .map_err(|e| format!("reading from the inbox server: {e}"))?;
        if n == 0 {
            return Err("the inbox server closed the connection".into());
        }
        while matches!(buf.last(), Some(b'\n' | b'\r')) {
            buf.pop();
        }
        Ok(String::from_utf8_lossy(&buf).into_owned())
    }

    /// Reads one response line, with any `{n}` literals it carries inlined
    /// (each literal is kept as its own entry in `literals`).
    async fn read_response_line(&mut self, literals: &mut Vec<Vec<u8>>) -> Result<String, String> {
        let mut line = self.read_line().await?;
        while let Some(n) = literal_len(&line) {
            let mut data = vec![0u8; n];
            tokio::time::timeout(READ_TIMEOUT, self.io.read_exact(&mut data))
                .await
                .map_err(|_| "the inbox server stopped answering".to_string())?
                .map_err(|e| format!("reading from the inbox server: {e}"))?;
            literals.push(data);
            let rest = self.read_line().await?;
            line.push_str(&rest);
        }
        Ok(line)
    }

    async fn write(&mut self, bytes: &[u8]) -> Result<(), String> {
        let io = self.io.get_mut();
        io.write_all(bytes)
            .await
            .map_err(|e| format!("writing to the inbox server: {e}"))?;
        io.flush()
            .await
            .map_err(|e| format!("writing to the inbox server: {e}"))
    }

    /// Sends a tagged command; answers its untagged lines when it ends OK.
    async fn command(&mut self, parts: &[Part<'_>]) -> Result<Vec<String>, String> {
        self.command_with_literals(parts, &mut Vec::new()).await
    }

    async fn command_with_literals(
        &mut self,
        parts: &[Part<'_>],
        literals: &mut Vec<Vec<u8>>,
    ) -> Result<Vec<String>, String> {
        self.tag += 1;
        let tag = format!("m{}", self.tag);
        let mut pending = format!("{tag} ");
        for part in parts {
            match part {
                Part::Raw(s) => pending.push_str(s),
                Part::Str(s) if is_quotable(s) => {
                    pending.push('"');
                    pending.push_str(&s.replace('\\', "\\\\").replace('"', "\\\""));
                    pending.push('"');
                }
                Part::Str(s) => {
                    // Not plain ASCII: send it as a literal once the server is ready.
                    pending.push_str(&format!("{{{}}}\r\n", s.len()));
                    self.write(pending.as_bytes()).await?;
                    pending.clear();
                    let ready = self.read_line().await?;
                    if !ready.starts_with('+') {
                        return Err("the inbox server refused the command".into());
                    }
                    self.write(s.as_bytes()).await?;
                }
            }
        }
        pending.push_str("\r\n");
        self.write(pending.as_bytes()).await?;
        let mut untagged = Vec::new();
        loop {
            let line = self.read_response_line(literals).await?;
            if let Some(rest) = line.strip_prefix(&format!("{tag} ")) {
                return if rest.starts_with("OK") {
                    Ok(untagged)
                } else {
                    Err(clean_status(rest))
                };
            }
            untagged.push(line);
        }
    }

    async fn search(&mut self, criteria: &str) -> Result<Vec<u32>, String> {
        let lines = self
            .command(&[Part::Raw("UID SEARCH "), Part::Raw(criteria)])
            .await?;
        Ok(lines
            .iter()
            .filter_map(|l| l.strip_prefix("* SEARCH"))
            .flat_map(|rest| rest.split_whitespace().filter_map(|n| n.parse().ok()))
            .collect())
    }

    async fn arrived(&mut self, uid: u32) -> Option<DateTime<Utc>> {
        let lines = self
            .command(&[Part::Raw(&format!("UID FETCH {uid} (INTERNALDATE)"))])
            .await
            .ok()?;
        lines.iter().find_map(|l| internal_date(l))
    }
}

#[async_trait]
impl<S: AsyncRead + AsyncWrite + Unpin + Send + 'static> InboxSession for Session<S> {
    fn next_uid(&self) -> Option<u32> {
        self.next_uid
    }

    async fn find(
        &mut self,
        reference: &str,
        new_from_uid: Option<u32>,
    ) -> Result<Option<DateTime<Utc>>, String> {
        if !is_quotable(reference) || reference.is_empty() {
            return Err("the reference must be plain ASCII".into());
        }
        // Lets the server show mail that arrived since the inbox was opened.
        self.command(&[Part::Raw("NOOP")]).await?;
        let since = (Utc::now() - chrono::Duration::days(1)).format("%d-%b-%Y");
        let found = self
            .search(&format!("SINCE {since} TEXT \"{reference}\""))
            .await?;
        if let Some(uid) = found.iter().max() {
            return Ok(Some(self.arrived(*uid).await.unwrap_or_else(Utc::now)));
        }
        let Some(from) = new_from_uid else {
            return Ok(None);
        };
        // `n:*` always answers the newest message, even below n: filter.
        let mut fresh: Vec<u32> = self
            .search(&format!("UID {from}:*"))
            .await?
            .into_iter()
            .filter(|u| *u >= from)
            .collect();
        fresh.sort_unstable_by(|a, b| b.cmp(a));
        fresh.truncate(FALLBACK_MESSAGES);
        let needle = reference.to_ascii_lowercase();
        for uid in fresh {
            let mut literals = Vec::new();
            let fetch = format!("UID FETCH {uid} (BODY.PEEK[]<0.{FALLBACK_BYTES}>)");
            if self
                .command_with_literals(&[Part::Raw(&fetch)], &mut literals)
                .await
                .is_err()
            {
                continue;
            }
            if literals
                .iter()
                .any(|raw| decoded_text(raw).to_ascii_lowercase().contains(&needle))
            {
                return Ok(Some(self.arrived(uid).await.unwrap_or_else(Utc::now)));
            }
        }
        Ok(None)
    }

    async fn close(mut self: Box<Self>) {
        let _ = tokio::time::timeout(Duration::from_secs(5), self.command(&[Part::Raw("LOGOUT")]))
            .await;
    }
}

/// Printable ASCII without line breaks: can go in a quoted string.
fn is_quotable(s: &str) -> bool {
    s.bytes().all(|b| (0x20..0x7f).contains(&b))
}

/// `{123}` at the end of a line announces a literal of 123 bytes.
fn literal_len(line: &str) -> Option<usize> {
    let body = line.strip_suffix('}')?;
    let open = body.rfind('{')?;
    body[open + 1..].trim_end_matches('+').parse().ok()
}

/// The server's reason, without the status word and response codes.
fn clean_status(rest: &str) -> String {
    let text = rest
        .trim_start_matches("NO")
        .trim_start_matches("BAD")
        .trim();
    let text = match text.strip_prefix('[') {
        Some(t) => t.split_once(']').map_or(t, |(_, r)| r).trim(),
        None => text,
    };
    let text: String = text.chars().take(160).collect();
    if text.is_empty() {
        "the inbox server said no".into()
    } else {
        text
    }
}

/// `INTERNALDATE "15-Dec-2026 10:00:03 +0000"` from a FETCH line.
fn internal_date(line: &str) -> Option<DateTime<Utc>> {
    let i = line.find("INTERNALDATE \"")? + "INTERNALDATE \"".len();
    let raw = line[i..].split('"').next()?.trim();
    DateTime::parse_from_str(raw, "%d-%b-%Y %H:%M:%S %z")
        .ok()
        .map(|d| d.with_timezone(&Utc))
}

/// A message's text with quoted-printable and base64 parts decoded, so a
/// reference can be found whatever encoding the sender used.
pub(crate) fn decoded_text(raw: &[u8]) -> String {
    let text = String::from_utf8_lossy(raw);
    let mut out = String::with_capacity(text.len());
    // Split into header/body blocks at blank lines; decode a block when the
    // headers just before it name its encoding.
    let mut encoding: Option<&str> = None;
    for block in text.split("\r\n\r\n").flat_map(|b| b.split("\n\n")) {
        let lower = block.to_ascii_lowercase();
        let decoded = match encoding.take() {
            Some("base64") => {
                let compact: String = block
                    .lines()
                    .take_while(|l| !l.starts_with("--"))
                    .flat_map(|l| l.trim().chars())
                    .collect();
                base64::engine::general_purpose::STANDARD
                    .decode(compact.as_bytes())
                    .ok()
                    .map(|b| String::from_utf8_lossy(&b).into_owned())
            }
            Some("quoted-printable") => Some(quoted_printable(block)),
            _ => None,
        };
        out.push_str(decoded.as_deref().unwrap_or(block));
        out.push('\n');
        if lower.contains("content-transfer-encoding: base64") {
            encoding = Some("base64");
        } else if lower.contains("content-transfer-encoding: quoted-printable") {
            encoding = Some("quoted-printable");
        }
    }
    out
}

fn quoted_printable(s: &str) -> String {
    let joined = s.replace("=\r\n", "").replace("=\n", "");
    let bytes = joined.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'=' {
            if let (Some(h), Some(l)) = (hex_val(bytes.get(i + 1)), hex_val(bytes.get(i + 2))) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: Option<&u8>) -> Option<u8> {
    match b? {
        c @ b'0'..=b'9' => Some(c - b'0'),
        c @ b'A'..=b'F' => Some(c - b'A' + 10),
        c @ b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_quoted_printable_and_base64_parts() {
        let qp = "Subject: Thanks\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\nSubject: SITE MONITOR TEST =E2=80=93 please ignore (SM-1A2B=\r\n3C4D)\r\n";
        assert!(decoded_text(qp.as_bytes()).contains("SM-1A2B3C4D"));
        let b64 = base64::engine::general_purpose::STANDARD.encode("Reference SM-9F9F9F9F inside");
        let mail = format!(
            "Content-Type: multipart/alternative; boundary=x\r\n\r\n--x\r\nContent-Transfer-Encoding: base64\r\n\r\n{b64}\r\n--x--\r\n"
        );
        assert!(decoded_text(mail.as_bytes()).contains("SM-9F9F9F9F"));
        assert!(!decoded_text(b"plain text only").contains("SM-"));
    }

    #[test]
    fn reads_literals_dates_and_reasons() {
        assert_eq!(literal_len("* 1 FETCH (UID 4 BODY[]<0> {120}"), Some(120));
        assert_eq!(literal_len("* OK done"), None);
        let at = internal_date("* 3 FETCH (UID 9 INTERNALDATE \"15-Dec-2026 10:00:03 +0300\")")
            .expect("date");
        assert_eq!(at.to_rfc3339(), "2026-12-15T07:00:03+00:00");
        assert_eq!(
            clean_status("NO [AUTHENTICATIONFAILED] Authentication failed."),
            "Authentication failed."
        );
        assert!(is_quotable("info@example.com"));
        assert!(!is_quotable("pässword"));
    }
}
