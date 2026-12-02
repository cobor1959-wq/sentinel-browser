//! Try the Milestone 1 flow on a developer machine with a local Ollama model.
//!
//! ```sh
//! cargo build -p sentinel-research-agent
//! cargo run -p sentinel-permission-broker --example research_demo -- \
//!     --page page.txt --model llama3.2 --goal "Summarise this page"
//! ```
//!
//! The page comes from a text file instead of a browser tab, and the agent
//! runs as a plain child process instead of in its own VM, so this is a demo
//! of the broker, gateway and audit log only. It is NOT isolation. The audit
//! log is written to `./sentinel-demo-audit` and verified at the end.

#[cfg(unix)]
mod demo {
    use sentinel_agent_protocol::{AgentKind, DataClass};
    use sentinel_audit_log::{verify_dir, AuditLog};
    use sentinel_model_gateway::{GatewaySettings, ModelGateway, ReqwestTransport, SecretStore};
    use sentinel_permission_broker::{
        base_policy,
        runtime::{run_agent, DevProcessSandbox, Sandbox},
        Broker, PageError, PageSource, PageText, TaskSpec, TaskStatus,
    };
    use std::{path::PathBuf, sync::Arc};

    struct FilePage(String);

    impl PageSource for FilePage {
        async fn snapshot(&self, _tab: &str, _max: usize) -> Result<PageText, PageError> {
            Ok(PageText {
                title: "Demo page".into(),
                text: self.0.clone(),
            })
        }
    }

    /// No cloud keys: the demo runs Local Only.
    struct NoKeys;
    impl SecretStore for NoKeys {
        fn provider_key(&self, _: &str) -> Option<String> {
            None
        }
        fn known_secrets(&self) -> Vec<String> {
            Vec::new()
        }
    }

    fn arg(name: &str) -> Option<String> {
        let args: Vec<String> = std::env::args().collect();
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1).cloned())
    }

    #[tokio::main(flavor = "multi_thread")]
    pub async fn main() {
        let page = arg("--page").expect("--page <file> is required");
        let model = arg("--model").unwrap_or_else(|| "llama3.2".into());
        let goal = arg("--goal").unwrap_or_else(|| "Summarise this page".into());
        let text = std::fs::read_to_string(&page).expect("could not read the page file");

        let exe = std::env::current_exe().expect("own path");
        let agent_binary = exe
            .parent()
            .and_then(|p| p.parent())
            .map(|d| d.join("sentinel-research-agent"))
            .expect("target dir");
        assert!(
            agent_binary.exists(),
            "build the agent first: cargo build -p sentinel-research-agent"
        );

        // A demo-only checkpoint key. The app reads this from Keychain.
        let key = [0x5a_u8; 32];
        let audit_dir = PathBuf::from("sentinel-demo-audit");
        let audit = Arc::new(AuditLog::open(&audit_dir, &key).expect("audit log"));

        let mut settings = GatewaySettings::default(); // Local Only is on
        settings.providers[0].models = vec![model.clone()];
        settings.agent_model = Some(("ollama".into(), model));
        let transport = ReqwestTransport::new().expect("http client");
        let gateway = ModelGateway::new(settings, transport, NoKeys).expect("settings");

        let broker = Arc::new(Broker::new(audit.clone(), FilePage(text), gateway));
        let sandbox = DevProcessSandbox { agent_binary };
        let policy = base_policy(AgentKind::Research);
        let agent = broker
            .create_agent(
                AgentKind::Research,
                TaskSpec {
                    goal,
                    tab: "demo-tab".into(),
                    data_class_floor: DataClass::Public,
                },
                sandbox.describe(&policy),
            )
            .expect("create agent");

        let run_dir = std::env::temp_dir().join("sentinel-demo-run");
        let status = run_agent(broker, &agent, &sandbox, &run_dir).await;
        audit.seal().expect("seal audit log");

        match status {
            TaskStatus::Completed { summary } => println!("\n=== Summary ===\n{summary}\n"),
            other => println!("\nTask ended: {other:?}\n"),
        }
        match verify_dir(&audit_dir, &key) {
            Ok(r) => println!(
                "Audit log OK: {} records, {} signed checkpoints, in {}",
                r.records,
                r.checkpoints,
                audit_dir.display()
            ),
            Err(e) => println!("Audit log check FAILED: {e}"),
        }
    }
}

#[cfg(unix)]
fn main() {
    demo::main();
}

#[cfg(not(unix))]
fn main() {
    eprintln!("research_demo needs a Unix system (macOS or Linux).");
}
