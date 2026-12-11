# Risk register

| ID | Risk | Likelihood | Impact | Mitigation | Owner/Status |
|---|---|---|---|---|---|
| R1 | Pilot agent's code and business rules are unavailable, which blocks Phase 4 | High (currently true) | High | Protocol designed from the brief; SDK tested against a fixture agent; owner to provide repository access | Open |
| R2 | Google API quotas and data delays make opportunity signals noisy | Medium | Medium | Incremental sync; respect the GSC 2–3 day lag; minimum-impression thresholds; "insufficient data" outcome | Phase 3 |
| R3 | Before/after comparisons are presented as causal | Medium | High | Outcome classes include inconclusive and insufficient data; matched control pages; reports label estimates | Phase 5/6 |
| R4 | An automated change breaks a live site | Low | Very high | Monitor-only default; approvals; validation; rollback; emergency stop | Phase 5 |
| R5 | PostgreSQL becomes the bottleneck (snapshots, metrics) | Medium (at thousands of sites) | Medium | Partition `page_snapshots` and metric tables by month; retention; measure before adding ClickHouse | Phase 2/3, revisit at Phase 7 |
| R6 | Crawler is abused for SSRF | Medium | High | Threat model T9/T10 | Phase 2 |
| R7 | AI costs exceed budget | Medium | Medium | Deterministic-first; hard budgets enforced before each call | Phase 6 |
| R8 | Master encryption key is lost, so encrypted secrets are unrecoverable | Low | High | Key-id versioning; documented backup of the key, kept separately from DB backups | Phase 7 runbook |
| R9 | Cross-project learning leaks client data | Low | High | Aggregate-only features; per-organization opt-out; no raw content crosses tenants | Phase 6 |
| R10 | Scope (36 sections) exceeds what one iteration can verify | High | Medium | Phased delivery; progress doc never claims unimplemented work | Ongoing |
