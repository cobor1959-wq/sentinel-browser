//! The Sentinel permission broker (ADR-003, ADR-004, handoff section 6).
//!
//! Every request from a sandboxed agent arrives here as one frame on the one
//! socket the host made for that agent, so the connection itself identifies
//! the caller. For each request the broker runs the decision sequence from
//! handoff 6.3:
//!
//! 1. identify the caller (the connection) and decode against the closed
//!    protocol, rejecting unknown operations, fields and versions;
//! 2. check size limits and that `seq` increases (no replay);
//! 3. load the agent's immutable base policy and check the operation is
//!    allowed for it;
//! 4. check the capability token: bound to this connection and operation,
//!    unexpired, unrevoked, uses left;
//! 5. check cancellation, the runtime limit and per-operation rate limits;
//! 6. execute in the host, never in the agent, and return the minimum result;
//! 7. write an audit record. If the record cannot be written, the result is
//!    withheld and the agent is stopped (fail closed).
//!
//! The broker never trusts anything the agent says about itself: the tab, the
//! data class floor and the agent kind come from the host's [`TaskSpec`].

mod policy;
#[cfg(unix)]
pub mod runtime;
mod tokens;

pub use policy::{base_policy, Policy};
pub use tokens::{ConnId, TokenError, TokenTable};

use ring::rand::{SecureRandom, SystemRandom};
use sentinel_agent_protocol::{
    decode_request, encode, AgentKind, DataClass, Denial, DenialCode, Grant, OpKind, Operation,
    Outcome, Reply, Request, Response, TabHandle, TaskBrief, MAX_GOAL_BYTES, PROTOCOL_VERSION,
};
use sentinel_audit_log::{Actor, AuditEvent, AuditLog, Decision, SandboxInfo};
use sentinel_model_gateway::{
    GenerateOutcome, GenerateRequest, HttpTransport, ModelGateway, SecretStore,
};
use std::{
    collections::HashMap,
    future::Future,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    sync::watch,
};

/// Text of one page as the browser extracted it (ADR-005). On macOS this
/// comes from a script in an isolated WebKit content world, with password,
/// card and one-time-code fields already removed.
#[derive(Debug, Clone)]
pub struct PageText {
    pub title: String,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("page snapshot unavailable")]
pub struct PageError;

/// Where page snapshots come from: the browser's agent profile.
pub trait PageSource: Send + Sync + 'static {
    /// `tab` is the host's real tab id from the [`TaskSpec`], never a value
    /// from the agent.
    fn snapshot(
        &self,
        tab: &str,
        max_chars: usize,
    ) -> impl Future<Output = Result<PageText, PageError>> + Send;
}

/// Where model calls go: the model gateway.
pub trait ModelPort: Send + Sync + 'static {
    fn generate(&self, request: GenerateRequest) -> impl Future<Output = GenerateOutcome> + Send;
}

impl<T: HttpTransport + 'static, S: SecretStore + 'static> ModelPort for ModelGateway<T, S> {
    fn generate(&self, request: GenerateRequest) -> impl Future<Output = GenerateOutcome> + Send {
        ModelGateway::generate(self, request)
    }
}

/// What the host (the user, through the UI) asked for.
#[derive(Debug, Clone)]
pub struct TaskSpec {
    pub goal: String,
    /// The real tab id inside the agent's browsing profile (ADR-006).
    pub tab: String,
    /// The lowest data class any model call in this task may use. The agent
    /// can raise it, never lower it.
    pub data_class_floor: DataClass,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AgentId(String);

impl AgentId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskStatus {
    Running,
    Completed { summary: String },
    Cancelled { by: Actor },
    Failed { code: &'static str },
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum BrokerError {
    #[error("unknown agent")]
    UnknownAgent,
    #[error("agent already has a connection")]
    AlreadyConnected,
    #[error("agent is no longer running")]
    NotRunning,
    #[error("task goal is too long")]
    GoalTooLong,
    #[error("audit log unavailable")]
    AuditUnavailable,
}

struct Agent {
    policy: Policy,
    spec: TaskSpec,
    tab_handle: TabHandle,
    created: Instant,
    conn: Option<ConnId>,
    greeted: bool,
    last_seq: u64,
    requests: u32,
    page_reads: u32,
    model_calls: u32,
    malformed: u32,
    status: TaskStatus,
    cancel: watch::Sender<bool>,
}

#[derive(Default)]
struct State {
    tokens: TokenTable,
    agents: HashMap<AgentId, Agent>,
    next_conn: u64,
}

pub struct Broker<P, M> {
    audit: Arc<AuditLog>,
    pages: P,
    models: M,
    state: Mutex<State>,
    rng: SystemRandom,
}

/// What a request was admitted to do, after every check passed.
enum Admitted {
    Hello,
    ReadPage { tab: String, max_chars: usize },
    Model(GenerateRequest),
    Complete(String),
}

struct Refusal {
    code: DenialCode,
    close: bool,
}

fn refuse(code: DenialCode) -> Refusal {
    Refusal { code, close: false }
}

impl<P: PageSource, M: ModelPort> Broker<P, M> {
    pub fn new(audit: Arc<AuditLog>, pages: P, models: M) -> Self {
        Self {
            audit,
            pages,
            models,
            state: Mutex::new(State::default()),
            rng: SystemRandom::new(),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn random_hex(&self, bytes: usize) -> String {
        let mut raw = vec![0u8; bytes];
        self.rng
            .fill(&mut raw)
            .expect("system random source failed");
        raw.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Registers a new agent task. Nothing runs until a sandbox connects.
    pub fn create_agent(
        &self,
        kind: AgentKind,
        spec: TaskSpec,
        sandbox: SandboxInfo,
    ) -> Result<AgentId, BrokerError> {
        if spec.goal.len() > MAX_GOAL_BYTES {
            return Err(BrokerError::GoalTooLong);
        }
        let policy = base_policy(kind);
        let id = AgentId(format!("agent-{}", self.random_hex(8)));
        self.audit
            .append(AuditEvent::AgentCreated {
                agent: id.0.clone(),
                kind: "research".into(),
                policy_version: policy.version.into(),
                sandbox,
            })
            .map_err(|_| BrokerError::AuditUnavailable)?;
        let (cancel, _) = watch::channel(false);
        let tab_handle = TabHandle(format!("tab-{}", self.random_hex(8)));
        self.lock().agents.insert(
            id.clone(),
            Agent {
                policy,
                spec,
                tab_handle,
                created: Instant::now(),
                conn: None,
                greeted: false,
                last_seq: 0,
                requests: 0,
                page_reads: 0,
                model_calls: 0,
                malformed: 0,
                status: TaskStatus::Running,
                cancel,
            },
        );
        Ok(id)
    }

    /// The model port, so the host can change model settings.
    pub fn models(&self) -> &M {
        &self.models
    }

    pub fn policy(&self, agent: &AgentId) -> Option<Policy> {
        self.lock().agents.get(agent).map(|a| a.policy.clone())
    }

    pub fn status(&self, agent: &AgentId) -> Option<TaskStatus> {
        self.lock().agents.get(agent).map(|a| a.status.clone())
    }

    /// Live capability tokens held by an agent's connection.
    pub fn live_tokens(&self, agent: &AgentId) -> usize {
        let state = self.lock();
        match state.agents.get(agent).and_then(|a| a.conn) {
            Some(conn) => state.tokens.live_for(conn),
            None => 0,
        }
    }

    /// Stops an agent: marks it cancelled, revokes every token at once and
    /// wakes its session so the connection drops. The runtime then stops the
    /// sandbox (SEC-017). Returns false if it was not running.
    pub fn cancel(&self, agent: &AgentId, by: Actor) -> bool {
        let revoked = {
            let mut state = self.lock();
            let State { tokens, agents, .. } = &mut *state;
            let Some(a) = agents.get_mut(agent) else {
                return false;
            };
            if a.status != TaskStatus::Running {
                return false;
            }
            a.status = TaskStatus::Cancelled { by };
            let _ = a.cancel.send(true);
            a.conn.map(|c| tokens.revoke(c)).unwrap_or(0)
        };
        let _ = self.audit.append(AuditEvent::AgentCancelled {
            agent: agent.0.clone(),
            by,
        });
        let _ = self.audit.append(AuditEvent::TokensRevoked {
            agent: agent.0.clone(),
            count: revoked,
        });
        true
    }

    /// A watch that turns true when the agent is cancelled or stopped.
    pub fn cancel_signal(&self, agent: &AgentId) -> Option<watch::Receiver<bool>> {
        self.lock().agents.get(agent).map(|a| a.cancel.subscribe())
    }

    /// Lets the runtime record a failure it detected (launch, timeout, ...).
    pub fn fail_external(&self, agent: &AgentId, code: &'static str) {
        self.fail(agent, code);
    }

    fn fail(&self, agent: &AgentId, code: &'static str) {
        let revoked = {
            let mut state = self.lock();
            let State { tokens, agents, .. } = &mut *state;
            let Some(a) = agents.get_mut(agent) else {
                return;
            };
            if a.status == TaskStatus::Running {
                a.status = TaskStatus::Failed { code };
            }
            let _ = a.cancel.send(true);
            a.conn.map(|c| tokens.revoke(c)).unwrap_or(0)
        };
        let _ = self.audit.append(AuditEvent::AgentFailed {
            agent: agent.0.clone(),
            code: code.into(),
        });
        if revoked > 0 {
            let _ = self.audit.append(AuditEvent::TokensRevoked {
                agent: agent.0.clone(),
                count: revoked,
            });
        }
    }

    /// Called by the runtime once the sandbox is gone. Returns the final
    /// status and forgets the agent.
    pub fn retire(&self, agent: &AgentId) -> Option<TaskStatus> {
        let (status, revoked) = {
            let mut state = self.lock();
            let State { tokens, agents, .. } = &mut *state;
            let mut a = agents.remove(agent)?;
            if a.status == TaskStatus::Running {
                a.status = TaskStatus::Failed {
                    code: "agent_disconnected",
                };
            }
            (a.status, a.conn.map(|c| tokens.revoke(c)).unwrap_or(0))
        };
        if revoked > 0 {
            let _ = self.audit.append(AuditEvent::TokensRevoked {
                agent: agent.0.clone(),
                count: revoked,
            });
        }
        let _ = self.audit.append(AuditEvent::AgentDestroyed {
            agent: agent.0.clone(),
        });
        Some(status)
    }

    /// Serves the agent's one connection until it completes, is cancelled,
    /// misbehaves or goes quiet. A second connection for the same agent is
    /// refused.
    pub async fn serve<S>(&self, agent: &AgentId, mut stream: S) -> Result<(), BrokerError>
    where
        S: AsyncRead + AsyncWrite + Unpin + Send,
    {
        let (conn, mut cancelled, idle) = {
            let mut state = self.lock();
            state.next_conn += 1;
            let conn = ConnId(state.next_conn);
            let a = state
                .agents
                .get_mut(agent)
                .ok_or(BrokerError::UnknownAgent)?;
            if a.status != TaskStatus::Running {
                return Err(BrokerError::NotRunning);
            }
            if a.conn.is_some() {
                return Err(BrokerError::AlreadyConnected);
            }
            a.conn = Some(conn);
            (conn, a.cancel.subscribe(), a.policy.idle_timeout)
        };
        if self
            .audit
            .append(AuditEvent::AgentConnected {
                agent: agent.0.clone(),
            })
            .is_err()
        {
            self.fail(agent, "audit_unavailable");
            return Err(BrokerError::AuditUnavailable);
        }

        loop {
            let frame = tokio::select! {
                _ = cancelled.wait_for(|c| *c) => return Ok(()),
                read = tokio::time::timeout(idle, read_frame(&mut stream)) => read,
            };
            let bytes = match frame {
                Err(_) => {
                    self.fail(agent, "idle_timeout");
                    return Ok(());
                }
                Ok(Err(FrameRead::Closed)) => return Ok(()),
                Ok(Err(FrameRead::TooLarge)) => {
                    // The stream cannot be resynchronised after an oversized
                    // header, so refuse and hang up.
                    let response = denied(0, DenialCode::TooLarge);
                    self.record(
                        agent,
                        0,
                        "unknown",
                        Decision::Deny,
                        Some(DenialCode::TooLarge),
                        0,
                        0,
                    );
                    let _ = write_frame(&mut stream, &encode(&response)).await;
                    self.fail(agent, "oversized_frame");
                    return Ok(());
                }
                Ok(Err(FrameRead::Io)) => {
                    self.fail(agent, "connection_error");
                    return Ok(());
                }
                Ok(Ok(bytes)) => bytes,
            };

            let handled = tokio::select! {
                // Cancelling mid-request drops the in-flight work, including a
                // model call, and its result never reaches the agent.
                _ = cancelled.wait_for(|c| *c) => return Ok(()),
                handled = self.handle(agent, conn, &bytes) => handled,
            };
            let (response, close) = handled;
            if write_frame(&mut stream, &encode(&response)).await.is_err() {
                self.fail(agent, "connection_error");
                return Ok(());
            }
            if close {
                return Ok(());
            }
        }
    }

    async fn handle(&self, agent: &AgentId, conn: ConnId, bytes: &[u8]) -> (Response, bool) {
        let bytes_in = bytes.len() as u64;
        let (seq, op_name, admitted) = self.admit(agent, conn, bytes);
        let admitted = match admitted {
            Ok(a) => a,
            Err(refusal) => {
                let response = denied(seq, refusal.code);
                let logged = self.record(
                    agent,
                    seq,
                    op_name,
                    Decision::Deny,
                    Some(refusal.code),
                    bytes_in,
                    0,
                );
                if !logged {
                    return self.audit_failed(agent, seq);
                }
                if refusal.close {
                    self.fail(agent, refusal.code.as_str());
                }
                return (response, refusal.close);
            }
        };

        let mut close = false;
        let result: Result<Reply, DenialCode> = match admitted {
            Admitted::Hello => self.welcome(agent, conn),
            Admitted::ReadPage { tab, max_chars } => {
                match self.pages.snapshot(&tab, max_chars).await {
                    Ok(page) => {
                        let (text, truncated) = truncate_chars(&page.text, max_chars);
                        let (title, _) = truncate_chars(&page.title, 512);
                        Ok(Reply::PageSnapshot {
                            title,
                            text,
                            truncated,
                            untrusted: true,
                        })
                    }
                    Err(PageError) => Err(DenialCode::PageUnavailable),
                }
            }
            Admitted::Model(request) => {
                let outcome = self.models.generate(request).await;
                let meta = &outcome.meta;
                let logged = self
                    .audit
                    .append(AuditEvent::ModelCall {
                        agent: agent.0.clone(),
                        provider: meta.provider.clone(),
                        host: meta.host.clone(),
                        model: meta.model.clone(),
                        data_class: class_name(meta.data_class).into(),
                        route: match meta.route {
                            Some(sentinel_agent_protocol::ModelRoute::Local) => "local",
                            Some(sentinel_agent_protocol::ModelRoute::Cloud) => "cloud",
                            None => "none",
                        }
                        .into(),
                        decision: if outcome.result.is_ok() {
                            Decision::Allow
                        } else {
                            Decision::Deny
                        },
                        code: outcome.result.as_ref().err().map(|c| c.as_str().to_owned()),
                        redactions: meta.redactions,
                    })
                    .is_ok();
                if !logged {
                    return self.audit_failed(agent, seq);
                }
                outcome
                    .result
                    .map(|(text, route)| Reply::ModelOutput { text, route })
            }
            Admitted::Complete(summary) => {
                close = true;
                self.complete(agent, conn, summary)
            }
        };

        let response = match result {
            Ok(reply) => Response {
                v: PROTOCOL_VERSION,
                seq,
                outcome: Outcome::Ok { reply },
            },
            Err(code) => denied(seq, code),
        };
        let bytes_out = encode(&response).len() as u64;
        let (decision, code) = match &response.outcome {
            Outcome::Ok { .. } => (Decision::Allow, None),
            Outcome::Denied { denial } => (Decision::Deny, Some(denial.code)),
        };
        if !self.record(agent, seq, op_name, decision, code, bytes_in, bytes_out) {
            return self.audit_failed(agent, seq);
        }
        (response, close)
    }

    /// Steps 1 to 5 of the decision sequence, all under one lock so no check
    /// can race a cancel or revoke.
    fn admit(
        &self,
        agent: &AgentId,
        conn: ConnId,
        bytes: &[u8],
    ) -> (u64, &'static str, Result<Admitted, Refusal>) {
        let now = Instant::now();
        let mut state = self.lock();
        let State { tokens, agents, .. } = &mut *state;
        let Some(a) = agents.get_mut(agent) else {
            return (
                0,
                "unknown",
                Err(Refusal {
                    code: DenialCode::Cancelled,
                    close: true,
                }),
            );
        };

        let request: Request = match decode_request(bytes) {
            Ok(r) => r,
            Err(_) => {
                a.malformed += 1;
                let close = a.malformed >= a.policy.max_malformed;
                return (
                    0,
                    "unknown",
                    Err(Refusal {
                        code: DenialCode::Malformed,
                        close,
                    }),
                );
            }
        };
        let seq = request.seq;
        let kind = request.op.kind();
        let name = kind.as_str();
        let deny = |r: Refusal| (seq, name, Err(r));

        if request.v != PROTOCOL_VERSION {
            return deny(Refusal {
                code: DenialCode::UnsupportedVersion,
                close: true,
            });
        }
        if a.status != TaskStatus::Running {
            return deny(Refusal {
                code: DenialCode::Cancelled,
                close: true,
            });
        }
        if now.duration_since(a.created) >= a.policy.max_runtime {
            return deny(Refusal {
                code: DenialCode::TimeLimit,
                close: true,
            });
        }
        if seq <= a.last_seq {
            return deny(refuse(DenialCode::Replay));
        }
        a.last_seq = seq;
        a.requests += 1;
        if a.requests > a.policy.max_requests {
            return deny(Refusal {
                code: DenialCode::RateLimited,
                close: true,
            });
        }
        if request.op.check_limits().is_err() {
            return deny(refuse(DenialCode::TooLarge));
        }
        if !a.policy.allowed.contains(&kind) {
            return deny(refuse(DenialCode::NotPermitted));
        }

        if let Operation::Hello { agent: claimed } = &request.op {
            if a.greeted {
                return deny(refuse(DenialCode::AlreadyGreeted));
            }
            if *claimed != a.policy.kind {
                return deny(Refusal {
                    code: DenialCode::NotPermitted,
                    close: true,
                });
            }
            return (seq, name, Ok(Admitted::Hello));
        }
        if !a.greeted {
            return deny(refuse(DenialCode::NotHelloFirst));
        }
        let Some(token) = &request.token else {
            return deny(refuse(DenialCode::BadToken));
        };
        if tokens.redeem(token, conn, kind, now).is_err() {
            return deny(refuse(DenialCode::BadToken));
        }

        let admitted = match request.op {
            Operation::Hello { .. } => unreachable!("handled above"),
            Operation::BrowserReadPageText { tab, max_chars } => {
                if tab != a.tab_handle {
                    return deny(refuse(DenialCode::WrongTab));
                }
                a.page_reads += 1;
                if a.page_reads > a.policy.max_page_reads {
                    return deny(refuse(DenialCode::RateLimited));
                }
                Admitted::ReadPage {
                    tab: a.spec.tab.clone(),
                    max_chars: (max_chars as usize).min(a.policy.max_snapshot_chars),
                }
            }
            Operation::ModelGenerate {
                system,
                messages,
                data_class,
                max_output_tokens,
            } => {
                a.model_calls += 1;
                if a.model_calls > a.policy.max_model_calls {
                    return deny(refuse(DenialCode::RateLimited));
                }
                Admitted::Model(GenerateRequest {
                    system,
                    messages,
                    // The agent may raise the class, never lower it.
                    data_class: data_class.max(a.spec.data_class_floor),
                    max_output_tokens,
                    // Per-request cloud approval needs the confirmation UI,
                    // which no agent input can satisfy (SEC-018).
                    cloud_approved: false,
                })
            }
            Operation::TaskComplete { summary } => Admitted::Complete(summary),
        };
        (seq, name, Ok(admitted))
    }

    fn welcome(&self, agent: &AgentId, conn: ConnId) -> Result<Reply, DenialCode> {
        let now = Instant::now();
        let (grants, brief, ttl) = {
            let mut state = self.lock();
            let State { tokens, agents, .. } = &mut *state;
            let a = agents.get_mut(agent).ok_or(DenialCode::Cancelled)?;
            a.greeted = true;
            let remaining = a
                .policy
                .max_runtime
                .saturating_sub(now.duration_since(a.created));
            let ttl = remaining.min(Duration::from_secs(30 * 60));
            let mut grants = Vec::new();
            for op in a
                .policy
                .allowed
                .iter()
                .copied()
                .filter(|op| *op != OpKind::Hello)
            {
                let uses = match op {
                    OpKind::BrowserReadPageText => Some(a.policy.max_page_reads),
                    OpKind::ModelGenerate => Some(a.policy.max_model_calls),
                    OpKind::TaskComplete => Some(1),
                    OpKind::Hello => None,
                };
                let token = tokens.issue(conn, op, ttl, uses, now);
                grants.push(Grant { op, token, uses });
            }
            let brief = TaskBrief {
                goal: a.spec.goal.clone(),
                tab: a.tab_handle.clone(),
            };
            (grants, brief, ttl)
        };
        let ops = grants.iter().map(|g| g.op.as_str().to_owned()).collect();
        self.audit
            .append(AuditEvent::TokensIssued {
                agent: agent.0.clone(),
                ops,
                expires_in_secs: ttl.as_secs(),
            })
            .map_err(|_| DenialCode::AuditUnavailable)?;
        Ok(Reply::Welcome {
            task: brief,
            grants,
        })
    }

    fn complete(
        &self,
        agent: &AgentId,
        conn: ConnId,
        summary: String,
    ) -> Result<Reply, DenialCode> {
        let bytes = summary.len() as u64;
        let revoked = {
            let mut state = self.lock();
            let State { tokens, agents, .. } = &mut *state;
            let a = agents.get_mut(agent).ok_or(DenialCode::Cancelled)?;
            if a.status != TaskStatus::Running {
                return Err(DenialCode::Cancelled);
            }
            a.status = TaskStatus::Completed { summary };
            tokens.revoke(conn)
        };
        let ok = self
            .audit
            .append(AuditEvent::AgentCompleted {
                agent: agent.0.clone(),
                summary_bytes: bytes,
            })
            .is_ok()
            && self
                .audit
                .append(AuditEvent::TokensRevoked {
                    agent: agent.0.clone(),
                    count: revoked,
                })
                .is_ok();
        if ok {
            Ok(Reply::Done)
        } else {
            Err(DenialCode::AuditUnavailable)
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn record(
        &self,
        agent: &AgentId,
        seq: u64,
        op: &str,
        decision: Decision,
        code: Option<DenialCode>,
        bytes_in: u64,
        bytes_out: u64,
    ) -> bool {
        self.audit
            .append(AuditEvent::BrokerDecision {
                agent: agent.0.clone(),
                seq,
                op: op.into(),
                decision,
                code: code.map(|c| c.as_str().to_owned()),
                bytes_in,
                bytes_out,
            })
            .is_ok()
    }

    /// Fail closed: a decision that cannot be logged is withheld and the
    /// agent is stopped.
    fn audit_failed(&self, agent: &AgentId, seq: u64) -> (Response, bool) {
        self.fail(agent, "audit_unavailable");
        (denied(seq, DenialCode::AuditUnavailable), true)
    }
}

fn denied(seq: u64, code: DenialCode) -> Response {
    Response {
        v: PROTOCOL_VERSION,
        seq,
        outcome: Outcome::Denied {
            denial: Denial { code },
        },
    }
}

fn class_name(c: DataClass) -> &'static str {
    match c {
        DataClass::Public => "public",
        DataClass::Personal => "personal",
        DataClass::Sensitive => "sensitive",
        DataClass::Secrets => "secrets",
    }
}

fn truncate_chars(s: &str, max: usize) -> (String, bool) {
    match s.char_indices().nth(max) {
        Some((cut, _)) => (s[..cut].to_owned(), true),
        None => (s.to_owned(), false),
    }
}

enum FrameRead {
    Closed,
    TooLarge,
    Io,
}

async fn read_frame<S: AsyncRead + Unpin>(stream: &mut S) -> Result<Vec<u8>, FrameRead> {
    let mut header = [0u8; 4];
    match stream.read_exact(&mut header).await {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Err(FrameRead::Closed),
        Err(_) => return Err(FrameRead::Io),
    }
    let len = u32::from_be_bytes(header) as usize;
    if len > sentinel_agent_protocol::MAX_FRAME_BYTES {
        return Err(FrameRead::TooLarge);
    }
    let mut payload = vec![0u8; len];
    stream
        .read_exact(&mut payload)
        .await
        .map_err(|_| FrameRead::Io)?;
    Ok(payload)
}

async fn write_frame<S: AsyncWrite + Unpin>(stream: &mut S, payload: &[u8]) -> std::io::Result<()> {
    stream
        .write_all(&(payload.len() as u32).to_be_bytes())
        .await?;
    stream.write_all(payload).await?;
    stream.flush().await
}
