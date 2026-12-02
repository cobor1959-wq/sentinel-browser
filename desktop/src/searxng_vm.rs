//! The local SearXNG search engine, run in its own lightweight VM.
//!
//! SearXNG is a Python web service, so it never runs inside Sentinel. While
//! SearXNG is the search engine (the default), this module asks Apple's
//! `container` tool to keep one container running from the image that
//! `scripts/searxng/setup-vm.sh` builds from the user's SearXNG fork. On
//! macOS every such container is its own VM, with:
//!
//! - no host folders mounted and no host credentials;
//! - its port published on 127.0.0.1 only, so nothing off this Mac reaches it;
//! - capped memory and CPUs.
//!
//! The VM itself does need the internet: querying other engines is what a
//! metasearch server is for. The browser reaches it only at
//! [`sentinel_core::search::SEARXNG_BASE`].
//!
//! Sentinel never builds or pulls the image itself: building runs third-party
//! code, so it happens once, in Terminal, where the person sees it.
use sentinel_core::ports::store::Store as _;
use sentinel_core::search::SearchEngine;
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The container's name. The setup script uses the same one.
pub(crate) const CONTAINER: &str = "sentinel-searxng";
/// The image the setup script builds. Never pulled from a registry.
pub(crate) const IMAGE: &str = "sentinel-searxng:local";
/// Loopback only: matches `SEARXNG_BASE`.
const PUBLISH: &str = "127.0.0.1:8888:8080";
const MEMORY: &str = "1G";
const CPUS: &str = "2";

/// Where Apple's installer puts the CLI. `PATH` is not searched: an app
/// launched from Finder has a minimal one, and a writable directory earlier
/// in it could stand in for the tool.
const CLI_CANDIDATES: &[&str] = &["/usr/local/bin/container", "/opt/homebrew/bin/container"];

const FIRST_CHECK: Duration = Duration::from_secs(2);
const CHECK_EVERY: Duration = Duration::from_secs(10);
/// After this many failed starts in a row, wait `BACKOFF` between tries.
const MAX_QUICK_FAILURES: u32 = 3;
const BACKOFF: Duration = Duration::from_secs(300);
const START_TIMEOUT: Duration = Duration::from_secs(120);
const QUICK_TIMEOUT: Duration = Duration::from_secs(20);
const STOP_TIMEOUT: Duration = Duration::from_secs(5);

/// Whether this app started the container, so quitting stops only what it
/// started.
static STARTED: AtomicBool = AtomicBool::new(false);

/// Starts the supervisor on its own thread. Nothing here blocks startup.
pub(crate) fn install(store: std::sync::Arc<crate::SqliteStore>) {
    let _ = std::thread::Builder::new()
        .name("searxng-vm".into())
        .spawn(move || supervise(&store));
}

/// Stops the container if this app started it.
pub(crate) fn shutdown() {
    if !STARTED.swap(false, Ordering::AcqRel) {
        return;
    }
    if let Some(cli) = cli() {
        let _ = run(&cli, &["stop", CONTAINER], STOP_TIMEOUT);
    }
}

fn wanted(store: &crate::SqliteStore) -> bool {
    store
        .app_setting("search.engine")
        .as_deref()
        .map_or(Some(SearchEngine::default()), SearchEngine::from_id)
        == Some(SearchEngine::Searxng)
}

fn listening() -> bool {
    let address = SocketAddr::from(([127, 0, 0, 1], 8888));
    TcpStream::connect_timeout(&address, Duration::from_millis(300)).is_ok()
}

fn supervise(store: &crate::SqliteStore) {
    std::thread::sleep(FIRST_CHECK);
    let mut failures = 0u32;
    let mut reported_missing = false;
    loop {
        if wanted(store) {
            if !listening() {
                match start() {
                    Ok(()) => {
                        failures = 0;
                        reported_missing = false;
                    }
                    Err(Failure::Unavailable(why)) => {
                        if !reported_missing {
                            crate::write_diagnostic(format_args!("searxng-vm: {why}"));
                            reported_missing = true;
                        }
                        failures = MAX_QUICK_FAILURES;
                    }
                    Err(Failure::Failed(why)) => {
                        crate::write_diagnostic(format_args!("searxng-vm: start failed: {why}"));
                        failures = failures.saturating_add(1);
                    }
                }
            }
        } else if STARTED.load(Ordering::Acquire) {
            shutdown();
        }
        std::thread::sleep(if failures >= MAX_QUICK_FAILURES {
            BACKOFF
        } else {
            CHECK_EVERY
        });
    }
}

enum Failure {
    /// Setup has not been done yet; retried slowly and reported once.
    Unavailable(&'static str),
    Failed(String),
}

fn start() -> Result<(), Failure> {
    let cli = cli().ok_or(Failure::Unavailable(
        "Apple's container tool is not installed; see docs/sentinel/searxng.md",
    ))?;
    // Starts the container service if it is not already running. It may ask
    // to install a kernel the first time; the setup script does that step.
    run(&cli, &["system", "start"], START_TIMEOUT).map_err(Failure::Failed)?;
    if run(&cli, &["image", "inspect", IMAGE], QUICK_TIMEOUT).is_err() {
        return Err(Failure::Unavailable(
            "the SearXNG image is not built yet; run scripts/searxng/setup-vm.sh",
        ));
    }
    // A container left over from a crash holds the name.
    let _ = run(&cli, &["delete", "--force", CONTAINER], QUICK_TIMEOUT);
    run(&cli, &run_arguments(), START_TIMEOUT).map_err(Failure::Failed)?;
    STARTED.store(true, Ordering::Release);
    crate::write_diagnostic(format_args!("searxng-vm: started {CONTAINER}"));
    Ok(())
}

/// The exact `container run` line. Kept in one place so the test can pin
/// every isolation flag.
fn run_arguments() -> Vec<&'static str> {
    vec![
        "run",
        "--detach",
        "--rm",
        "--name",
        CONTAINER,
        "--publish",
        PUBLISH,
        "--memory",
        MEMORY,
        "--cpus",
        CPUS,
        IMAGE,
    ]
}

fn cli() -> Option<PathBuf> {
    CLI_CANDIDATES
        .iter()
        .map(Path::new)
        .find(|path| path.is_file())
        .map(Path::to_path_buf)
}

/// Runs the CLI with no stdin and a deadline, so a prompt or a hang cannot
/// hold the supervisor forever.
fn run(cli: &Path, arguments: &[&str], timeout: Duration) -> Result<(), String> {
    let mut child = Command::new(cli)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| error.to_string())?;
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => return Err(format!("`container {}` {status}", arguments[0])),
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("`container {}` timed out", arguments[0]));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(error) => return Err(error.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_vm_is_published_on_loopback_only_and_capped() {
        let arguments = run_arguments();
        let value = |flag: &str| {
            arguments
                .iter()
                .position(|argument| *argument == flag)
                .map(|index| arguments[index + 1])
        };
        assert_eq!(value("--publish"), Some("127.0.0.1:8888:8080"));
        assert_eq!(value("--memory"), Some("1G"));
        assert_eq!(value("--cpus"), Some("2"));
        assert_eq!(arguments.last(), Some(&IMAGE));
        // No host folder or socket ever reaches the VM.
        for flag in [
            "--volume",
            "-v",
            "--mount",
            "--publish-socket",
            "--env-file",
        ] {
            assert!(!arguments.contains(&flag), "{flag}");
        }
        let base = reqwest::Url::parse(sentinel_core::search::SEARXNG_BASE).unwrap();
        assert!(PUBLISH.starts_with(&format!(
            "{}:{}:",
            base.host_str().unwrap(),
            base.port().unwrap()
        )));
    }
}
