use bicameral_api::event_store::SubstrateKind;
use bicameral_config::WorkspaceDiscovery;
use bicameral_runtime::service;
use std::path::Path;

pub async fn run(workspace: Option<&Path>) -> anyhow::Result<()> {
    println!("Bicameral Doctor");
    println!("================");
    println!();

    // Check installed binary
    check_binary();

    // Check workspace/config paths
    let start = workspace
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| std::env::current_dir().unwrap());

    match WorkspaceDiscovery::discover(&start) {
        Ok((paths, config)) => {
            println!("[ok] Workspace found: {}", paths.workspace_root.display());
            println!("     Config: {}", paths.config_file.display());
            println!();

            // Substrate kind and capability summary
            let substrate = config.event_store.substrate;
            println!("Event Store Substrate:");
            println!("  Kind: {}", substrate_display_name(substrate));
            println!("  Purpose: {}", substrate_purpose(substrate));
            println!();

            println!("  Baseline contract (all substrates):");
            println!("    - Durable append of accepted governance events");
            println!("    - Deterministic replay into materialized state");
            println!("    - Health/freshness reporting");
            println!();

            match substrate {
                SubstrateKind::Git => {
                    println!("  Capabilities (Git substrate):");
                    println!("    [ok] Branch-local proposals");
                    println!("    [ok] PR-native review");
                    println!("    [ok] Native merge conflict resolution");
                    if config.event_store.ci_merge_gate {
                        println!("    [ok] CI/merge-gate enforcement (configured)");
                    } else {
                        println!("    [--] CI/merge-gate enforcement (not configured)");
                        println!("         Set event_store.ci_merge_gate: true when branch");
                        println!("         protection with required checks is enabled.");
                    }
                }
                SubstrateKind::DriveFolder => {
                    println!("  Capabilities (Drive/basic-store substrate):");
                    println!("    [ok] Durable replay");
                    println!("    [--] Branch-local proposals: not available");
                    println!("    [--] PR-native review: not available");
                    println!("    [--] Native merge conflict resolution: not available");
                    println!("    [--] CI/merge-gate enforcement: not available");
                    println!();
                    println!("  Note: Drive substrates satisfy the baseline Decision Ledger");
                    println!("  contract. Governance enforcement surfaces as dashboard warnings");
                    println!("  or paused review states, not CI blocking.");
                }
                SubstrateKind::Memory => {
                    println!("  Capabilities (in-memory, testing only):");
                    println!("    [--] No durable capabilities (ephemeral)");
                }
            }
        }
        Err(_) => {
            println!("[!!] No workspace found. Run `bicameral init` to create one.");
        }
    }

    println!();

    // Check service status
    let status = service::status();
    match status {
        service::ServiceStatus::Running => println!("[ok] Daemon service: running"),
        service::ServiceStatus::Stopped => println!("[--] Daemon service: not running"),
        service::ServiceStatus::Unknown => println!("[??] Daemon service: unknown"),
    }

    // Check gateway reachability
    check_gateway().await;

    // Service config
    match service::service_config_path() {
        Some(path) => println!("[ok] Service config: {}", path.display()),
        None => println!("[--] Service config: not installed"),
    }

    // Environment
    println!();
    println!("Environment:");
    println!("  bicameral version: {}", env!("CARGO_PKG_VERSION"));

    Ok(())
}

fn substrate_display_name(kind: SubstrateKind) -> &'static str {
    match kind {
        SubstrateKind::Git => "Git (repository-backed event store)",
        SubstrateKind::DriveFolder => "Drive/basic-store (synced folder)",
        SubstrateKind::Memory => "Memory (ephemeral, testing only)",
    }
}

fn substrate_purpose(kind: SubstrateKind) -> &'static str {
    match kind {
        SubstrateKind::Git => "Extends baseline Decision Ledger with PR-resolution capabilities",
        SubstrateKind::DriveFolder => {
            "Satisfies baseline Decision Ledger contract via shared file store"
        }
        SubstrateKind::Memory => "Ephemeral store for testing; no durable guarantees",
    }
}

fn check_binary() {
    match std::env::current_exe() {
        Ok(path) => {
            if path.exists() {
                println!("[ok] Binary: {}", path.display());
            } else {
                println!(
                    "[!!] Binary path resolved but file missing: {}",
                    path.display()
                );
            }
        }
        Err(e) => {
            println!("[!!] Cannot resolve binary path: {}", e);
        }
    }

    // Check if bicameral is on PATH
    match which_bicameral() {
        Some(p) => println!("[ok] On PATH: {}", p.display()),
        None => println!("[--] bicameral not found on PATH"),
    }
}

fn which_bicameral() -> Option<std::path::PathBuf> {
    let path_var = std::env::var("PATH").ok()?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join("bicameral");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

async fn check_gateway() {
    let gateway_url = "http://127.0.0.1:3100/health";
    println!();
    print!("Gateway reachability ({})... ", gateway_url);

    match std::net::TcpStream::connect_timeout(
        &std::net::SocketAddr::from(([127, 0, 0, 1], 3100)),
        std::time::Duration::from_secs(2),
    ) {
        Ok(_) => println!("[ok] reachable"),
        Err(_) => println!("[--] not reachable (daemon may not be running)"),
    }
}
