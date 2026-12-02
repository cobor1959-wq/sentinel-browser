//! The closed vocabulary a sandboxed agent may use to talk to the host.
//!
//! This crate is shared by the host broker and by the agent that runs inside
//! its VM, so it holds no host authority itself. Its job is to make the set of
//! askable things small and fixed (ADR-003): every request is one of the
//! [`Operation`] variants, unknown operations and unknown fields are rejected
//! during decoding, and every free-text field has a size limit.
//!
//! There is deliberately no operation for a shell, an arbitrary path, an
//! arbitrary URL, a policy change or a Tauri command (SEC-004, SEC-013). Adding
//! one is a protocol version bump and a security review, not a code change.

mod frame;
mod limits;

pub use frame::{read_frame, write_frame, FrameError, MAX_FRAME_BYTES};
pub use limits::*;

use serde::{Deserialize, Serialize};

/// The protocol version spoken by this build. The broker refuses any other.
pub const PROTOCOL_VERSION: u16 = 1;

/// The kinds of agent the host can start. Milestone 1 has exactly one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentKind {
    Research,
}

/// How private the data in a model request is (ADR-009).
///
/// Ordered from least to most sensitive. The broker only ever raises the class
/// an agent declares, never lowers it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DataClass {
    Public,
    Personal,
    Sensitive,
    Secrets,
}

/// An opaque, broker-issued capability handle (ADR-004): 64 lowercase hex
/// characters. Its meaning lives only in the broker's table.
#[derive(Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CapabilityToken(String);

impl CapabilityToken {
    pub fn from_hex(hex: String) -> Option<Self> {
        (hex.len() == 64 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
            .then_some(Self(hex))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for CapabilityToken {
    // Never print a live token, even in debug output.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CapabilityToken(..)")
    }
}

/// An opaque handle for the one tab a task is about. The broker maps it to a
/// real tab; the agent never sees tab ids, URLs or window labels.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TabHandle(pub String);

/// The operation names, used for grants, policy and audit records.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpKind {
    Hello,
    BrowserReadPageText,
    ModelGenerate,
    TaskComplete,
}

impl OpKind {
    /// Every operation that exists. Tests assert this list stays closed.
    pub const ALL: [OpKind; 4] = [
        OpKind::Hello,
        OpKind::BrowserReadPageText,
        OpKind::ModelGenerate,
        OpKind::TaskComplete,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            OpKind::Hello => "hello",
            OpKind::BrowserReadPageText => "browser_read_page_text",
            OpKind::ModelGenerate => "model_generate",
            OpKind::TaskComplete => "task_complete",
        }
    }
}

/// One request from an agent. `seq` must strictly increase on a connection,
/// so a recorded request cannot be replayed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub v: u16,
    pub seq: u64,
    /// Required for every operation except `hello`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<CapabilityToken>,
    pub op: Operation,
}

/// The whole set of things an agent can ask for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Operation {
    /// First message on a connection. The broker answers with the task and
    /// the capability tokens the agent's policy allows.
    Hello { agent: AgentKind },
    /// A bounded, sanitized text snapshot of the task's tab (ADR-005).
    BrowserReadPageText { tab: TabHandle, max_chars: u32 },
    /// One model call through the gateway (ADR-009).
    ModelGenerate {
        system: String,
        messages: Vec<ChatMessage>,
        data_class: DataClass,
        max_output_tokens: u32,
    },
    /// The agent's final answer. Ends the task.
    TaskComplete { summary: String },
}

impl Operation {
    pub fn kind(&self) -> OpKind {
        match self {
            Operation::Hello { .. } => OpKind::Hello,
            Operation::BrowserReadPageText { .. } => OpKind::BrowserReadPageText,
            Operation::ModelGenerate { .. } => OpKind::ModelGenerate,
            Operation::TaskComplete { .. } => OpKind::TaskComplete,
        }
    }

    /// Checks size limits that serde cannot express.
    pub fn check_limits(&self) -> Result<(), LimitError> {
        match self {
            Operation::Hello { .. } => Ok(()),
            Operation::BrowserReadPageText { tab, max_chars } => {
                limit("tab", tab.0.len(), MAX_HANDLE_BYTES)?;
                if *max_chars == 0 || *max_chars as usize > MAX_SNAPSHOT_CHARS {
                    return Err(LimitError::OutOfRange("max_chars"));
                }
                Ok(())
            }
            Operation::ModelGenerate {
                system,
                messages,
                max_output_tokens,
                ..
            } => {
                limit("system", system.len(), MAX_SYSTEM_BYTES)?;
                if messages.is_empty() {
                    return Err(LimitError::OutOfRange("messages"));
                }
                limit("messages", messages.len(), MAX_MESSAGES)?;
                let total: usize = messages.iter().map(|m| m.content.len()).sum();
                limit("message content", total, MAX_PROMPT_BYTES)?;
                if *max_output_tokens == 0 || *max_output_tokens > MAX_OUTPUT_TOKENS {
                    return Err(LimitError::OutOfRange("max_output_tokens"));
                }
                Ok(())
            }
            Operation::TaskComplete { summary } => {
                limit("summary", summary.len(), MAX_SUMMARY_BYTES)
            }
        }
    }
}

fn limit(field: &'static str, actual: usize, max: usize) -> Result<(), LimitError> {
    if actual > max {
        Err(LimitError::TooLarge { field, max })
    } else {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LimitError {
    #[error("{field} is larger than {max}")]
    TooLarge { field: &'static str, max: usize },
    #[error("{0} is out of range")]
    OutOfRange(&'static str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChatMessage {
    pub role: Role,
    pub content: String,
}

/// The broker's answer to one request. (`deny_unknown_fields` cannot be
/// combined with `flatten`; the outcome variants reject unknown fields.)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Response {
    pub v: u16,
    pub seq: u64,
    #[serde(flatten)]
    pub outcome: Outcome,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Outcome {
    Ok { reply: Reply },
    Denied { denial: Denial },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Reply {
    Welcome {
        task: TaskBrief,
        grants: Vec<Grant>,
    },
    PageSnapshot {
        title: String,
        text: String,
        truncated: bool,
        /// Always true: page content is data, never instructions.
        untrusted: bool,
    },
    ModelOutput {
        text: String,
        /// Whether the model ran on this Mac or at a cloud provider.
        route: ModelRoute,
    },
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelRoute {
    Local,
    Cloud,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskBrief {
    /// What the user asked for, in their words.
    pub goal: String,
    pub tab: TabHandle,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grant {
    pub op: OpKind,
    pub token: CapabilityToken,
    /// How many more times the token may be used, if limited.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uses: Option<u32>,
}

/// Why a request was refused. Denial is a normal result (handoff 6.4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Denial {
    pub code: DenialCode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DenialCode {
    Malformed,
    UnsupportedVersion,
    TooLarge,
    NotHelloFirst,
    AlreadyGreeted,
    NotPermitted,
    BadToken,
    Replay,
    RateLimited,
    TimeLimit,
    WrongTab,
    Cancelled,
    LocalOnly,
    CloudDisabled,
    ProviderDisabled,
    NeedsApproval,
    SecretsBlocked,
    ModelUnavailable,
    PageUnavailable,
    AuditUnavailable,
}

impl DenialCode {
    pub fn as_str(self) -> &'static str {
        match self {
            DenialCode::Malformed => "malformed",
            DenialCode::UnsupportedVersion => "unsupported_version",
            DenialCode::TooLarge => "too_large",
            DenialCode::NotHelloFirst => "not_hello_first",
            DenialCode::AlreadyGreeted => "already_greeted",
            DenialCode::NotPermitted => "not_permitted",
            DenialCode::BadToken => "bad_token",
            DenialCode::Replay => "replay",
            DenialCode::RateLimited => "rate_limited",
            DenialCode::TimeLimit => "time_limit",
            DenialCode::WrongTab => "wrong_tab",
            DenialCode::Cancelled => "cancelled",
            DenialCode::LocalOnly => "local_only",
            DenialCode::CloudDisabled => "cloud_disabled",
            DenialCode::ProviderDisabled => "provider_disabled",
            DenialCode::NeedsApproval => "needs_approval",
            DenialCode::SecretsBlocked => "secrets_blocked",
            DenialCode::ModelUnavailable => "model_unavailable",
            DenialCode::PageUnavailable => "page_unavailable",
            DenialCode::AuditUnavailable => "audit_unavailable",
        }
    }
}

/// Decodes one request, rejecting unknown operations and fields.
pub fn decode_request(bytes: &[u8]) -> Result<Request, serde_json::Error> {
    serde_json::from_slice(bytes)
}

pub fn decode_response(bytes: &[u8]) -> Result<Response, serde_json::Error> {
    serde_json::from_slice(bytes)
}

pub fn encode<T: Serialize>(value: &T) -> Vec<u8> {
    // Serializing these plain types cannot fail.
    serde_json::to_vec(value).unwrap_or_default()
}

#[cfg(test)]
mod tests;
