//! Size limits shared by both ends. The broker enforces them; the agent uses
//! them to stay inside.

/// Largest page snapshot an agent can ask for (ADR-005: 64k characters).
pub const MAX_SNAPSHOT_CHARS: usize = 64_000;
/// Largest opaque handle.
pub const MAX_HANDLE_BYTES: usize = 128;
pub const MAX_SYSTEM_BYTES: usize = 8 * 1024;
pub const MAX_MESSAGES: usize = 32;
/// Total bytes across all messages of one model request.
pub const MAX_PROMPT_BYTES: usize = 160 * 1024;
pub const MAX_OUTPUT_TOKENS: u32 = 8_192;
pub const MAX_SUMMARY_BYTES: usize = 32 * 1024;
pub const MAX_GOAL_BYTES: usize = 4 * 1024;
