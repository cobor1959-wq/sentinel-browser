//! Immutable base policies (handoff appendix, ADR-003). The host owns these;
//! no protocol operation can read or change them (SEC-013).

use sentinel_agent_protocol::{AgentKind, OpKind};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Policy {
    pub version: &'static str,
    pub kind: AgentKind,
    /// Operations this agent may ask for. Anything else is refused.
    pub allowed: &'static [OpKind],
    pub max_runtime: Duration,
    pub max_requests: u32,
    pub max_page_reads: u32,
    pub max_model_calls: u32,
    pub max_snapshot_chars: usize,
    /// Malformed frames tolerated before the connection is dropped.
    pub max_malformed: u32,
    /// How long the agent may stay silent before the broker hangs up.
    pub idle_timeout: Duration,
    pub max_memory_mb: u64,
    pub max_processes: u32,
    /// Whether the sandbox gets any network interface. Research: never; it
    /// reads the web only through the browser (handoff 9.2, ADR-008).
    pub network: bool,
}

const RESEARCH_OPS: &[OpKind] = &[
    OpKind::Hello,
    OpKind::BrowserReadPageText,
    OpKind::ModelGenerate,
    OpKind::TaskComplete,
];

pub fn base_policy(kind: AgentKind) -> Policy {
    match kind {
        AgentKind::Research => Policy {
            version: "research-1",
            kind,
            allowed: RESEARCH_OPS,
            max_runtime: Duration::from_secs(30 * 60),
            max_requests: 64,
            max_page_reads: 8,
            max_model_calls: 8,
            max_snapshot_chars: sentinel_agent_protocol::MAX_SNAPSHOT_CHARS,
            max_malformed: 3,
            idle_timeout: Duration::from_secs(5 * 60),
            max_memory_mb: 2048,
            max_processes: 64,
            network: false,
        },
    }
}
