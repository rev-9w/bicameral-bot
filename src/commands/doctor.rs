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
            println!(
                "     Event store substrate: {:?}",
                config.event_store.substrate
            );
        }
        Err(_) => {
            println!("[!!] No workspace found. Run `bicameral init` to create one.");
        }
    }

    // Check service status
    let status = service::status();
    match status {
        service::ServiceStatus::Running => println!("[ok] Daemon service: running"),
        service::ServiceStatus::Stopped => println!("[--] Daemon service: not running"),
        service::ServiceStatus::Unknown => println!("[??] Daemon service: unknown"),
    }

    // Check gateway reachability
    check_gateway().await;

    // Environment
    println!();
    println!("Environment:");
    println!("  bicameral version: {}", env!("CARGO_PKG_VERSION"));

    Ok(())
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
