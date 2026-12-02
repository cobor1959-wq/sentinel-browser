# Sentinel Milestone 1: research agent core

Milestone 1 (handoff 15.1) is one research agent with no files, shell,
credentials or direct network. It reads a page only through the permission
broker, summarises it only through the model gateway, and every decision is in
the audit log. This change adds the host-side core of that slice as five new
crates. It does not touch the inherited browser code yet.

Design sources: the threat model and ADR-001 to ADR-013 (approved by the owner
on 2026-12-01) and the fork audit. Baseline: upstream `main` at `be3534a4`.

## Crates

| Crate | Role | ADR |
| --- | --- | --- |
| `sentinel-agent-protocol` | The closed set of agent requests: `hello`, `browser_read_page_text`, `model_generate`, `task_complete`. Unknown operations, unknown fields and other versions fail to decode. Size limits on every field. Length-prefixed framing with a 512 KiB cap. | 003 |
| `sentinel-permission-broker` | One socket per agent; the connection identifies the caller. Runs the handoff 6.3 decision sequence, holds the capability-token table, executes in the host, writes an audit record for every decision and withholds results it cannot log. `runtime` starts and tears down sandboxes. | 003, 004 |
| `sentinel-model-gateway` | Ollama (loopback only), Anthropic and any OpenAI-compatible provider. Local Only on by default, no fallback ever, data classes, per-provider enable switch, public-https and DNS vetting for cloud URLs, secret redaction in prompts and replies. | 009, 012 |
| `sentinel-audit-log` | Host-only JSON Lines, one file per UTC day, SHA-256 hash chain, HMAC checkpoint every 100 records and on seal, typed metadata-only events, 90-day pruning, offline verifier. | 011 |
| `sentinel-research-agent` | The agent binary that runs inside its VM. Its whole world is one broker connection. Page text is fenced as untrusted in the prompt; denials are handled as normal results. | 005 |

## What the tests prove (Linux, 44 tests)

| Definition of done (15.2) | Evidence |
| --- | --- |
| Bounded page-text snapshot only through the broker | `research_agent_summarises_a_page_end_to_end`: the browser is asked only for the host's tab id; agent sees an opaque handle |
| No host files, shell, profile, Keychain, Docker socket or network | No such operation exists (`rejects_operations_that_do_not_exist`, `op_list_is_closed`); research policy has `network: false`. The VM boundary itself is Mac work, below. |
| Model calls through the gateway, obeying Local Only | `local_only_failure_never_reaches_the_cloud`, `local_only_never_falls_back_to_cloud`, `cloud_rules`, `agent_cannot_lower_the_data_class` |
| A malicious page cannot grant permissions or bypass the broker | `malicious_page_cannot_grant_permissions_or_bypass_the_broker`: injected page plus an obeying model plus a compromised agent trying raw shell/URL ops, re-hello, another tab, token swap and replay, all refused and logged |
| Broker decisions logged with secrets and page content redacted | `provider_key_canary_never_leaks`, audit assertions in the end-to-end test, `edited_record_is_detected`, `deleted_record_breaks_chain`, `recomputed_chain_fails_checkpoint_without_key` |
| Cancellation stops the agent and revokes its tokens | `cancel_stops_the_agent_and_revokes_tokens`: cancel mid-request, tokens drop from 3 to 0 at once, sandbox stopped, socket directory removed, nothing reaches the model |

Run them with:

```sh
cargo test --locked -p sentinel-agent-protocol -p sentinel-audit-log \
  -p sentinel-model-gateway -p sentinel-permission-broker -p sentinel-research-agent
```

## Try it with a local model

With Ollama running and a model pulled (`ollama pull llama3.2`):

```sh
cargo build -p sentinel-research-agent
cargo run -p sentinel-permission-broker --example research_demo -- \
  --page some-page.txt --model llama3.2 --goal "Summarise this page"
```

The demo reads the page from a file and runs the agent as a plain child
process (`DevProcessSandbox`, recorded as `dev-process-not-isolated` in the
audit log). It shows the broker, gateway and audit log working; it is not
isolation.

## Still to do for the milestone (needs macOS)

1. **VM sandbox.** A small signed Swift helper around Apple's Containerization
   framework (macOS 26, Apple Silicon) that implements `runtime::Sandbox`:
   one VM per agent, networking off at creation, read-only root, CPU, memory,
   process and time limits from the policy, the broker socket exposed over
   vsock as the only channel. Plus a minimal signed Linux image containing
   only `sentinel-research-agent` (built for `aarch64-unknown-linux-musl`).
2. **Page snapshots.** A `PageSource` backed by the browser: a non-persistent
   `WKWebsiteDataStore` per task (ADR-006) and an extraction script run in an
   isolated `WKContentWorld` that returns visible text and the accessibility
   tree, redacting password, card and one-time-code fields (ADR-005, T19).
3. **Keychain.** `SecretStore` for provider keys and the audit checkpoint key.
4. **Desktop wiring.** A chrome-only Tauri command to start a research task on
   the current page, a Cancel button that calls `Broker::cancel`, Local Only
   and provider settings, and the summary rendered as sanitised Markdown with
   raw HTML off (T17).
5. **Retire the old paths.** Route the inherited in-process agent and Local Only
   gaps from the fork audit through the broker or switch them off.

SEC-008 (MCP), SEC-014 (signed images and updates) and SEC-018 (confirmation
UI) stay release-blocking but are outside this slice.

## Known limits

- The Linux build of `sentinel-public-fetch` warns about an unused function
  (Linux is not a supported target), so workspace-wide
  `clippy -D warnings` fails on Linux before reaching these crates. The new
  crates are clippy-clean.
- A model call that is already sent when the audit log fails cannot be
  recalled; the result is withheld and the agent stopped.
- Ollama has no authentication (T13): any local process can call it.

## Desktop wiring (step 1 of the Mac work)

`desktop/src/sentinel.rs` (macOS only; other targets get
`sentinel_unavailable.rs`) starts the broker, gateway and audit log with the
browser. The audit log lives in the app data folder under `sentinel-audit/`,
its checkpoint key in the login Keychain (`sentinel-audit-checkpoint`).

- Chrome-only commands: `sentinel_status`, `sentinel_research_start`,
  `sentinel_research_cancel`, `sentinel_set_model`.
- UI: the AI panel's menu has "Sentinel research agent", with the model
  field, a goal field, Summarise, Cancel, and the answer shown as plain text
  (no Markdown or HTML at all, which is stricter than T17 asks).
- Local Only, Ollama only. Cloud providers and their Keychain keys come later.
- Interim, and recorded in every task's audit record: the agent runs on a
  thread inside the app (`in-process-not-isolated`) until the VM helper
  (item 1) lands, and page text comes from the browser's page reader on the
  user's own tab until item 2 lands.
