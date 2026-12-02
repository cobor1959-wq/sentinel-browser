//! Sentinel is macOS-first: the broker's per-agent socket is a Unix socket.
//! On other targets the panel reports itself unavailable.
use super::*;

const VERSION: u16 = 1;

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

fn unavailable() -> SentinelStatusV1 {
    SentinelStatusV1 {
        version: VERSION,
        available: false,
        model: String::new(),
        local_only: true,
        task: None,
    }
}

pub(crate) fn install(
    _engine: std::sync::Arc<sentinel_engine::WebviewEngine>,
    _store: std::sync::Arc<sentinel_store::SqliteStore>,
    _data_dir: &std::path::Path,
) {
}

pub(crate) fn shutdown() {}

#[tauri::command]
#[specta::specta]
pub(crate) async fn sentinel_status(_caller: WebviewWindow) -> SentinelStatusV1 {
    unavailable()
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn sentinel_research_start(
    _caller: WebviewWindow,
    _tab: String,
    _goal: String,
) -> bool {
    false
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn sentinel_research_cancel(_caller: WebviewWindow) -> bool {
    false
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn sentinel_set_model(_caller: WebviewWindow, _model: String) -> bool {
    false
}
