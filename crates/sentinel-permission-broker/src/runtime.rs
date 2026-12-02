//! Agent lifecycle: give each agent its own broker socket, start its
//! sandbox, serve it, and tear everything down however the task ends.
//!
//! The isolation itself comes from the [`Sandbox`] implementation. On macOS
//! that is one lightweight VM per agent through a small signed Swift helper
//! around Apple's Containerization framework, with VM networking off and the
//! broker socket as its only channel (ADR-002). [`DevProcessSandbox`] exists
//! only so the whole flow can be exercised on a developer machine; it is not
//! isolation and says so in every audit record it produces.

use crate::{AgentId, Broker, BrokerError, ModelPort, PageSource, Policy, TaskStatus};
use sentinel_audit_log::{Actor, SandboxInfo};
use std::{
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::net::UnixListener;

/// How long a freshly started sandbox has to connect to its socket.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, thiserror::Error)]
pub enum SandboxError {
    #[error("sandbox failed to start")]
    Launch(#[source] std::io::Error),
}

/// Starts isolated runtimes for agents.
pub trait Sandbox: Send + Sync {
    /// What this runtime provides, for the audit log.
    fn describe(&self, policy: &Policy) -> SandboxInfo;
    /// Starts the agent with `socket` as its only way out.
    fn launch(
        &self,
        agent: &AgentId,
        socket: &Path,
        policy: &Policy,
    ) -> Result<Box<dyn RunningSandbox>, SandboxError>;
}

pub trait RunningSandbox: Send {
    /// Stops the runtime and everything in it. Must be idempotent.
    fn stop(&mut self);
    fn is_running(&mut self) -> bool;
}

/// Runs a created agent from launch to teardown and returns how it ended.
/// The caller may call [`Broker::cancel`] at any time from elsewhere.
pub async fn run_agent<P: PageSource, M: ModelPort>(
    broker: Arc<Broker<P, M>>,
    agent: &AgentId,
    sandbox: &dyn Sandbox,
    runtime_dir: &Path,
) -> TaskStatus {
    let Some(policy) = broker.policy(agent) else {
        return TaskStatus::Failed {
            code: "unknown_agent",
        };
    };
    let started = Instant::now();
    let dir = runtime_dir.join(agent.as_str());
    let outcome = async {
        make_private_dir(&dir).map_err(|_| "runtime_dir")?;
        let socket = dir.join("broker.sock");
        let listener = UnixListener::bind(&socket).map_err(|_| "socket")?;
        let mut running = sandbox
            .launch(agent, &socket, &policy)
            .map_err(|_| "sandbox_launch")?;

        let served = async {
            let (stream, _) = tokio::time::timeout(CONNECT_TIMEOUT, listener.accept())
                .await
                .map_err(|_| "connect_timeout")?
                .map_err(|_| "socket")?;
            // One connection per agent: stop listening and remove the path.
            drop(listener);
            let _ = std::fs::remove_file(&socket);
            let remaining = policy.max_runtime.saturating_sub(started.elapsed());
            match tokio::time::timeout(remaining, broker.serve(agent, stream)).await {
                Err(_) => {
                    broker.cancel(agent, Actor::Policy);
                    Ok(())
                }
                Ok(Err(BrokerError::AuditUnavailable)) => Err("audit_unavailable"),
                Ok(Err(_)) => Err("serve"),
                Ok(Ok(())) => Ok(()),
            }
        };
        let mut cancelled = broker.cancel_signal(agent);
        let result = tokio::select! {
            r = served => r,
            _ = async {
                match cancelled.as_mut() {
                    Some(rx) => { let _ = rx.wait_for(|c| *c).await; }
                    None => std::future::pending::<()>().await,
                }
            } => Ok(()),
        };
        // However the task ended, the sandbox goes away.
        running.stop();
        result
    }
    .await;

    let _ = std::fs::remove_dir_all(&dir);
    if let Err(code) = outcome {
        broker.fail_external(agent, code);
    }
    broker.retire(agent).unwrap_or(TaskStatus::Failed {
        code: "unknown_agent",
    })
}

fn make_private_dir(dir: &PathBuf) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
}

/// Development stand-in: runs the agent binary as a plain child process with
/// an empty environment. **Not a sandbox**: it shares the host's files and
/// network. Use only to exercise the broker flow on a developer machine.
pub struct DevProcessSandbox {
    pub agent_binary: PathBuf,
}

impl Sandbox for DevProcessSandbox {
    fn describe(&self, policy: &Policy) -> SandboxInfo {
        SandboxInfo {
            runtime: "dev-process-not-isolated".into(),
            image: "none".into(),
            max_runtime_secs: policy.max_runtime.as_secs(),
            max_memory_mb: policy.max_memory_mb,
            max_processes: policy.max_processes,
            network: policy.network,
        }
    }

    fn launch(
        &self,
        _agent: &AgentId,
        socket: &Path,
        _policy: &Policy,
    ) -> Result<Box<dyn RunningSandbox>, SandboxError> {
        let child = Command::new(&self.agent_binary)
            .arg(socket)
            .env_clear()
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(SandboxError::Launch)?;
        Ok(Box::new(DevProcess { child }))
    }
}

struct DevProcess {
    child: Child,
}

impl RunningSandbox for DevProcess {
    fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    fn is_running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}

impl Drop for DevProcess {
    fn drop(&mut self) {
        self.stop();
    }
}
