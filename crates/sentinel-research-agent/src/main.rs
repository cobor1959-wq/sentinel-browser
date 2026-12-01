//! Entry point inside the agent VM. The only argument is the broker socket,
//! which the host created for this agent alone. The VM has no other network
//! interface, so this connection is the agent's whole world.

#[cfg(unix)]
fn main() -> std::process::ExitCode {
    let Some(path) = std::env::args_os().nth(1) else {
        eprintln!("usage: sentinel-research-agent <broker-socket>");
        return std::process::ExitCode::from(2);
    };
    let stream = match std::os::unix::net::UnixStream::connect(&path) {
        Ok(s) => s,
        Err(_) => {
            eprintln!("could not reach the broker");
            return std::process::ExitCode::from(3);
        }
    };
    match sentinel_research_agent::run(stream) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("research agent stopped: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(not(unix))]
fn main() {
    eprintln!("the research agent runs only inside its Linux VM");
}
