use crate::transport::HttpRequest;
use sentinel_agent_protocol::{ChatMessage, ModelRoute, Role};
use serde_json::{json, Value};
use std::net::IpAddr;
use url::Url;

/// Anthropic Messages API version sent with every request.
pub const ANTHROPIC_VERSION: &str = "2026-10-21";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderKind {
    /// Local runtime on loopback. Ollama has no authentication, so prompts sent
    /// to it are treated as visible to other local software (T13).
    Ollama,
    Anthropic,
    /// Any service that speaks the OpenAI chat-completions format (OpenAI,
    /// Gemini, DeepSeek, Kimi, ...). Always counts as cloud.
    OpenAiCompatible,
}

#[derive(Debug, Clone)]
pub struct Provider {
    pub id: String,
    pub kind: ProviderKind,
    pub base_url: Url,
    /// Added providers start disabled for agents.
    pub enabled_for_agents: bool,
    pub models: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    #[error("a local model runtime must be on this Mac's loopback address over http")]
    LocalNotLoopback,
    #[error("a cloud provider must use a public https address")]
    CloudNotPublicHttps,
    #[error("provider id must be 1-64 letters, digits, '-' or '_'")]
    BadId,
}

impl Provider {
    pub fn ollama_default() -> Self {
        Self {
            id: "ollama".into(),
            kind: ProviderKind::Ollama,
            base_url: Url::parse("http://127.0.0.1:11434").expect("static url"),
            enabled_for_agents: true,
            models: Vec::new(),
        }
    }

    pub fn anthropic_default() -> Self {
        Self {
            id: "anthropic".into(),
            kind: ProviderKind::Anthropic,
            base_url: Url::parse("https://api.anthropic.com").expect("static url"),
            enabled_for_agents: false,
            models: vec!["claude-opus-5-5".into()],
        }
    }

    pub fn route(&self) -> ModelRoute {
        match self.kind {
            ProviderKind::Ollama => ModelRoute::Local,
            _ => ModelRoute::Cloud,
        }
    }

    pub fn host(&self) -> String {
        self.base_url.host_str().unwrap_or_default().to_owned()
    }

    fn endpoint(&self, path: &str) -> String {
        format!("{}{}", self.base_url.as_str().trim_end_matches('/'), path)
    }

    pub(crate) fn build_request(
        &self,
        model: &str,
        system: &str,
        messages: &[ChatMessage],
        max_tokens: u32,
        key: Option<&str>,
    ) -> HttpRequest {
        let role = |r: Role| match r {
            Role::User => "user",
            Role::Assistant => "assistant",
        };
        let chat = |with_system: bool| {
            let mut out = Vec::new();
            if with_system && !system.is_empty() {
                out.push(json!({"role": "system", "content": system}));
            }
            out.extend(
                messages
                    .iter()
                    .map(|m| json!({"role": role(m.role), "content": m.content})),
            );
            out
        };
        let (url, headers, body) = match self.kind {
            ProviderKind::Ollama => (
                self.endpoint("/api/chat"),
                vec![],
                json!({
                    "model": model,
                    "stream": false,
                    "messages": chat(true),
                    "options": {"num_predict": max_tokens},
                }),
            ),
            ProviderKind::Anthropic => (
                self.endpoint("/v1/messages"),
                vec![
                    ("x-api-key".to_owned(), key.unwrap_or_default().to_owned()),
                    ("anthropic-version".to_owned(), ANTHROPIC_VERSION.to_owned()),
                ],
                json!({
                    "model": model,
                    "max_tokens": max_tokens,
                    "system": system,
                    "messages": chat(false),
                }),
            ),
            ProviderKind::OpenAiCompatible => (
                self.endpoint("/chat/completions"),
                vec![(
                    "authorization".to_owned(),
                    format!("Bearer {}", key.unwrap_or_default()),
                )],
                json!({
                    "model": model,
                    "max_tokens": max_tokens,
                    "messages": chat(true),
                }),
            ),
        };
        HttpRequest {
            url,
            headers,
            body: serde_json::to_vec(&body).unwrap_or_default(),
            route: self.route(),
        }
    }

    pub(crate) fn parse_response(&self, body: &[u8]) -> Option<String> {
        let v: Value = serde_json::from_slice(body).ok()?;
        match self.kind {
            ProviderKind::Ollama => v["message"]["content"].as_str().map(str::to_owned),
            ProviderKind::Anthropic => {
                let blocks = v["content"].as_array()?;
                let text: Vec<&str> = blocks
                    .iter()
                    .filter(|b| b["type"] == "text")
                    .filter_map(|b| b["text"].as_str())
                    .collect();
                if text.is_empty() && v["stop_reason"] == "refusal" {
                    return Some("The model declined this request.".into());
                }
                Some(text.join(""))
            }
            ProviderKind::OpenAiCompatible => v["choices"][0]["message"]["content"]
                .as_str()
                .map(str::to_owned),
        }
    }
}

/// Checks a provider before it is saved or used.
pub fn validate_provider(p: &Provider) -> Result<(), ConfigError> {
    if p.id.is_empty()
        || p.id.len() > 64
        || !p
            .id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(ConfigError::BadId);
    }
    match p.kind {
        ProviderKind::Ollama => {
            let loopback = match p.base_url.host() {
                Some(url::Host::Ipv4(ip)) => IpAddr::V4(ip).is_loopback(),
                Some(url::Host::Ipv6(ip)) => IpAddr::V6(ip).is_loopback(),
                _ => false,
            };
            if p.base_url.scheme() != "http" || !loopback || !p.base_url.username().is_empty() {
                return Err(ConfigError::LocalNotLoopback);
            }
        }
        ProviderKind::Anthropic | ProviderKind::OpenAiCompatible => {
            if !sentinel_public_fetch::guard::public_https(&p.base_url) {
                return Err(ConfigError::CloudNotPublicHttps);
            }
        }
    }
    Ok(())
}
