# Operations Agent Protocol (OAP) v1

Status: v1 draft. Enrollment, heartbeat and capabilities are implemented in Phase 1. Job endpoints are specified here and implemented in Phase 4.

## Goals
- Existing website agents stay in charge of their own site's business rules, CMS and data model. The central platform coordinates them.
- **Outbound only.** The agent calls the platform. A website never has to expose an administrative endpoint.
- Every agent request is authenticated, scoped to one organization and one website, signed, and protected against replay.

## Enrollment
1. An organization admin creates an **enrollment token**:
   `POST /api/v1/orgs/{org}/agents/enrollment-tokens` with `{ website_id, name, expires_in_seconds (max 86400) }`.
   The response contains the token once. Only its SHA-256 hash is stored. The token is single-use.
2. The agent enrolls:
   `POST /api/v1/agents/enroll` with `{ enrollment_token, agent_name, agent_version, protocol_version: "1", runtime }`.
3. The response contains `{ agent_id, key_id, secret, protocol_version }`. The secret is shown once. The platform stores it encrypted (XChaCha20-Poly1305), because it needs the secret to verify HMAC signatures.

## Authenticating requests
Every request after enrollment carries these headers:

```
Authorization: OAP-HMAC-SHA256 KeyId=<key_id>
X-OAP-Timestamp: <unix seconds>
X-OAP-Nonce: <16–64 chars, [A-Za-z0-9_-]>
X-OAP-Signature: <lowercase hex HMAC-SHA256(secret, canonical)>
Idempotency-Key: <optional, for POSTs that create things>
```

The canonical string is:
```
OAP1\n<HTTP METHOD>\n<path including query>\n<timestamp>\n<nonce>\n<lowercase hex SHA-256 of body>
```

The server rejects a request when any of these hold:
- the timestamp is more than 300 seconds from server time;
- the `(key_id, nonce)` pair has already been seen (nonces are stored for 10 minutes);
- the credential is revoked or expired, or the agent is disabled;
- the signature does not match (compared in constant time).

All rejections return `401` with the same generic body, so a caller cannot tell which check failed.

## Credential rotation
- `POST /api/v1/agents/credentials/rotate` (signed with the current credential) issues a new key and secret. The old credential stays valid for a 24-hour overlap so a deployed agent can switch without downtime.
- An admin can revoke any credential immediately: `POST /api/v1/orgs/{org}/agents/{id}/revoke`.

## Heartbeat and capabilities
- `POST /api/v1/agents/heartbeat` `{ agent_version, status: "ok"|"degraded", details? }` updates `last_seen_at`. An agent is shown as `disconnected` when `now - last_seen_at > 3 × heartbeat_interval` (default interval 60 s).
- `POST /api/v1/agents/capabilities` `{ capabilities: [{ name, version, risk: "read"|"low"|"high" }] }` replaces the agent's declared capability set. Capability names are namespaced, for example `seo.meta.read` or `seo.meta.write`. A declared capability is not an authorization: the project's optimization policy decides which declared capabilities may be used, and every website starts in monitor-only mode.
- **Protocol compatibility:** the server rejects an unsupported `protocol_version` with `426` and lists the supported versions.

## Jobs (Phase 4)
```
GET  /api/v1/agents/jobs?limit=n                 long-poll, up to 25 s
POST /api/v1/agents/jobs/{id}/acknowledge        takes a lease (default 5 min)
POST /api/v1/agents/jobs/{id}/progress           { percent, message } extends the lease
POST /api/v1/agents/jobs/{id}/complete           { result, before_state?, after_state? }
POST /api/v1/agents/jobs/{id}/fail               { error_code, message, retryable }
POST /api/v1/agents/findings                     batched findings
POST /api/v1/agents/metrics                      batched metrics
```
- A job is only offered to an agent whose website and declared capability match it, and only if the project policy allows that capability.
- Jobs carry an `expires_at`. Expired jobs are never offered.
- Results are validated against the job kind's JSON schema before they are accepted. Agent payloads are treated as untrusted input.
- Agents never receive arbitrary shell, SQL or source-code instructions. Each job kind is a typed, enumerated operation.
