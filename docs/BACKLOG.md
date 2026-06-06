# Project Backlog

## Blockers (Must Fix Before Progress)

### Security Blockers

- [ ] [S1] Enable branch protection for `main` and `dev`: disallow force pushes and require Rust CI, factory attestation, and secret scan status checks.
- [ ] [S2] Run `/qor-audit` before implementation because genesis is L3 and touches governance/security controls.

### Development Blockers

- [ ] [D1] Confirm whether `.bicameral/decisions/N.yaml` remains the canonical git-backed materialization path or whether JSONL adapter storage is the current implementation bridge.

## Backlog (Planned Work)

- [ ] [B1] Expand feature index rows during the first `/qor-implement` cycle.
- [ ] [B2] Add repository-level security policy documentation if this public repo will accept vulnerability reports.
- [ ] [B3] Keep protocol docs and Rust API types synchronized as implementation grows.

## Wishlist (Nice to Have)

- [ ] [W1] Add higher-fidelity secret scanning through an external scanner if the team accepts that dependency.
- [ ] [W2] Add generated schema artifacts from Rust protocol types when the protocol stabilizes.

---
_Updated by /qor-* commands automatically_
