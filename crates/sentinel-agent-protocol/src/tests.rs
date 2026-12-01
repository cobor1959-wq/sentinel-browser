use super::*;

fn token() -> CapabilityToken {
    CapabilityToken::from_hex("ab".repeat(32)).unwrap()
}

#[test]
fn round_trips_every_operation() {
    let ops = vec![
        Operation::Hello {
            agent: AgentKind::Research,
        },
        Operation::BrowserReadPageText {
            tab: TabHandle("t1".into()),
            max_chars: 1000,
        },
        Operation::ModelGenerate {
            system: "s".into(),
            messages: vec![ChatMessage {
                role: Role::User,
                content: "hi".into(),
            }],
            data_class: DataClass::Public,
            max_output_tokens: 100,
        },
        Operation::TaskComplete {
            summary: "done".into(),
        },
    ];
    for op in ops {
        let req = Request {
            v: PROTOCOL_VERSION,
            seq: 1,
            token: Some(token()),
            op,
        };
        let back = decode_request(&encode(&req)).unwrap();
        assert_eq!(back, req);
    }
}

#[test]
fn rejects_operations_that_do_not_exist() {
    // The handoff names these as operations that must never exist (6.2).
    for op in [
        "execute_shell",
        "read_arbitrary_path",
        "fetch_any_url",
        "invoke_tauri_command",
        "set_policy",
        "grant_permission",
        "network_request",
        "workspace_read_file",
    ] {
        let raw = format!(r#"{{"v":1,"seq":1,"op":{{"op":"{op}","command":"ls ~"}}}}"#);
        assert!(
            decode_request(raw.as_bytes()).is_err(),
            "{op} must not decode"
        );
    }
}

#[test]
fn rejects_unknown_fields_anywhere() {
    let extra_top = r#"{"v":1,"seq":1,"op":{"op":"hello","agent":"research"},"admin":true}"#;
    let extra_op = r#"{"v":1,"seq":1,"op":{"op":"hello","agent":"research","grant":"network"}}"#;
    let extra_msg = r#"{"v":1,"seq":1,"op":{"op":"model_generate","system":"","messages":[{"role":"user","content":"x","provider_key":"k"}],"data_class":"public","max_output_tokens":5}}"#;
    for raw in [extra_top, extra_op, extra_msg] {
        assert!(decode_request(raw.as_bytes()).is_err(), "{raw}");
    }
}

#[test]
fn rejects_unknown_agent_kinds_and_data_classes() {
    let coder = r#"{"v":1,"seq":1,"op":{"op":"hello","agent":"coding"}}"#;
    assert!(decode_request(coder.as_bytes()).is_err());
    let class = r#"{"v":1,"seq":1,"op":{"op":"model_generate","system":"","messages":[{"role":"user","content":"x"}],"data_class":"none","max_output_tokens":5}}"#;
    assert!(decode_request(class.as_bytes()).is_err());
}

#[test]
fn op_list_is_closed() {
    // If this fails, someone added an operation: that needs a security review
    // and a protocol version bump, not just a test update.
    assert_eq!(OpKind::ALL.len(), 4);
    assert_eq!(PROTOCOL_VERSION, 1);
}

#[test]
fn tokens_must_be_64_lowercase_hex() {
    assert!(CapabilityToken::from_hex("ab".repeat(32)).is_some());
    assert!(CapabilityToken::from_hex("AB".repeat(32)).is_none());
    assert!(CapabilityToken::from_hex("ab".repeat(31)).is_none());
    assert!(CapabilityToken::from_hex("zz".repeat(32)).is_none());
    assert_eq!(format!("{:?}", token()), "CapabilityToken(..)");
}

#[test]
fn enforces_size_limits() {
    let big = Operation::TaskComplete {
        summary: "x".repeat(MAX_SUMMARY_BYTES + 1),
    };
    assert!(big.check_limits().is_err());
    let snap = Operation::BrowserReadPageText {
        tab: TabHandle("t".into()),
        max_chars: (MAX_SNAPSHOT_CHARS + 1) as u32,
    };
    assert!(snap.check_limits().is_err());
    let empty = Operation::ModelGenerate {
        system: String::new(),
        messages: vec![],
        data_class: DataClass::Public,
        max_output_tokens: 10,
    };
    assert!(empty.check_limits().is_err());
}

#[test]
fn frames_refuse_oversized_lengths_before_reading() {
    let header = ((MAX_FRAME_BYTES + 1) as u32).to_be_bytes();
    let mut input: &[u8] = &header;
    assert!(matches!(
        read_frame(&mut input),
        Err(FrameError::TooLarge(_))
    ));

    let mut buf = Vec::new();
    write_frame(&mut buf, b"{}").unwrap();
    let mut input: &[u8] = &buf;
    assert_eq!(read_frame(&mut input).unwrap(), b"{}");
    assert!(matches!(read_frame(&mut input), Err(FrameError::Closed)));
}

#[test]
fn data_classes_are_ordered() {
    assert!(DataClass::Public < DataClass::Personal);
    assert!(DataClass::Personal < DataClass::Sensitive);
    assert!(DataClass::Sensitive < DataClass::Secrets);
}

#[test]
fn responses_round_trip() {
    let replies = vec![
        Outcome::Ok {
            reply: Reply::Welcome {
                task: TaskBrief {
                    goal: "g".into(),
                    tab: TabHandle("t".into()),
                },
                grants: vec![Grant {
                    op: OpKind::TaskComplete,
                    token: token(),
                    uses: Some(1),
                }],
            },
        },
        Outcome::Ok {
            reply: Reply::PageSnapshot {
                title: "t".into(),
                text: "x".into(),
                truncated: false,
                untrusted: true,
            },
        },
        Outcome::Ok {
            reply: Reply::ModelOutput {
                text: "s".into(),
                route: ModelRoute::Local,
            },
        },
        Outcome::Ok { reply: Reply::Done },
        Outcome::Denied {
            denial: Denial {
                code: DenialCode::BadToken,
            },
        },
    ];
    for outcome in replies {
        let r = Response {
            v: PROTOCOL_VERSION,
            seq: 3,
            outcome,
        };
        assert_eq!(decode_response(&encode(&r)).unwrap(), r);
    }
}
