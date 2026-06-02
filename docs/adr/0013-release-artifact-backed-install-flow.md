# Release Artifact Backed Install Flow

Bicameral should support a one-line public install through `install.bicameral-ai.com`, but the install script should only bootstrap a signed release binary and then hand control to `bicameral onboard --install-daemon`. This keeps the network-facing installer small and stable while putting workspace setup, daemon registration, diagnostics, and future migrations behind versioned CLI commands.

## Consequences

- `install.bicameral-ai.com/install.sh` downloads from `BicameralAI/bicameral-bot` GitHub Releases instead of building from source.
- Release assets need stable target names such as `bicameral-aarch64-apple-darwin.tar.gz`, `bicameral-x86_64-apple-darwin.tar.gz`, and `bicameral-x86_64-unknown-linux-gnu.tar.gz`, plus `SHA256SUMS`.
- The CLI needs `onboard --install-daemon` and service lifecycle commands so stateful setup is handled by Bicameral itself, not by shell script side effects.
- `cargo install --git` remains a developer path, not the supported product install path.

