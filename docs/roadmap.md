# Implementation roadmap

Each phase ends with passing `cargo fmt --check`, `cargo clippy -D warnings` and `cargo test`, plus an update to `docs/progress.md`.

| Phase | Scope | Exit criteria (acceptance criteria #) |
|---|---|---|
| 0 | Discovery, ADRs, threat model, DB design, agent protocol, roadmap, risks, testing strategy | Documents committed |
| 1 | Workspace, config, migrations, auth, RBAC, tenant isolation, organizations/projects/websites, agent enrollment + heartbeat + capabilities, durable job engine, scheduler, observability, Docker, health | #1 (register websites), #19 (isolation), #20 (job recovery) proven by tests |
| 2 | SSRF-safe fetcher, crawler (robots, sitemaps, redirects, conditional GET, budgets), page snapshots, technical SEO rules, link graph, uptime/SSL/DNS checks, findings lifecycle, incident notifications (email + webhook) | #2, #3, #4, #5, #16 |
| 3 | GSC + GA4 integrations (OAuth, incremental sync, quotas), metrics history, opportunity detection, content intelligence (deterministic), competitor monitoring, prioritization engine, JSON/CSV reports | #6, #7 |
| 4 | Agent job dispatch, TypeScript SDK, pilot adapter for one existing website (blocked on access to that agent's code) | #8, #9 |
| 5 | Optimization entities and state machine, approvals, risk policies, GitHub PR adapter, CMS adapter interface, snapshots, validation, rollback, measurement windows | #10–#15 |
| 6 | AI gateway (Claude first, budgets, caching, dedup, structured output validation), cross-project learning (opt-out), experiment statistics, controlled autopilot | #17, #18 |
| 7 | Load, security, restore and failure-recovery testing; runbooks; measured benchmarks | All criteria with evidence |
