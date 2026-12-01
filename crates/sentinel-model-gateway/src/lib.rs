//! The model gateway (ADR-009).
//!
//! Every model call from an agent goes through [`ModelGateway::generate`].
//! The gateway, not the agent, decides where a request may go:
//!
//! * **Local Only** is on by default. While it is on, a cloud provider is
//!   never called, and a failing local model returns an error instead of
//!   falling back (SEC-016). In fact the gateway never falls back at all: a
//!   request goes to exactly one provider or to none.
//! * **Data classes**: `Secrets` never leave, `Sensitive` needs a per-request
//!   approval before it may go to a cloud provider.
//! * **Providers**: Ollama on loopback (local), Anthropic, and any
//!   OpenAI-compatible service the user adds (cloud). Added providers start
//!   disabled for agents. Cloud base URLs must be public `https`, and their
//!   DNS answers are vetted so a hostile name cannot point at the LAN.
//! * **Secrets**: provider keys are read from the secret store only to build
//!   the outgoing request. Known keys and common key shapes are redacted from
//!   prompts and from model output (SEC-009).

mod providers;
mod redact;
mod transport;

pub use providers::{validate_provider, ConfigError, Provider, ProviderKind};
pub use redact::redact;
pub use transport::{HttpRequest, HttpTransport, ReqwestTransport, TransportError};

use sentinel_agent_protocol::{ChatMessage, DataClass, DenialCode, ModelRoute};
use std::sync::RwLock;

/// Reads provider keys. On macOS this is backed by Keychain (ADR-012).
pub trait SecretStore: Send + Sync {
    fn provider_key(&self, provider_id: &str) -> Option<String>;
    /// Every secret the host holds, so the gateway can scrub them from text.
    fn known_secrets(&self) -> Vec<String>;
}

/// The user's model settings. Only the host UI changes these; no agent
/// operation can.
#[derive(Debug, Clone)]
pub struct GatewaySettings {
    pub local_only: bool,
    /// The global "disable all cloud" switch.
    pub cloud_enabled: bool,
    pub providers: Vec<Provider>,
    /// Which provider and model agents use.
    pub agent_model: Option<(String, String)>,
}

impl Default for GatewaySettings {
    fn default() -> Self {
        Self {
            local_only: true,
            cloud_enabled: true,
            providers: vec![Provider::ollama_default(), Provider::anthropic_default()],
            agent_model: None,
        }
    }
}

/// One model request from the broker.
#[derive(Debug, Clone)]
pub struct GenerateRequest {
    pub system: String,
    pub messages: Vec<ChatMessage>,
    pub data_class: DataClass,
    pub max_output_tokens: u32,
    /// The user approved sending this one request to the cloud.
    pub cloud_approved: bool,
}

/// What happened, for the audit log. Holds no prompt or output text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallMeta {
    pub provider: String,
    pub host: String,
    pub model: String,
    pub data_class: DataClass,
    pub route: Option<ModelRoute>,
    pub redactions: u32,
}

#[derive(Debug)]
pub struct GenerateOutcome {
    pub meta: CallMeta,
    pub result: Result<(String, ModelRoute), DenialCode>,
}

/// Largest model reply the gateway will accept.
pub const MAX_RESPONSE_BYTES: usize = 512 * 1024;

pub struct ModelGateway<T, S> {
    settings: RwLock<GatewaySettings>,
    transport: T,
    secrets: S,
}

impl<T: HttpTransport, S: SecretStore> ModelGateway<T, S> {
    pub fn new(settings: GatewaySettings, transport: T, secrets: S) -> Result<Self, ConfigError> {
        for p in &settings.providers {
            validate_provider(p)?;
        }
        Ok(Self {
            settings: RwLock::new(settings),
            transport,
            secrets,
        })
    }

    pub fn settings(&self) -> GatewaySettings {
        self.settings
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    /// Host-only: replace the settings after validating every provider.
    pub fn update_settings(&self, settings: GatewaySettings) -> Result<(), ConfigError> {
        for p in &settings.providers {
            validate_provider(p)?;
        }
        *self.settings.write().unwrap_or_else(|p| p.into_inner()) = settings;
        Ok(())
    }

    pub async fn generate(&self, request: GenerateRequest) -> GenerateOutcome {
        let settings = self.settings();
        let mut meta = CallMeta {
            provider: String::new(),
            host: String::new(),
            model: String::new(),
            data_class: request.data_class,
            route: None,
            redactions: 0,
        };
        let provider = match plan(&settings, &request, &mut meta) {
            Ok(p) => p,
            Err(code) => {
                return GenerateOutcome {
                    meta,
                    result: Err(code),
                }
            }
        };
        let model = meta.model.clone();
        let route = provider.route();

        // Scrub secrets before anything leaves the host.
        let known = self.secrets.known_secrets();
        let (system, n) = redact(&request.system, &known);
        meta.redactions += n;
        let mut messages = Vec::with_capacity(request.messages.len());
        for m in &request.messages {
            let (content, n) = redact(&m.content, &known);
            meta.redactions += n;
            messages.push(ChatMessage {
                role: m.role,
                content,
            });
        }

        let key = match provider.kind {
            ProviderKind::Ollama => None,
            _ => match self.secrets.provider_key(&provider.id) {
                Some(k) => Some(k),
                None => {
                    return GenerateOutcome {
                        meta,
                        result: Err(DenialCode::ModelUnavailable),
                    }
                }
            },
        };
        let http = provider.build_request(
            &model,
            &system,
            &messages,
            request.max_output_tokens,
            key.as_deref(),
        );
        let result = match self.transport.post_json(http).await {
            Ok(body) => match provider.parse_response(&body) {
                Some(text) => {
                    let (text, n) = redact(&text, &known);
                    meta.redactions += n;
                    Ok((text, route))
                }
                None => Err(DenialCode::ModelUnavailable),
            },
            // No fallback: the request went to one provider and it failed.
            Err(_) => Err(DenialCode::ModelUnavailable),
        };
        GenerateOutcome { meta, result }
    }
}

/// Picks the one provider a request may use, or refuses. Pure, so every rule
/// is unit-tested without a network.
fn plan<'a>(
    settings: &'a GatewaySettings,
    request: &GenerateRequest,
    meta: &mut CallMeta,
) -> Result<&'a Provider, DenialCode> {
    if request.data_class == DataClass::Secrets {
        return Err(DenialCode::SecretsBlocked);
    }
    let Some((provider_id, model)) = &settings.agent_model else {
        return Err(DenialCode::ModelUnavailable);
    };
    let Some(provider) = settings.providers.iter().find(|p| &p.id == provider_id) else {
        return Err(DenialCode::ModelUnavailable);
    };
    meta.provider = provider.id.clone();
    meta.host = provider.host();
    meta.model = model.clone();
    meta.route = Some(provider.route());
    if !provider.models.iter().any(|m| m == model) {
        return Err(DenialCode::ModelUnavailable);
    }
    if provider.route() == ModelRoute::Cloud {
        if settings.local_only {
            return Err(DenialCode::LocalOnly);
        }
        if !settings.cloud_enabled {
            return Err(DenialCode::CloudDisabled);
        }
        if request.data_class >= DataClass::Sensitive && !request.cloud_approved {
            return Err(DenialCode::NeedsApproval);
        }
    }
    if !provider.enabled_for_agents {
        return Err(DenialCode::ProviderDisabled);
    }
    Ok(provider)
}

#[cfg(test)]
mod tests;
