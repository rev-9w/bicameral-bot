//! Self-update logic for the Bicameral CLI binary.
//!
//! Checks the latest GitHub release, compares against the running version,
//! downloads the appropriate asset, verifies the SHA256 checksum (per the
//! v0 trust posture: SHA256SUMS + GitHub build-provenance attestations),
//! and replaces the running binary.

use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// GitHub owner/repo for release lookups.
const GITHUB_REPO: &str = "BicameralAI/bicameral-bot";

/// Information about an available release.
#[derive(Debug, Clone)]
pub struct ReleaseInfo {
    /// Semver tag, e.g. "0.2.0" (stripped of leading 'v').
    pub version: String,
    /// URL to the platform-appropriate tarball.
    pub asset_url: String,
    /// URL to the SHA256SUMS file.
    pub checksums_url: String,
    /// Asset filename, e.g. "bicameral-x86_64-unknown-linux-gnu.tar.gz".
    pub asset_name: String,
}

/// Outcome of a version check.
#[derive(Debug)]
pub enum UpdateCheck {
    /// A newer version is available.
    Available(ReleaseInfo),
    /// Already running the latest version.
    UpToDate { current: String },
    /// Could not determine (e.g. dev build without version).
    Skipped { reason: String },
}

/// Return the target triple string used in release asset names.
fn release_target() -> &'static str {
    #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
    {
        "x86_64-unknown-linux-gnu"
    }
    #[cfg(all(target_arch = "aarch64", target_os = "linux"))]
    {
        "aarch64-unknown-linux-gnu"
    }
    #[cfg(all(target_arch = "x86_64", target_os = "macos"))]
    {
        "x86_64-apple-darwin"
    }
    #[cfg(all(target_arch = "aarch64", target_os = "macos"))]
    {
        "aarch64-apple-darwin"
    }
    #[cfg(not(any(
        all(target_arch = "x86_64", target_os = "linux"),
        all(target_arch = "aarch64", target_os = "linux"),
        all(target_arch = "x86_64", target_os = "macos"),
        all(target_arch = "aarch64", target_os = "macos"),
    )))]
    {
        "unknown"
    }
}

/// Check the latest release on GitHub and compare to the running version.
pub async fn check_latest(current_version: &str) -> anyhow::Result<UpdateCheck> {
    let target = release_target();
    if target == "unknown" {
        return Ok(UpdateCheck::Skipped {
            reason: "unsupported platform for release assets".into(),
        });
    }

    let url = format!(
        "https://api.github.com/repos/{}/releases/latest",
        GITHUB_REPO
    );

    let client = reqwest::Client::builder()
        .user_agent("bicameral-update")
        .build()?;

    let resp = client.get(&url).send().await?;

    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(UpdateCheck::Skipped {
            reason: "no releases found".into(),
        });
    }

    let resp = resp.error_for_status()?;
    let release: serde_json::Value = resp.json().await?;

    let tag = release["tag_name"]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("missing tag_name in release response"))?;

    let latest_version = tag.strip_prefix('v').unwrap_or(tag);

    if !is_newer(current_version, latest_version) {
        return Ok(UpdateCheck::UpToDate {
            current: current_version.to_string(),
        });
    }

    let expected_asset = format!("bicameral-{}.tar.gz", target);
    let checksums_name = "SHA256SUMS";

    let assets = release["assets"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("no assets in release"))?;

    let asset_url = assets
        .iter()
        .find(|a| a["name"].as_str() == Some(&expected_asset))
        .and_then(|a| a["browser_download_url"].as_str())
        .ok_or_else(|| {
            anyhow::anyhow!(
                "release {} missing asset {}",
                latest_version,
                expected_asset
            )
        })?
        .to_string();

    let checksums_url = assets
        .iter()
        .find(|a| a["name"].as_str() == Some(checksums_name))
        .and_then(|a| a["browser_download_url"].as_str())
        .ok_or_else(|| {
            anyhow::anyhow!("release {} missing {} file", latest_version, checksums_name)
        })?
        .to_string();

    Ok(UpdateCheck::Available(ReleaseInfo {
        version: latest_version.to_string(),
        asset_url,
        checksums_url,
        asset_name: expected_asset,
    }))
}

/// Download the release asset and SHA256SUMS, verify checksum, extract binary.
/// Returns the path to the verified new binary in a temporary directory.
pub async fn download_and_verify(release: &ReleaseInfo) -> anyhow::Result<PathBuf> {
    let client = reqwest::Client::builder()
        .user_agent("bicameral-update")
        .build()?;

    // Download SHA256SUMS
    let checksums_text = client
        .get(&release.checksums_url)
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;

    let expected_hash = parse_checksum(&checksums_text, &release.asset_name)?;

    // Download asset
    let asset_bytes = client
        .get(&release.asset_url)
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;

    // Verify SHA256
    let actual_hash = hex_sha256(&asset_bytes);
    if actual_hash != expected_hash {
        anyhow::bail!(
            "checksum mismatch for {}:\n  expected: {}\n  actual:   {}",
            release.asset_name,
            expected_hash,
            actual_hash,
        );
    }

    tracing::info!(
        "checksum verified for {} (SHA256: {})",
        release.asset_name,
        &actual_hash[..16]
    );

    // Extract tarball to temp dir
    let tmp_dir = tempfile::tempdir()?;
    let tar_gz = std::io::Cursor::new(asset_bytes.as_ref());
    let tar = flate2::read::GzDecoder::new(tar_gz);
    let mut archive = tar::Archive::new(tar);
    archive.unpack(tmp_dir.path())?;

    // Find the bicameral binary in extracted contents
    let binary_path = find_binary_in_dir(tmp_dir.path())?;

    // Move binary to a stable temp file (so tempdir can be dropped)
    let stable_tmp = tmp_dir.path().join("bicameral-new");
    std::fs::rename(&binary_path, &stable_tmp)?;

    // Persist the tempdir so the file remains
    #[allow(deprecated)]
    let tmp_path = tmp_dir.into_path();
    Ok(tmp_path.join("bicameral-new"))
}

/// Replace the running binary with the new one at `new_binary`.
/// The old binary is kept as `<path>.old` for rollback.
pub fn replace_binary(current: &Path, new_binary: &Path) -> anyhow::Result<PathBuf> {
    let backup = current.with_extension("old");

    // On Unix, the running process keeps its file descriptor open even after
    // the inode is unlinked, so this rename-and-move pattern is safe.
    if current.exists() {
        // Remove previous backup if exists
        if backup.exists() {
            std::fs::remove_file(&backup).ok();
        }
        std::fs::rename(current, &backup)?;
    }

    std::fs::copy(new_binary, current)?;

    // Ensure the new binary is executable
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(current)?.permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(current, perms)?;
    }

    // Clean up the temp file
    std::fs::remove_file(new_binary).ok();
    // Try to clean up parent temp dir
    if let Some(parent) = new_binary.parent() {
        std::fs::remove_dir(parent).ok();
    }

    Ok(backup)
}

/// Parse a SHA256SUMS file and return the hex digest for the given filename.
fn parse_checksum(checksums: &str, filename: &str) -> anyhow::Result<String> {
    for line in checksums.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        // Format: "<hash>  <filename>" or "<hash> <filename>"
        if let Some((hash, name)) = line.split_once(char::is_whitespace) {
            let name = name.trim().trim_start_matches('*');
            if name == filename {
                return Ok(hash.to_lowercase());
            }
        }
    }
    anyhow::bail!("no checksum entry found for {} in SHA256SUMS", filename)
}

fn hex_sha256(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    format!("{:x}", hasher.finalize())
}

/// Simple version comparison: returns true if `latest` is strictly newer than `current`.
/// Handles semver-style "X.Y.Z" strings.
fn is_newer(current: &str, latest: &str) -> bool {
    let parse = |s: &str| -> Vec<u64> {
        s.split('.')
            .map(|p| p.parse::<u64>().unwrap_or(0))
            .collect()
    };
    let c = parse(current);
    let l = parse(latest);
    l > c
}

/// Find the `bicameral` binary inside an extracted directory.
fn find_binary_in_dir(dir: &Path) -> anyhow::Result<PathBuf> {
    // Could be at top level or one directory deep
    let direct = dir.join("bicameral");
    if direct.is_file() {
        return Ok(direct);
    }
    // Search one level deep
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                let candidate = path.join("bicameral");
                if candidate.is_file() {
                    return Ok(candidate);
                }
            }
        }
    }
    anyhow::bail!("bicameral binary not found in extracted archive")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_comparison() {
        assert!(is_newer("0.1.0", "0.2.0"));
        assert!(is_newer("0.1.0", "1.0.0"));
        assert!(is_newer("0.1.0", "0.1.1"));
        assert!(!is_newer("0.2.0", "0.1.0"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("1.0.0", "0.9.0"));
    }

    #[test]
    fn parse_checksum_file() {
        let sums = "abc123  bicameral-x86_64-unknown-linux-gnu.tar.gz\ndef456  bicameral-aarch64-apple-darwin.tar.gz\n";
        assert_eq!(
            parse_checksum(sums, "bicameral-x86_64-unknown-linux-gnu.tar.gz").unwrap(),
            "abc123"
        );
        assert_eq!(
            parse_checksum(sums, "bicameral-aarch64-apple-darwin.tar.gz").unwrap(),
            "def456"
        );
        assert!(parse_checksum(sums, "nonexistent.tar.gz").is_err());
    }

    #[test]
    fn hex_sha256_known() {
        let hash = hex_sha256(b"hello");
        assert_eq!(
            hash,
            "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
        );
    }

    #[test]
    fn release_target_is_known() {
        let target = release_target();
        // In CI (linux x86_64), this should be known
        assert_ne!(target, "unknown", "release target should be resolved");
    }

    #[test]
    fn replace_binary_roundtrip() {
        let tmp = tempfile::tempdir().unwrap();
        let fake_current = tmp.path().join("bicameral");
        let fake_new = tmp.path().join("bicameral-new");

        std::fs::write(&fake_current, b"old-binary").unwrap();
        std::fs::write(&fake_new, b"new-binary").unwrap();

        let backup = replace_binary(&fake_current, &fake_new).unwrap();
        assert_eq!(
            std::fs::read_to_string(&fake_current).unwrap(),
            "new-binary"
        );
        assert_eq!(std::fs::read_to_string(&backup).unwrap(), "old-binary");
    }
}
