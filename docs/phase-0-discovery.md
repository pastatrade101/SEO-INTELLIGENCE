# Phase 0: Discovery

Date: 2026-12-11

## What was inspected

| Item | Finding |
|---|---|
| Working directory | Empty. No existing repository, source code, migrations or configuration. |
| Existing SEO agents | None present in this environment. The websites that already run backend SEO agents (Fastify / SvelteKit, per the brief) are not attached to this session, so their code, business rules and data models could not be inspected. |
| Existing databases | None. A local PostgreSQL 16.15 cluster is installed and was started for development and tests. |
| PostgreSQL extensions available locally | `pgcrypto`, `citext`. **`pgvector` is not installed**, so semantic retrieval must stay optional and no Phase 1 migration may depend on it. |
| Toolchains | Rust 1.97.0 stable (cargo, clippy, rustfmt), Node 22, Docker 29 client, `psql`. |
| Hardware (dev container) | 4 vCPU, 15 GiB RAM. Benchmarks taken here are development numbers only and are not production capacity figures. |

## What exists, what can be reused, what must not be modified

- **Exists / reusable:** nothing in this environment.
- **Must not be modified:** the existing websites and their SEO agents. The platform integrates with them through the Operations Agent Protocol (`docs/agent-protocol.md`). It never replaces them, and nothing in this repository touches them.
- **Missing (to be supplied by the owner before Phase 4):** read access to at least one existing agent's repository for the pilot adapter; a staging environment for that website; Google Search Console / GA4 OAuth client credentials (Phase 3).

## Consequences for the plan

1. The platform is a greenfield Rust workspace (`seo-intelligence/`).
2. The agent protocol is specified from the brief and designed so existing agents connect outbound. The TypeScript SDK and pilot adapter (Phase 4) need the pilot agent's code, which is a stated blocker.
3. Every external integration (Google, GitHub, Claude, notification providers) is built behind an interface and tested with clearly labelled fixtures until credentials are provided. Live verification is marked **pending** in `docs/progress.md`.
