use super::*;
use crate::chat::meter::Tokens;

fn stage(role: &str) -> Step {
    Step {
        role: role.into(),
        agent: "codex".into(),
        ..Default::default()
    }
}

fn reply(answer: &str) -> History {
    let mut h = History::default();
    h.caption.push_str("Codex");
    h.append_user("Confira".into(), None);
    h.append_reply(answer.into(), None, None);
    h.outcome = Some(Outcome::Completed);
    h
}

fn usage(input: u64) -> Total {
    Total {
        tokens: Some(Tokens {
            input,
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn call(caller: u64, member: usize, input: u64) -> Call {
    Call {
        caller,
        request: Request {
            member,
            task: "Confira".into(),
        },
        usage: usage(input),
    }
}

#[test]
fn a_review_gate_in_either_definition_is_binding() {
    let descr = stage("Pesquisa");
    let mut saved = Template {
        steps: vec![stage("Plano"), descr.clone()],
        ..Default::default()
    };
    let mut plan = Template {
        steps: vec![stage("Plano")],
        ..Default::default()
    };
    assert_eq!(origin(&saved, &descr), Some(1));
    assert!(allowed_in_plan(&plan, &descr));
    plan.steps.push(descr.clone());
    plan.steps[1].requires_verdict = true;
    assert!(!allowed_in_plan(&plan, &descr));
    assert_eq!(origin(&saved, &plan.steps[1]), None);
    saved.steps[1].after.push(0);
    assert_eq!(origin(&saved, &descr), None);
    saved.steps[1] = descr.clone();
    saved.steps.push(descr.clone());
    assert_eq!(origin(&saved, &descr), None);
}

#[test]
fn depth_cycle_and_fresh_question_after_return_are_rejected() {
    let mut chain = Chain::default();
    let ask = |member: usize| {
        reply(
            &serde_json::json!({
                "clodagy_delegate": {"member": member, "task": "Confira"}
            })
            .to_string(),
        )
    };
    assert!(chain.next(&ask(1)).is_err());
    assert!(matches!(chain.next(&ask(2)), Ok(Some(Transfer::Ask(_)))));
    chain.stack.push(call(10, 1, 6));
    assert!(chain.next(&ask(1)).is_err());
    assert!(matches!(chain.next(&ask(3)), Ok(Some(Transfer::Ask(_)))));
    chain.stack.push(call(20, 2, 5));
    assert!(chain.next(&ask(4)).is_err());
    assert!(matches!(
        chain.next(&reply("Concluído")),
        Ok(Some(Transfer::Return))
    ));
    chain.stack.pop();
    chain.returned = true;
    let mut h = ask(3);
    h.append_user("Resultado".into(), None);
    h.append_reply(ask(4).messages.pop().unwrap().text, None, None);
    assert!(chain.next(&h).is_err());
    h.messages.last_mut().unwrap().text = "Resultado final".into();
    assert!(matches!(chain.next(&h), Ok(Some(Transfer::Return))));
    chain.stack.pop();
    assert!(matches!(chain.next(&h), Ok(None)));
}

#[test]
fn intermediate_turns_must_be_complete_and_unchanged() {
    let chain = Chain {
        stack: vec![call(10, 1, 4)],
        ..Default::default()
    };
    assert!(chain.next(&reply("   ")).is_err());
    let mut changed = reply("Resposta");
    changed.append_user("Mensagem adicional".into(), None);
    changed.append_reply("Alteração".into(), None, None);
    assert!(chain.next(&changed).is_err());
    let plain = Consultations::default();
    assert!(
        plain
            .transition(
                0,
                &reply(r#"{"clodagy_delegate":{"member":2,"task":"Teste"}}"#)
            )
            .is_none()
    );
}

#[test]
fn suspended_callers_are_released_on_return_or_interruption() {
    let mut options = Consultations::default();
    options.chains.insert(
        0,
        Chain {
            stack: vec![call(10, 1, 4), call(20, 2, 9)],
            ..Default::default()
        },
    );
    assert!(options.waiting(10));
    assert!(options.waiting(20));
    assert!(!options.waiting(30));
    options.chains.get_mut(&0).unwrap().stack.pop();
    assert!(!options.waiting(20));
    assert!(options.waiting(10));
    options.finish(0);
    assert!(!options.waiting(10));
}

#[test]
fn returning_to_a_persistent_role_excludes_its_earlier_rounds() {
    let mut root = reply("Rodada anterior");
    root.append_user("Nova pergunta".into(), None);
    root.append_reply(
        r#"{"clodagy_delegate":{"member":2,"task":"Confira"}}"#.into(),
        None,
        None,
    );
    let mut chain = Chain {
        start: 2,
        ..Default::default()
    };
    assert!(matches!(chain.next(&root), Ok(Some(Transfer::Ask(_)))));
    chain.stack.push(call(10, 1, 6));
    assert!(matches!(
        chain.next(&reply("Retorno")),
        Ok(Some(Transfer::Return))
    ));
    chain.stack.pop();
    chain.returned = true;
    assert!(chain.next(&root).is_err());
    root.append_user("Resposta do apoio".into(), None);
    root.append_reply("Resposta final".into(), None, None);
    assert!(matches!(chain.next(&root), Ok(None)));
}

#[test]
fn usage_does_not_double_count_resumed_conversations() {
    let mut chain = Chain {
        stack: vec![call(10, 1, 4), call(20, 2, 9)],
        ..Default::default()
    };
    assert_eq!(chain.usage(usage(1)), usage(14));
    assert!(chain.usage(snapshot(None)).partial);
    chain.stack.pop();
    chain.finished.add(usage(1));
    assert_eq!(chain.usage(usage(12)), usage(17));
    chain.stack.pop();
    chain.finished.add(usage(12));
    assert_eq!(chain.usage(usage(6)), usage(19));
}
