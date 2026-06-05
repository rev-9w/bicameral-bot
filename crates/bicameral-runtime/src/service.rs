//! Service installation and status checking.
//!
//! Supports systemd user units on Linux and launchd on macOS.
//! Adapted from ZeroClaw's service module.

use std::path::Path;

#[cfg(target_os = "macos")]
const SERVICE_LABEL: &str = "com.bicameral.daemon";

/// Check if the Bicameral daemon is currently running.
pub fn is_running() -> bool {
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("systemctl")
            .args(["--user", "is-active", "--quiet", "bicameral"])
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("launchctl")
            .args(["print", &format!("gui/{}/{}", get_uid(), SERVICE_LABEL)])
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        false
    }
}

/// Get the status of the Bicameral daemon service.
pub fn status() -> ServiceStatus {
    if is_running() {
        ServiceStatus::Running
    } else {
        ServiceStatus::Stopped
    }
}

/// Start the Bicameral daemon service.
pub fn start() -> anyhow::Result<()> {
    #[cfg(target_os = "linux")]
    {
        let output = std::process::Command::new("systemctl")
            .args(["--user", "start", "bicameral"])
            .output()?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            anyhow::bail!("Failed to start service: {}", stderr.trim());
        }
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        let label = SERVICE_LABEL;
        let plist_path = std::env::var("HOME")
            .map(|h| {
                std::path::PathBuf::from(h)
                    .join("Library/LaunchAgents")
                    .join(format!("{}.plist", label))
            })
            .map_err(|_| anyhow::anyhow!("HOME not set"))?;
        let output = std::process::Command::new("launchctl")
            .args(["load", "-w"])
            .arg(&plist_path)
            .output()?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            anyhow::bail!("Failed to start service: {}", stderr.trim());
        }
        Ok(())
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        anyhow::bail!("Service start not supported on this platform");
    }
}

/// Stop the Bicameral daemon service.
pub fn stop() -> anyhow::Result<()> {
    #[cfg(target_os = "linux")]
    {
        let output = std::process::Command::new("systemctl")
            .args(["--user", "stop", "bicameral"])
            .output()?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            anyhow::bail!("Failed to stop service: {}", stderr.trim());
        }
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        let label = SERVICE_LABEL;
        let plist_path = std::env::var("HOME")
            .map(|h| {
                std::path::PathBuf::from(h)
                    .join("Library/LaunchAgents")
                    .join(format!("{}.plist", label))
            })
            .map_err(|_| anyhow::anyhow!("HOME not set"))?;
        let output = std::process::Command::new("launchctl")
            .args(["unload"])
            .arg(&plist_path)
            .output()?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            anyhow::bail!("Failed to stop service: {}", stderr.trim());
        }
        Ok(())
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        anyhow::bail!("Service stop not supported on this platform");
    }
}

/// Uninstall the Bicameral daemon service configuration.
///
/// Stops the service if running, removes the unit file (systemd) or plist
/// (launchd), and reloads the daemon manager. Idempotent: succeeds even if
/// the service is not installed.
pub fn uninstall() -> anyhow::Result<UninstallResult> {
    #[cfg(target_os = "linux")]
    {
        uninstall_systemd()
    }
    #[cfg(target_os = "macos")]
    {
        uninstall_launchd()
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        Ok(UninstallResult {
            service_was_running: false,
            config_removed: false,
            config_path: None,
        })
    }
}

/// Result of a service uninstall operation.
#[derive(Debug)]
pub struct UninstallResult {
    /// Whether the service was running and was stopped.
    pub service_was_running: bool,
    /// Whether a service config file was found and removed.
    pub config_removed: bool,
    /// Path to the config file that was removed (if any).
    pub config_path: Option<std::path::PathBuf>,
}

/// Return the path to the service configuration file, if it exists.
pub fn service_config_path() -> Option<std::path::PathBuf> {
    #[cfg(target_os = "linux")]
    {
        let unit_path = dirs_config()?
            .join("systemd/user/bicameral.service");
        if unit_path.exists() {
            Some(unit_path)
        } else {
            None
        }
    }
    #[cfg(target_os = "macos")]
    {
        let plist_path = std::env::var("HOME")
            .ok()
            .map(|h| {
                std::path::PathBuf::from(h)
                    .join("Library/LaunchAgents")
                    .join(format!("{}.plist", SERVICE_LABEL))
            })?;
        if plist_path.exists() {
            Some(plist_path)
        } else {
            None
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        None
    }
}

/// Install the Bicameral daemon as a user-level service.
pub fn install(binary_path: &Path) -> anyhow::Result<()> {
    #[cfg(target_os = "linux")]
    {
        install_systemd(binary_path)?;
    }
    #[cfg(target_os = "macos")]
    {
        install_launchd(binary_path)?;
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = binary_path;
        anyhow::bail!("Service installation not supported on this platform");
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceStatus {
    Running,
    Stopped,
    Unknown,
}

impl std::fmt::Display for ServiceStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Running => write!(f, "running"),
            Self::Stopped => write!(f, "stopped"),
            Self::Unknown => write!(f, "unknown"),
        }
    }
}

#[cfg(target_os = "linux")]
fn install_systemd(binary_path: &Path) -> anyhow::Result<()> {
    let unit_dir = dirs_config()
        .ok_or_else(|| anyhow::anyhow!("Cannot determine user config directory"))?
        .join("systemd/user");
    std::fs::create_dir_all(&unit_dir)?;

    let unit_content = format!(
        "[Unit]\n\
         Description=Bicameral Daemon\n\
         After=network.target\n\
         \n\
         [Service]\n\
         Type=simple\n\
         ExecStart={} gateway start\n\
         Restart=on-failure\n\
         \n\
         [Install]\n\
         WantedBy=default.target\n",
        binary_path.display()
    );

    std::fs::write(unit_dir.join("bicameral.service"), unit_content)?;

    std::process::Command::new("systemctl")
        .args(["--user", "daemon-reload"])
        .status()?;

    tracing::info!(
        "Systemd user unit installed. Enable with: systemctl --user enable --now bicameral"
    );
    Ok(())
}

#[cfg(target_os = "macos")]
fn install_launchd(binary_path: &Path) -> anyhow::Result<()> {
    let agents_dir = std::env::var("HOME")
        .map(|h| std::path::PathBuf::from(h).join("Library/LaunchAgents"))
        .map_err(|_| anyhow::anyhow!("HOME not set"))?;
    std::fs::create_dir_all(&agents_dir)?;

    let plist_content = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{label}</string>
    <key>ProgramArguments</key>
    <array>
        <string>{binary}</string>
        <string>gateway</string>
        <string>start</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <true/>
</dict>
</plist>"#,
        label = SERVICE_LABEL,
        binary = binary_path.display()
    );

    let plist_path = agents_dir.join(format!("{}.plist", SERVICE_LABEL));
    std::fs::write(&plist_path, plist_content)?;

    tracing::info!("LaunchAgent installed at {:?}", plist_path);
    Ok(())
}

#[cfg(target_os = "macos")]
fn get_uid() -> u32 {
    unsafe { libc::getuid() }
}

#[cfg(target_os = "linux")]
fn uninstall_systemd() -> anyhow::Result<UninstallResult> {
    let was_running = is_running();
    if was_running {
        let _ = stop(); // best-effort stop
    }

    // Disable the unit so it doesn't start on next boot
    let _ = std::process::Command::new("systemctl")
        .args(["--user", "disable", "bicameral"])
        .status();

    let unit_path = dirs_config()
        .map(|d| d.join("systemd/user/bicameral.service"));

    let config_removed = if let Some(ref path) = unit_path {
        if path.exists() {
            std::fs::remove_file(path)?;
            // Reload after removing the unit file
            let _ = std::process::Command::new("systemctl")
                .args(["--user", "daemon-reload"])
                .status();
            true
        } else {
            false
        }
    } else {
        false
    };

    Ok(UninstallResult {
        service_was_running: was_running,
        config_removed,
        config_path: unit_path,
    })
}

#[cfg(target_os = "macos")]
fn uninstall_launchd() -> anyhow::Result<UninstallResult> {
    let was_running = is_running();

    let plist_path = std::env::var("HOME")
        .ok()
        .map(|h| {
            std::path::PathBuf::from(h)
                .join("Library/LaunchAgents")
                .join(format!("{}.plist", SERVICE_LABEL))
        });

    // Unload the agent if running
    if was_running {
        if let Some(ref path) = plist_path {
            let _ = std::process::Command::new("launchctl")
                .args(["unload"])
                .arg(path)
                .status();
        }
    }

    let config_removed = if let Some(ref path) = plist_path {
        if path.exists() {
            std::fs::remove_file(path)?;
            true
        } else {
            false
        }
    } else {
        false
    };

    Ok(UninstallResult {
        service_was_running: was_running,
        config_removed,
        config_path: plist_path,
    })
}

#[cfg(target_os = "linux")]
fn dirs_config() -> Option<std::path::PathBuf> {
    std::env::var("XDG_CONFIG_HOME")
        .ok()
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var("HOME")
                .ok()
                .map(|h| std::path::PathBuf::from(h).join(".config"))
        })
}
