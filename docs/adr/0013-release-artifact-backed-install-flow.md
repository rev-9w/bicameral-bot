# Release Artifact Backed Install Flow

Bicameral should support a one-line public install through `install.bicameral-ai.com`, but the install script should only bootstrap a signed release binary and then hand control to `bicameral onboard --install-daemon`. This keeps the network-facing installer small and stable while putting workspace setup, daemon registration, diagnostics, and future migrations behind versioned CLI commands.

## v0 Release Hardening Posture

Decision recorded by @Knapp-Kevin in [#73](https://github.com/BicameralAI/bicameral-bot/issues/73).

### Chosen posture (v0): SHA256SUMS + GitHub build-provenance attestations

The first installer-compatible release ships `SHA256SUMS` alongside release tarballs and uses [`actions/attest-build-provenance`](https://github.com/actions/attest-build-provenance) to produce SLSA-style build-provenance attestations for each release artifact. Verification at install time consists of:

1. **Checksum verification** — the install script downloads `SHA256SUMS` from the GitHub Release and verifies the tarball digest before extraction.
2. **Attestation verification** — users or CI systems can verify provenance with `gh attestation verify` against the GitHub-hosted Sigstore transparency log.

This posture is consistent with the signing stance `bicameral-mcp`'s `SECURITY.md` already advertises (CycloneDX SBOM + Sigstore Rekor). Checksum-only (Option A) was rejected because it would contradict that published stance.

### Next hardening milestone: cosign/minisign detached signatures

Bicameral integrates with numerous external data sources (Jira, Slack, Drive, GitHub, email, transcripts, and others). Organizational and B2B trust will require detached cryptographic signatures (cosign or minisign) before that surface is broadly adopted. This is a committed next milestone, not an optional nice-to-have. Tracked as a follow-up issue from #73.

### macOS notarization: deferred

macOS notarization is not required for the first installer-compatible release. `curl | sh`-installed binaries typically skip Gatekeeper quarantine. The caveat should be documented and notarization named as a planned future step. Revisit when a browser-download or `.pkg` distribution path is offered.

## Consequences

- `install.bicameral-ai.com/install.sh` downloads from `BicameralAI/bicameral-bot` GitHub Releases instead of building from source.
- Release assets need stable target names such as `bicameral-aarch64-apple-darwin.tar.gz`, `bicameral-x86_64-apple-darwin.tar.gz`, and `bicameral-x86_64-unknown-linux-gnu.tar.gz`, plus `SHA256SUMS`.
- The release workflow must include `actions/attest-build-provenance` over the release tarballs to produce SLSA build-provenance attestations.
- The installer documentation must state exactly what verification is performed (checksum match + attestation verification), label the trust level as alpha-grade, and name cosign/minisign detached signatures as the planned hardening step.
- The CLI needs `onboard --install-daemon` and service lifecycle commands so stateful setup is handled by Bicameral itself, not by shell script side effects.
- `cargo install --git` remains a developer path, not the supported product install path.

