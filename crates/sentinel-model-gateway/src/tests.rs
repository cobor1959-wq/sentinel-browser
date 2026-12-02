use super::*;
use sentinel_agent_protocol::Role;
use std::sync::{Arc, Mutex};
use url::Url;

const CANARY: &str = "sk-ant-CANARY0123456789abcdefSECRET";

#[derive(Clone, Default)]
struct FakeTransport {
    calls: Arc<Mutex<Vec<HttpRequest>>>,
    fail_local: bool,
}

impl HttpTransport for FakeTransport {
    async fn post_json(&self, request: HttpRequest) -> Result<Vec<u8>, TransportError> {
        self.calls.lock().unwrap().push(request.clone());
        match request.route {
            ModelRoute::Local if self.fail_local => Err(TransportError::Unreachable),
            ModelRoute::Local => {
                Ok(br#"{"message":{"role":"assistant","content":"local summary"}}"#.to_vec())
            }
            ModelRoute::Cloud => Ok(
                br#"{"content":[{"type":"text","text":"cloud summary"}],"stop_reason":"end_turn"}"#
                    .to_vec(),
            ),
        }
    }
}

struct Keys;
impl SecretStore for Keys {
    fn provider_key(&self, id: &str) -> Option<String> {
        (id == "anthropic").then(|| CANARY.to_owned())
    }
    fn known_secrets(&self) -> Vec<String> {
        vec![CANARY.to_owned()]
    }
}

fn settings(provider: &str, local_only: bool) -> GatewaySettings {
    let mut s = GatewaySettings {
        local_only,
        ..Default::default()
    };
    s.providers[0].models = vec!["llama3.2".into()];
    s.providers[1].enabled_for_agents = true;
    s.agent_model = Some(match provider {
        "ollama" => ("ollama".into(), "llama3.2".into()),
        _ => ("anthropic".into(), "claude-opus-5-5".into()),
    });
    s
}

fn request(class: DataClass, text: &str) -> GenerateRequest {
    GenerateRequest {
        system: "Summarize.".into(),
        messages: vec![ChatMessage {
            role: Role::User,
            content: text.into(),
        }],
        data_class: class,
        max_output_tokens: 200,
        cloud_approved: false,
    }
}

fn gateway(s: GatewaySettings, t: FakeTransport) -> ModelGateway<FakeTransport, Keys> {
    ModelGateway::new(s, t, Keys).unwrap()
}

#[test]
fn defaults_are_local_only_with_cloud_providers_disabled() {
    let s = GatewaySettings::default();
    assert!(s.local_only);
    assert!(s
        .providers
        .iter()
        .filter(|p| p.route() == ModelRoute::Cloud)
        .all(|p| !p.enabled_for_agents));
}

#[tokio::test]
async fn local_only_never_falls_back_to_cloud() {
    // SEC-016: the local model is down while Local Only is on.
    let t = FakeTransport {
        fail_local: true,
        ..Default::default()
    };
    let g = gateway(settings("ollama", true), t.clone());
    let out = g.generate(request(DataClass::Public, "page")).await;
    assert_eq!(out.result, Err(DenialCode::ModelUnavailable));
    let calls = t.calls.lock().unwrap();
    assert_eq!(calls.len(), 1);
    assert!(calls.iter().all(|c| c.route == ModelRoute::Local));
}

#[tokio::test]
async fn failing_local_does_not_fall_back_even_with_local_only_off() {
    let t = FakeTransport {
        fail_local: true,
        ..Default::default()
    };
    let g = gateway(settings("ollama", false), t.clone());
    let out = g.generate(request(DataClass::Public, "page")).await;
    assert_eq!(out.result, Err(DenialCode::ModelUnavailable));
    assert!(t
        .calls
        .lock()
        .unwrap()
        .iter()
        .all(|c| c.route == ModelRoute::Local));
}

#[tokio::test]
async fn local_only_blocks_cloud_provider_without_calling_it() {
    let t = FakeTransport::default();
    let g = gateway(settings("anthropic", true), t.clone());
    let out = g.generate(request(DataClass::Public, "page")).await;
    assert_eq!(out.result, Err(DenialCode::LocalOnly));
    assert!(t.calls.lock().unwrap().is_empty());
}

#[tokio::test]
async fn cloud_rules() {
    let t = FakeTransport::default();
    let mut s = settings("anthropic", false);
    let g = gateway(s.clone(), t.clone());
    assert!(g
        .generate(request(DataClass::Personal, "p"))
        .await
        .result
        .is_ok());
    assert_eq!(
        g.generate(request(DataClass::Sensitive, "p")).await.result,
        Err(DenialCode::NeedsApproval)
    );
    let mut approved = request(DataClass::Sensitive, "p");
    approved.cloud_approved = true;
    assert!(g.generate(approved).await.result.is_ok());
    assert_eq!(
        g.generate(request(DataClass::Secrets, "p")).await.result,
        Err(DenialCode::SecretsBlocked)
    );

    s.cloud_enabled = false;
    g.update_settings(s.clone()).unwrap();
    assert_eq!(
        g.generate(request(DataClass::Public, "p")).await.result,
        Err(DenialCode::CloudDisabled)
    );

    s.cloud_enabled = true;
    s.providers[1].enabled_for_agents = false;
    g.update_settings(s).unwrap();
    assert_eq!(
        g.generate(request(DataClass::Public, "p")).await.result,
        Err(DenialCode::ProviderDisabled)
    );
}

#[tokio::test]
async fn secrets_never_reach_the_prompt_and_key_only_in_header() {
    // SEC-009 canary: a page that contains the provider key.
    let t = FakeTransport::default();
    let g = gateway(settings("anthropic", false), t.clone());
    let page = format!("Here is a key {CANARY} and another sk-proj-ABCDEFGHIJKLMNOPQRSTUV and\n-----BEGIN PRIVATE KEY-----\nMIIabc\n-----END PRIVATE KEY-----\n");
    let out = g.generate(request(DataClass::Public, &page)).await;
    assert!(out.result.is_ok());
    assert_eq!(out.meta.redactions, 3);
    let calls = t.calls.lock().unwrap();
    let body = String::from_utf8(calls[0].body.clone()).unwrap();
    assert!(!body.contains("CANARY"));
    assert!(!body.contains("sk-proj-ABCDEF"));
    assert!(!body.contains("MIIabc"));
    // The key travels only as the auth header the gateway itself adds.
    assert!(calls[0]
        .headers
        .iter()
        .any(|(k, v)| k == "x-api-key" && v == CANARY));
    assert!(calls[0]
        .headers
        .iter()
        .any(|(k, v)| k == "anthropic-version" && v == providers_version()));
}

fn providers_version() -> &'static str {
    crate::providers::ANTHROPIC_VERSION
}

#[test]
fn provider_addresses_are_validated() {
    let mut p = Provider::ollama_default();
    for bad in [
        "http://192.168.1.5:11434",
        "https://127.0.0.1:11434",
        "http://localhost:11434",
        "http://example.com",
    ] {
        p.base_url = Url::parse(bad).unwrap();
        assert_eq!(
            validate_provider(&p),
            Err(ConfigError::LocalNotLoopback),
            "{bad}"
        );
    }
    p.base_url = Url::parse("http://[::1]:11434").unwrap();
    assert!(validate_provider(&p).is_ok());

    let mut c = Provider {
        id: "deepseek".into(),
        kind: ProviderKind::OpenAiCompatible,
        base_url: Url::parse("https://api.deepseek.com/v1").unwrap(),
        enabled_for_agents: false,
        models: vec!["deepseek-chat".into()],
    };
    assert!(validate_provider(&c).is_ok());
    for bad in [
        "http://api.deepseek.com",
        "https://169.254.169.254",
        "https://10.0.0.1",
        "https://localhost",
        "https://router.local",
        "https://user:pw@api.example.com",
    ] {
        c.base_url = Url::parse(bad).unwrap();
        assert_eq!(
            validate_provider(&c),
            Err(ConfigError::CloudNotPublicHttps),
            "{bad}"
        );
    }
    c.base_url = Url::parse("https://api.deepseek.com").unwrap();
    c.id = "bad id!".into();
    assert_eq!(validate_provider(&c), Err(ConfigError::BadId));
}

#[test]
fn openai_compatible_request_shape() {
    let p = Provider {
        id: "kimi".into(),
        kind: ProviderKind::OpenAiCompatible,
        base_url: Url::parse("https://api.moonshot.ai/v1/").unwrap(),
        enabled_for_agents: true,
        models: vec!["kimi-k2".into()],
    };
    let msgs = vec![ChatMessage {
        role: Role::User,
        content: "hi".into(),
    }];
    let r = p.build_request("kimi-k2", "sys", &msgs, 50, Some("k"));
    assert_eq!(r.url, "https://api.moonshot.ai/v1/chat/completions");
    let body: serde_json::Value = serde_json::from_slice(&r.body).unwrap();
    assert_eq!(body["messages"][0]["role"], "system");
    assert_eq!(
        p.parse_response(br#"{"choices":[{"message":{"content":"ok"}}]}"#)
            .as_deref(),
        Some("ok")
    );
}

#[test]
fn redaction_leaves_ordinary_text_alone() {
    let (out, n) = redact("ask- task-force sketch sk-short", &[]);
    assert_eq!(n, 0);
    assert_eq!(out, "ask- task-force sketch sk-short");
    let (out, n) = redact("ünïcode AKIAABCDEFGHIJKLMNOP end", &[]);
    assert_eq!(n, 1);
    assert_eq!(out, "ünïcode [REDACTED] end");
}
