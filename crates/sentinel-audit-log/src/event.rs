//! Audit event types. Every field is an identifier, a code, a count or a host
//! name. None can carry page text, prompts, model output, file contents,
//! tokens or keys, which is how redaction is guaranteed rather than hoped for.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Allow,
    Deny,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Actor {
    User,
    Host,
    Policy,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SandboxInfo {
    /// e.g. "apple-containerization" or "test-in-process".
    pub runtime: String,
    /// Image digest, e.g. "sha256:…".
    pub image: String,
    pub max_runtime_secs: u64,
    pub max_memory_mb: u64,
    pub max_processes: u32,
    pub network: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum AuditEvent {
    AgentCreated {
        agent: String,
        kind: String,
        policy_version: String,
        sandbox: SandboxInfo,
    },
    AgentConnected {
        agent: String,
    },
    AgentCompleted {
        agent: String,
        summary_bytes: u64,
    },
    AgentCancelled {
        agent: String,
        by: Actor,
    },
    AgentFailed {
        agent: String,
        code: String,
    },
    AgentDestroyed {
        agent: String,
    },
    TokensIssued {
        agent: String,
        ops: Vec<String>,
        expires_in_secs: u64,
    },
    TokensRevoked {
        agent: String,
        count: u64,
    },
    /// One permission decision on one agent request.
    BrokerDecision {
        agent: String,
        seq: u64,
        op: String,
        decision: Decision,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<String>,
        bytes_in: u64,
        bytes_out: u64,
    },
    /// One model call routed (or refused) by the gateway.
    ModelCall {
        agent: String,
        provider: String,
        host: String,
        model: String,
        data_class: String,
        route: String,
        decision: Decision,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<String>,
        redactions: u32,
    },
    /// A security-relevant setting changed, e.g. Local Only switched.
    SettingChanged {
        setting: String,
        value: String,
        by: Actor,
    },
}
