//! Sentinel's research agent in the browser (Milestone 1).
//!
//! The chrome asks for a summary of the tab in front; the agent runs behind
//! the Sentinel permission broker, reads the tab only through the broker,
//! calls the model only through the gateway (Local Only), and every decision
//! lands in the Sentinel audit log under the app's data folder.
//!
//! Interim limits, recorded in every task's audit record and in
//! `docs/sentinel/milestone-1.md`: the agent runs on a thread inside the app
//! (`in-process-not-isolated`) until the per-agent VM helper lands, and the
//! page text comes from Sentinel's existing page reader on the user's tab
//! rather than from a separate agent profile.
use super::*;
use sentinel_agent_protocol::{AgentKind, DataClass};
use sentinel_audit_log::{Actor, AuditLog, SandboxInfo};
use sentinel_core::ports::store::Store as _;
use sentinel_model_gateway::{GatewaySettings, ModelGateway, ReqwestTransport, SecretStore};
use sentinel_permission_broker::runtime::{run_agent, RunningSandbox, Sandbox, SandboxError};
use sentinel_permission_broker::{
    base_policy, AgentId, Broker, PageError, PageSource, PageText, Policy, TaskSpec, TaskStatus,
};
use std::sync::{Arc, Mutex, OnceLock};

const VERSION: u16 = 1;
const MODEL_SETTING: &str = "sentinel.model";
const DEFAULT_MODEL: &str = "llama3.2";
const AUDIT_KEY_SERVICE: &str = "sentinel-audit-checkpoint";
const MAX_GOAL_CHARS: usize = 1000;

/// What the Sentinel panel shows.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SentinelStatusV1 {
    pub version: u16,
    /// Whether the agent can run at all on this device.
    pub available: bool,
    /// The local Ollama model agents use.
    pub model: String,
    /// Always true in this build: no cloud provider is configured.
    pub local_only: bool,
    pub task: Option<SentinelTaskV1>,
}

#[derive(Clone, Debug, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SentinelTaskV1 {
    pub id: String,
    /// `running`, `completed`, `cancelled` or `failed`.
    pub state: String,
    /// The agent's answer. Untrusted text: render as plain text only.
    pub summary: Option<String>,
    /// Why a task failed, as a short code.
    pub code: Option<String>,
}

type DesktopBroker = Broker<DesktopPages, ModelGateway<ReqwestTransport, NoCloudKeys>>;

struct Sentinel {
    broker: Arc<DesktopBroker>,
    audit: Arc<AuditLog>,
    store: Arc<sentinel_store::SqliteStore>,
    runtime_dir: std::path::PathBuf,
    task: Mutex<Option<(AgentId, SentinelTaskV1)>>,
}

static SENTINEL: OnceLock<Sentinel> = OnceLock::new();

fn allowed(caller: &WebviewWindow, command: &'static str) -> bool {
    authorize(caller, CallerPolicy::Main, command)
}

/// Starts the Sentinel services. Failure leaves the panel unavailable; the
/// browser itself is unaffected.
pub(crate) fn install(
    engine: Arc<sentinel_engine::WebviewEngine>,
    store: Arc<sentinel_store::SqliteStore>,
    data_dir: &std::path::Path,
) {
    let Some(key) = checkpoint_key() else {
        write_diagnostic(format_args!(
            "sentinel: audit key unavailable; research agent disabled"
        ));
        return;
    };
    let audit_dir = data_dir.join("sentinel-audit");
    let audit = match AuditLog::open(&audit_dir, &key) {
        Ok(log) => Arc::new(log),
        Err(_) => {
            write_diagnostic(format_args!(
                "sentinel: audit log unavailable; research agent disabled"
            ));
            return;
        }
    };
    let _ = sentinel_audit_log::prune(&audit_dir, now_ms(), sentinel_audit_log::RETENTION_DAYS);
    let model = store
        .app_setting(MODEL_SETTING)
        .filter(|m| valid_model(m))
        .unwrap_or_else(|| DEFAULT_MODEL.to_owned());
    let Some(gateway) = gateway_for(&model) else {
        write_diagnostic(format_args!(
            "sentinel: model gateway unavailable; research agent disabled"
        ));
        return;
    };
    let runtime_dir = std::env::temp_dir().join(format!("sentinel-{}", std::process::id()));
    let broker = Arc::new(Broker::new(audit.clone(), DesktopPages { engine }, gateway));
    let _ = SENTINEL.set(Sentinel {
        broker,
        audit,
        store,
        runtime_dir,
        task: Mutex::new(None),
    });
}

/// Seals the audit log at shutdown.
pub(crate) fn shutdown() {
    if let Some(s) = SENTINEL.get() {
        if let Some((agent, _)) = s.task.lock().unwrap_or_else(|p| p.into_inner()).as_ref() {
            s.broker.cancel(agent, Actor::Host);
        }
        let _ = s.audit.seal();
    }
}

fn gateway_for(model: &str) -> Option<ModelGateway<ReqwestTransport, NoCloudKeys>> {
    let mut settings = GatewaySettings::default();
    settings.providers[0].models = vec![model.to_owned()];
    settings.agent_model = Some(("ollama".into(), model.to_owned()));
    ModelGateway::new(settings, ReqwestTransport::new().ok()?, NoCloudKeys).ok()
}

/// The audit checkpoint key lives in the OS credential store (ADR-011/012).
fn checkpoint_key() -> Option<Vec<u8>> {
    let _turn = sentinel_credentials::turn().ok()?;
    match sentinel_credentials::read(AUDIT_KEY_SERVICE) {
        Ok(key) if key.len() >= 32 => Some(key.to_vec()),
        Ok(_) => None,
        Err(sentinel_credentials::VaultError::Missing) => {
            use ring::rand::SecureRandom;
            let mut key = vec![0u8; 32];
            ring::rand::SystemRandom::new().fill(&mut key).ok()?;
            sentinel_credentials::write(AUDIT_KEY_SERVICE, &key).ok()?;
            Some(key)
        }
        Err(_) => None,
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn valid_model(model: &str) -> bool {
    (1..=128).contains(&model.len())
        && model
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':' | b'/'))
}

/// No cloud provider keys in this build: Local Only.
struct NoCloudKeys;

impl SecretStore for NoCloudKeys {
    fn provider_key(&self, _provider_id: &str) -> Option<String> {
        None
    }
    fn known_secrets(&self) -> Vec<String> {
        Vec::new()
    }
}

/// Page text from Sentinel's page reader. The broker passes the host's tab
/// id from the task, never anything the agent sent.
struct DesktopPages {
    engine: Arc<sentinel_engine::WebviewEngine>,
}

impl PageSource for DesktopPages {
    async fn snapshot(&self, tab: &str, max_chars: usize) -> Result<PageText, PageError> {
        let item = sentinel_core::ids::ItemId::parse(tab).ok_or(PageError)?;
        let epoch = sentinel_engine::page_reader::committed_epoch(item).ok_or(PageError)?;
        let (sender, receiver) = tokio::sync::oneshot::channel();
        self.engine.page_read(item, epoch, move |result| {
            let _ = sender.send(result);
        });
        let read = tokio::time::timeout(std::time::Duration::from_secs(20), receiver)
            .await
            .map_err(|_| PageError)?
            .map_err(|_| PageError)?
            .map_err(|_| PageError)?;
        let mut text = String::new();
        // Main content first, then what sits beside it; the page's own
        // chrome (menus, footers) is left out.
        for region in [0u8, 1] {
            for passage in read.passages.iter().filter(|p| p.region == region) {
                if text.chars().count() >= max_chars {
                    break;
                }
                text.push_str(passage.text.trim());
                text.push('\n');
            }
        }
        Ok(PageText {
            title: read.title.unwrap_or_default(),
            text,
        })
    }
}

/// Interim runtime: the agent runs on a thread in this process, connected to
/// the broker only through its socket. Not isolation; recorded as such.
struct InProcessSandbox;

impl Sandbox for InProcessSandbox {
    fn describe(&self, policy: &Policy) -> SandboxInfo {
        SandboxInfo {
            runtime: "in-process-not-isolated".into(),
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
        socket: &std::path::Path,
        _policy: &Policy,
    ) -> Result<Box<dyn RunningSandbox>, SandboxError> {
        let stream =
            std::os::unix::net::UnixStream::connect(socket).map_err(SandboxError::Launch)?;
        let closer = stream.try_clone().map_err(SandboxError::Launch)?;
        let thread = std::thread::Builder::new()
            .name("sentinel-research-agent".into())
            .spawn(move || {
                let _ = sentinel_research_agent::run(stream);
            })
            .map_err(SandboxError::Launch)?;
        Ok(Box::new(AgentThread {
            closer,
            thread: Some(thread),
        }))
    }
}

struct AgentThread {
    closer: std::os::unix::net::UnixStream,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl RunningSandbox for AgentThread {
    fn stop(&mut self) {
        // Closing the socket ends every blocking read the agent has.
        let _ = self.closer.shutdown(std::net::Shutdown::Both);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }

    fn is_running(&mut self) -> bool {
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }
}

fn status() -> SentinelStatusV1 {
    match SENTINEL.get() {
        None => SentinelStatusV1 {
            version: VERSION,
            available: false,
            model: String::new(),
            local_only: true,
            task: None,
        },
        Some(s) => SentinelStatusV1 {
            version: VERSION,
            available: true,
            model: s
                .store
                .app_setting(MODEL_SETTING)
                .filter(|m| valid_model(m))
                .unwrap_or_else(|| DEFAULT_MODEL.to_owned()),
            local_only: true,
            task: s
                .task
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .as_ref()
                .map(|(_, task)| task.clone()),
        },
    }
}

fn finished(status: TaskStatus) -> (String, Option<String>, Option<String>) {
    match status {
        TaskStatus::Running => ("running".into(), None, None),
        TaskStatus::Completed { summary } => ("completed".into(), Some(summary), None),
        TaskStatus::Cancelled { .. } => ("cancelled".into(), None, None),
        TaskStatus::Failed { code } => ("failed".into(), None, Some(code.to_owned())),
    }
}

/// The Sentinel panel's state.
#[tauri::command]
#[specta::specta]
pub(crate) async fn sentinel_status(caller: WebviewWindow) -> SentinelStatusV1 {
    if !allowed(&caller, "sentinel_status") {
        return SentinelStatusV1 {
            version: VERSION,
            available: false,
            model: String::new(),
            local_only: true,
            task: None,
        };
    }
    status()
}

/// Starts the research agent on one tab. One task at a time.
#[tauri::command]
#[specta::specta]
pub(crate) async fn sentinel_research_start(
    caller: WebviewWindow,
    tab: String,
    goal: String,
) -> bool {
    if !allowed(&caller, "sentinel_research_start")
        || sentinel_core::ids::ItemId::parse(&tab).is_none()
    {
        return false;
    }
    let Some(s) = SENTINEL.get() else {
        return false;
    };
    let goal = goal.trim();
    let goal = if goal.is_empty() {
        "Summarise this page.".to_owned()
    } else {
        goal.chars().take(MAX_GOAL_CHARS).collect()
    };
    start(s, tab, goal)
}

fn start(s: &'static Sentinel, tab: String, goal: String) -> bool {
    let mut current = s.task.lock().unwrap_or_else(|p| p.into_inner());
    if current.as_ref().is_some_and(|(_, t)| t.state == "running") {
        return false;
    }
    let sandbox = InProcessSandbox;
    let spec = TaskSpec {
        goal,
        tab,
        // Pages the user browses may be personal.
        data_class_floor: DataClass::Personal,
    };
    let Ok(agent) = s.broker.create_agent(
        AgentKind::Research,
        spec,
        sandbox.describe(&base_policy(AgentKind::Research)),
    ) else {
        return false;
    };
    let id = agent.as_str().to_owned();
    *current = Some((
        agent.clone(),
        SentinelTaskV1 {
            id: id.clone(),
            state: "running".into(),
            summary: None,
            code: None,
        },
    ));
    drop(current);
    let broker = s.broker.clone();
    let runtime_dir = s.runtime_dir.clone();
    tauri::async_runtime::spawn(async move {
        let end = run_agent(broker, &agent, &InProcessSandbox, &runtime_dir).await;
        let (state, summary, code) = finished(end);
        if let Some(s) = SENTINEL.get() {
            let mut current = s.task.lock().unwrap_or_else(|p| p.into_inner());
            if let Some((_, task)) = current.as_mut().filter(|(a, _)| a.as_str() == id) {
                task.state = state;
                task.summary = summary;
                task.code = code;
            }
        }
    });
    true
}

/// Stops the running task at once: its passes are revoked and the agent ends.
#[tauri::command]
#[specta::specta]
pub(crate) async fn sentinel_research_cancel(caller: WebviewWindow) -> bool {
    if !allowed(&caller, "sentinel_research_cancel") {
        return false;
    }
    let Some(s) = SENTINEL.get() else {
        return false;
    };
    let agent = s
        .task
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .as_ref()
        .map(|(a, _)| a.clone());
    agent.is_some_and(|a| s.broker.cancel(&a, Actor::User))
}

/// Chooses the local Ollama model for the next task.
#[tauri::command]
#[specta::specta]
pub(crate) async fn sentinel_set_model(caller: WebviewWindow, model: String) -> bool {
    if !allowed(&caller, "sentinel_set_model") {
        return false;
    }
    let model = model.trim().to_owned();
    if !valid_model(&model) {
        return false;
    }
    let Some(s) = SENTINEL.get() else {
        return false;
    };
    if !s.store.set_app_setting(MODEL_SETTING.into(), model.clone()) {
        return false;
    }
    let gateway = s.broker.models();
    let mut settings = gateway.settings();
    settings.providers[0].models = vec![model.clone()];
    settings.agent_model = Some(("ollama".into(), model));
    gateway.update_settings(settings).is_ok()
}
