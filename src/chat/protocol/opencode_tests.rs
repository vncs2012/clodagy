use super::*;

fn exchange() -> Exchange {
    let mut ex =
        Exchange::new(Rpc::Acp, Path::new("/task"), "histórico e instrução".into()).unwrap();
    ex.session_acp = Some(SessionAcp::OpenCode);
    ex.resume = Some(Resume {
        id: "sessao-salva".into(),
        prompt: "só a instrução atual".into(),
    });
    ex
}
fn response(id: u64, value: Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"result":value})
}
fn initialize(ex: &mut Exchange, load: bool) -> Step {
    ex.receive(response(
        1,
        json!({"protocolVersion":1,"agentCapabilities":{"loadSession":load}}),
    ))
    .unwrap()
}
#[test]
fn mismatched_version_missing_capabilities_and_early_session_are_rejected() {
    for frame in [
        response(1, json!({"protocolVersion":2,"agentCapabilities":{}})),
        response(1, json!({"protocolVersion":1})),
        response(2, json!({"sessionId":"sessao-salva"})),
        json!({"id":1,"result":{"protocolVersion":1,"agentCapabilities":{}}}),
    ] {
        let mut ex = exchange();
        assert!(ex.receive(frame).is_err());
        assert!(!ex.ready());
        assert!(ex.prompt("teste".into()).is_err());
    }
}
#[test]
fn load_uses_native_session_current_instruction_only_and_ignores_replay() {
    let mut ex = exchange();
    let open = initialize(&mut ex, true);
    assert_eq!(open.frames[0]["method"], "session/load");
    assert_eq!(
        open.frames[0]["params"],
        json!({"cwd":"/task","sessionId":"sessao-salva","mcpServers":[]})
    );
    let replay = json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"sessao-salva","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"replay"}}}});
    assert!(ex.receive(replay).unwrap().events.is_empty());
    let ready = ex.receive(response(2, json!({}))).unwrap();
    assert!(matches!(&ready.events[..], [Event::Session{resumed:true,id}] if id=="sessao-salva"));
    assert_eq!(
        ready.frames[0]["params"]["prompt"][0]["text"],
        "só a instrução atual"
    );
    let frames = ex.cancel_frames();
    assert_eq!(
        frames[0],
        json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":"sessao-salva"}})
    );
}
#[test]
fn load_unavailable_falls_back_only_before_the_turn() {
    for offered in [true, false] {
        let mut ex = exchange();
        let mut open = initialize(&mut ex, offered);
        if offered {
            open=ex.receive(json!({"jsonrpc":"2.0","id":2,"error":{"code":-32002,"message":"Resource not found"}})).unwrap();
        }
        assert!(matches!(&open.events[..], [Event::ResumeUnavailable]));
        assert_eq!(open.frames[0]["method"], "session/new");
        let ready = ex
            .receive(response(2, json!({"sessionId":"nova"})))
            .unwrap();
        assert_eq!(
            ready.frames[0]["params"]["prompt"][0]["text"],
            "histórico e instrução"
        );
        assert_eq!(
            ready
                .events
                .iter()
                .any(|e| matches!(e, Event::Session { .. })),
            offered
        );
    }
}
#[test]
fn auth_and_unexpected_load_errors_do_not_create_another_session() {
    for code in [-32000, -32603] {
        let mut ex = exchange();
        initialize(&mut ex, true);
        let step = ex
            .receive(json!({"jsonrpc":"2.0","id":2,"error":{"code":code,"message":"Failed"}}))
            .unwrap();
        assert!(step.frames.is_empty() && step.stop);
        assert!(
            matches!(&step.events[..],[Event::Failure{message,..}] if code != -32000 || message.contains("opencode auth login"))
        );
    }
}

#[test]
fn config_model_ack_must_match_before_sending_slash_command() {
    let config = |current: &str| json!([{"id":"profile-model","category":"model","type":"select","currentValue":current,"options":[{"group":"provider","name":"Provider","options":[{"value":"a","name":"Alpha"},{"value":"b","name":"Beta"}]}]}]);
    for confirmed in ["a", "b"] {
        let mut ex = exchange();
        ex.resume = None;
        ex.first_skill = Some(Skill::claude("qualidade", ""));
        ex.first_model = Some("b".into());
        initialize(&mut ex, true);
        let opened = ex
            .receive(response(
                2,
                json!({"sessionId":"s","configOptions":config("a")}),
            ))
            .unwrap();
        assert_eq!(opened.frames.len(), 1);
        assert_eq!(opened.frames[0]["method"], "session/set_config_option");
        assert_eq!(
            opened.frames[0]["params"],
            json!({"sessionId":"s","configId":"profile-model","value":"b"})
        );
        let ack=ex.receive(json!({"jsonrpc":"2.0","id":"set-model","result":{"configOptions":config(confirmed)}})).unwrap();
        if confirmed == "b" {
            assert_eq!(
                ack.frames[0]["params"]["prompt"][0]["text"],
                "/qualidade histórico e instrução"
            );
        } else {
            assert!(ack.stop && ack.frames.is_empty());
        }
    }
}

#[test]
fn early_commands_are_bound_to_the_confirmed_session() {
    for session in ["sessao-salva", "estranha"] {
        let mut ex = exchange();
        initialize(&mut ex, true);
        let early=ex.receive(json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":session,"update":{"sessionUpdate":"available_commands_update","availableCommands":[{"name":"compact","description":"Compactar"}]}}})).unwrap();
        assert!(early.events.is_empty());
        let opened = ex.receive(response(2, json!({}))).unwrap();
        assert_eq!(
            opened.events.iter().any(
                |e| matches!(e, Event::Skills(list) if list.len()==1 && list[0].name=="compact")
            ),
            session == "sessao-salva"
        );
    }
}

#[test]
fn opencode_session_service_fallback_happens_before_any_prompt() {
    let mut ex = exchange();
    initialize(&mut ex, true);
    let step=ex.receive(json!({"jsonrpc":"2.0","id":2,"error":{"code":-32603,"message":"Internal error: OpenCode service failure","data":{"service":"session"}}})).unwrap();
    assert!(matches!(&step.events[..], [Event::ResumeUnavailable]));
    assert_eq!(step.frames.len(), 1);
    assert_eq!(step.frames[0]["method"], "session/new");
}

#[test]
fn grok_setup_notification_and_login_do_not_send_prompt() {
    let mut ex = exchange();
    ex.session_acp = Some(SessionAcp::Grok);
    ex.resume = None;
    assert_eq!(initialize(&mut ex, true).frames[0]["method"], "session/new");
    let update = ex
        .receive(json!({"jsonrpc":"2.0","method":"_x.ai/session/setup","params":{"phase":"auth"}}))
        .unwrap();
    assert!(update.frames.is_empty());
    let failure = ex.receive(json!({"jsonrpc":"2.0","id":2,"error":{"code":-32000,"message":"Authentication required"}})).unwrap();
    assert!(failure.stop && failure.frames.is_empty());
    assert!(
        matches!(&failure.events[..], [Event::Failure{message,..}] if message.contains("grok login"))
    );
}
