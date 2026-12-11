//! Operations Agent Protocol (OAP) v1 wire types and signing rules.
//! Specification: `docs/agent-protocol.md`. Shared by the API and by any Rust
//! agent adapter; the TypeScript SDK mirrors these definitions.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use utoipa::ToSchema;
use uuid::Uuid;

pub const PROTOCOL_VERSION: &str = "1";
pub const SUPPORTED_VERSIONS: &[&str] = &["1"];

pub const AUTH_SCHEME: &str = "OAP-HMAC-SHA256";
pub const HEADER_TIMESTAMP: &str = "x-oap-timestamp";
pub const HEADER_NONCE: &str = "x-oap-nonce";
pub const HEADER_SIGNATURE: &str = "x-oap-signature";

/// Allowed clock skew between agent and platform.
pub const MAX_CLOCK_SKEW_SECS: i64 = 300;
/// Nonces are remembered at least this long (must exceed 2 × skew).
pub const NONCE_RETENTION_SECS: i64 = 600;
pub const DEFAULT_HEARTBEAT_INTERVAL_SECS: i64 = 60;

/// Canonical string that is HMAC-signed for every authenticated agent request.
pub fn canonical_request(
    method: &str,
    path_and_query: &str,
    timestamp: i64,
    nonce: &str,
    body: &[u8],
) -> String {
    format!(
        "OAP1\n{}\n{}\n{}\n{}\n{}",
        method.to_ascii_uppercase(),
        path_and_query,
        timestamp,
        nonce,
        hex::encode(Sha256::digest(body))
    )
}

pub fn valid_nonce(nonce: &str) -> bool {
    (16..=64).contains(&nonce.len())
        && nonce
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Parse `OAP-HMAC-SHA256 KeyId=<id>` from an Authorization header value.
pub fn parse_authorization(value: &str) -> Option<&str> {
    let rest = value.strip_prefix(AUTH_SCHEME)?.trim_start();
    let key_id = rest.strip_prefix("KeyId=")?.trim();
    let ok = !key_id.is_empty()
        && key_id.len() <= 64
        && key_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    ok.then_some(key_id)
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct EnrollRequest {
    pub enrollment_token: String,
    pub agent_name: String,
    pub agent_version: String,
    pub protocol_version: String,
    #[serde(default)]
    pub runtime: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct EnrollResponse {
    pub agent_id: Uuid,
    pub organization_id: Uuid,
    pub website_id: Uuid,
    pub key_id: String,
    /// Shown once. Store it in the agent's secret store.
    pub secret: String,
    pub protocol_version: String,
    pub heartbeat_interval_secs: i64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AgentHealth {
    Ok,
    Degraded,
}

impl AgentHealth {
    pub fn as_str(self) -> &'static str {
        match self {
            AgentHealth::Ok => "ok",
            AgentHealth::Degraded => "degraded",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct HeartbeatRequest {
    pub agent_version: String,
    pub status: AgentHealth,
    /// Free-form diagnostic details (max 8 KiB serialized). Treated as untrusted.
    #[serde(default)]
    pub details: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct HeartbeatResponse {
    pub server_time: i64,
    pub heartbeat_interval_secs: i64,
    /// True when the global, organization or project emergency stop is active:
    /// the agent must not execute any change while it is set.
    pub emergency_stop: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityRisk {
    Read,
    Low,
    High,
}

impl CapabilityRisk {
    pub fn as_str(self) -> &'static str {
        match self {
            CapabilityRisk::Read => "read",
            CapabilityRisk::Low => "low",
            CapabilityRisk::High => "high",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct Capability {
    /// Namespaced, e.g. `seo.meta.write`.
    pub name: String,
    pub version: String,
    pub risk: CapabilityRisk,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CapabilitiesRequest {
    pub capabilities: Vec<Capability>,
}

pub const MAX_CAPABILITIES: usize = 200;

pub fn valid_capability_name(name: &str) -> bool {
    let parts: Vec<&str> = name.split('.').collect();
    (2..=6).contains(&parts.len())
        && name.len() <= 128
        && parts.iter().all(|p| {
            p.bytes().next().is_some_and(|b| b.is_ascii_lowercase())
                && p.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        })
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RotateResponse {
    pub key_id: String,
    pub secret: String,
    /// When the credential used to sign the rotation request stops working.
    pub previous_key_expires_at: chrono::DateTime<chrono::Utc>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_string_is_stable() {
        let c = canonical_request(
            "post",
            "/api/v1/agents/heartbeat",
            1700000000,
            "abcdefghijklmnop",
            b"{}",
        );
        assert_eq!(
            c,
            "OAP1\nPOST\n/api/v1/agents/heartbeat\n1700000000\nabcdefghijklmnop\n\
             44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a"
        );
    }

    #[test]
    fn parses_authorization() {
        assert_eq!(
            parse_authorization("OAP-HMAC-SHA256 KeyId=oap_abc123"),
            Some("oap_abc123")
        );
        assert_eq!(parse_authorization("Bearer x"), None);
        assert_eq!(parse_authorization("OAP-HMAC-SHA256 KeyId="), None);
        assert_eq!(parse_authorization("OAP-HMAC-SHA256 KeyId=a b"), None);
    }

    #[test]
    fn nonce_and_capability_rules() {
        assert!(valid_nonce("0123456789abcdef"));
        assert!(!valid_nonce("short"));
        assert!(!valid_nonce("0123456789abcdef!"));
        assert!(valid_capability_name("seo.meta.write"));
        assert!(!valid_capability_name("seo"));
        assert!(!valid_capability_name("SEO.meta"));
        assert!(!valid_capability_name("seo..meta"));
    }
}
