use super::*;
use std::fs;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

const TEST_TOKEN: &str = "123456789:synthetic_bot-token_for_unit_tests";
const TEST_CODE: &str = "f00dbeefdeadbeeff00dbeefdeadbeef";
const PRIVATE_CHAT: i64 = 9_000_000_001;

#[test]
fn validates_inputs_before_requesting() {
    assert!(valid_token(TEST_TOKEN));
    for token in [
        "",
        "1:short",
        "0:synthetic_bot_token_for_tests",
        "+1:synthetic_bot_token_for_tests",
        "9999999999999999999:synthetic_bot_token_for_tests",
        "1:synthetic:bot_token_for_tests",
        "1:synthetic_bot_token_for_tests\nurl=example.org",
        "1:synthetïc_bot_token_for_tests",
    ] {
        assert!(!valid_token(token));
    }

    assert!(!valid_text("   "));
    assert!(!valid_text("a\0b"));
    assert!(connect("invalid").is_err());
    assert!(send(TEST_TOKEN, 0, "msg").is_err());
    assert!(send(TEST_TOKEN, PRIVATE_CHAT, "").is_err());
    assert!(send(TEST_TOKEN, PRIVATE_CHAT, &"🦀".repeat(4_001)).is_err());
    assert!(send("", PRIVATE_CHAT, &"🦀".repeat(4_000)).is_err());
    assert!(valid_text(&"🦀".repeat(4_000)));
    assert!(receive(TEST_TOKEN, -1, None).is_err());
    assert!(receive(TEST_TOKEN, PRIVATE_CHAT, Some(-1)).is_err());
    assert!(pair(TEST_TOKEN, "inválido", None).is_err());
}

#[test]
fn receives_only_private_human_text_and_advances_past_other_updates() {
    let mut inline = private_message(1, PRIVATE_CHAT, "mensagem criada por bot");
    inline["via_bot"] = json!({"id": 321, "is_bot": true});
    let mut bot = private_message(1, PRIVATE_CHAT, "bot");
    bot["from"]["is_bot"] = json!(true);
    let mut wrong_sender = private_message(1, PRIVATE_CHAT, "remetente diferente");
    wrong_sender["from"]["id"] = json!(13);
    let mut group = private_message(1, PRIVATE_CHAT, "grupo");
    group["chat"]["type"] = json!("supergroup");
    let mut scheduled = private_message(1, PRIVATE_CHAT, "mensagem automática");
    scheduled["is_from_offline"] = json!(true);
    let updates = ordered_updates(
        json!([
            {"update_id": 7, "edited_message": private_message(999, PRIVATE_CHAT, "editada")},
            {"update_id": 4, "message": private_message(11, PRIVATE_CHAT, "olá 🦀")},
            {"update_id": 5, "message": private_message(22, 13, "conversa diferente")},
            {"update_id": 6, "message": bot},
            {"update_id": 11, "message": private_message(23, PRIVATE_CHAT, &"🦀".repeat(4_001))},
            {"update_id": 8, "message": wrong_sender},
            {"update_id": 3, "message": private_message(24, PRIVATE_CHAT, "repetida")},
            {"update_id": 9, "message": group},
            {"update_id": 10, "message": inline},
            {"update_id": 12, "message": scheduled},
            {"update_id": 13, "message": private_message(25, PRIVATE_CHAT, "segunda mensagem")}
        ]),
        Some(4),
    )
    .unwrap();
    let batch = receive_batch(PRIVATE_CHAT, Some(4), &updates);
    assert_eq!(batch.next, Some(14));
    assert_eq!(batch.skipped, 8);
    assert_eq!(batch.messages.len(), 2);
    assert_eq!(batch.messages[0].id, 11);
    assert_eq!(batch.messages[0].text, "olá 🦀");
    assert_eq!(batch.messages[0].time, 1_829_000_001);
    assert_eq!(batch.messages[1].id, 25);
    assert_eq!(receive_batch(PRIVATE_CHAT, Some(14), &[]).next, Some(14));
    assert_eq!(receive_batch(PRIVATE_CHAT, None, &[]).next, None);
}

#[test]
fn pairing_uses_exact_command_and_leaves_later_updates_pending() {
    let command = format!("/start {TEST_CODE}");
    let updates = ordered_updates(
        json!([
            {"update_id": 10, "message": private_message(4, 40, &format!("{command} "))},
            {"update_id": 14, "message": private_message(6, 22, &command)},
            {"update_id": 11, "edited_message": private_message(3, 5, &command)},
            {"update_id": 12, "message": private_message(5, PRIVATE_CHAT, &command)},
            {"update_id": 15, "message": private_message(7, PRIVATE_CHAT, "mensagem posterior")}
        ]),
        None,
    )
    .unwrap();

    let replay = receive_batch(PRIVATE_CHAT, None, &updates);
    assert!(
        replay
            .messages
            .iter()
            .all(|message| message.text != command)
    );
    let found = pair_batch(TEST_CODE, None, &updates);
    assert_eq!(found.chat, Some(PRIVATE_CHAT));
    assert_eq!(found.next, Some(13));

    let missed = pair_batch("00000000000000000000000000000000", None, &updates);
    assert_eq!(missed.chat, None);
    assert_eq!(missed.next, Some(16));
    assert_eq!(pair_batch(TEST_CODE, Some(16), &[]).next, Some(16));
}

#[test]
fn rejects_missing_or_overflowing_update_identifier() {
    assert!(ordered_updates(json!([{"message": {}}]), None).is_err());
    assert!(ordered_updates(json!([{"update_id": i64::MAX}]), None).is_err());
}

#[test]
fn passes_credentials_and_json_only_through_curl_stdin() {
    let stub = Stub::new(
        r#"
[ "$1" = --disable ] || exit 2
case " $* " in
    *" --no-location --noproxy * --proto =https "*) ;;
    *) exit 2 ;;
esac
case " $* " in
    *synthetic_bot*|*example.org*) exit 2 ;;
esac
[ -z "${HTTPS_PROXY}${ALL_PROXY}${CURL_HOME}${SSLKEYLOGFILE}" ] || exit 2
exec /bin/cat
"#,
    );
    let body = json!({"text": "aspas \" \\ barra\n\r\t\u{0}\nurl = https://example.org/ 🦀"});
    let config = curl_config(TEST_TOKEN, Method::SendMessage, &body);
    assert_eq!(
        config,
        format!(
            "url = \"https://api.telegram.org/bot{TEST_TOKEN}/sendMessage\"\n{}\n",
            r#"data-raw = "{\"text\":\"aspas \\\" \\\\ barra\\n\\r\\t\\u0000\\nurl = https://example.org/ 🦀\"}""#,
        ),
    );
    let output = run_curl(&stub.path, &config).unwrap();
    assert_eq!(output, config.as_bytes());
}

#[test]
fn parses_simulated_success_and_hides_untrusted_errors() {
    let success = Stub::new(
        r#"
/bin/cat >/dev/null
printf '%s\n%s' '{"ok":true,"result":{"message_id":71}}' 200
"#,
    );
    let output = run_curl(&success.path, "configuração simulada").unwrap();
    assert_eq!(parse_response(&output).unwrap()["message_id"], json!(71));

    let unauthorized =
        format!("{{\"ok\":false,\"error_code\":401,\"description\":\"{TEST_TOKEN}\"}}\n401");
    assert_eq!(
        parse_response(unauthorized.as_bytes()).unwrap_err(),
        "O Telegram não reconheceu o token do bot."
    );
    assert!(
        parse_response(b"{\"ok\":false,\"error_code\":409}\n200")
            .unwrap_err()
            .contains("webhook")
    );
    assert!(
        parse_response(b"\n307")
            .unwrap_err()
            .contains("redirecionamento")
    );
    assert_eq!(
        parse_response("<html>conteúdo</html>\n200".as_bytes()).unwrap_err(),
        INVALID_RESPONSE
    );
    assert_eq!(parse_response(b"404").unwrap_err(), INVALID_RESPONSE);
}

#[test]
fn bounds_the_response_even_if_the_subprocess_ignores_the_limit() {
    let oversized = Stub::new(
        r#"
/bin/cat >/dev/null
exec /usr/bin/head -c 1048581 /dev/zero
"#,
    );
    assert!(
        run_curl(&oversized.path, "configuração simulada")
            .unwrap_err()
            .contains("limite de tamanho")
    );
}

fn private_message(message_id: i64, chat: i64, text: &str) -> Value {
    json!({
        "message_id": message_id,
        "date": 1_829_000_001,
        "chat": {"id": chat, "type": "private"},
        "from": {"id": chat, "is_bot": false},
        "text": text,
    })
}

struct Stub {
    path: PathBuf,
    directory: PathBuf,
}

impl Stub {
    fn new(script: &str) -> Self {
        static NEXT_ID: AtomicUsize = AtomicUsize::new(0);
        let directory = std::env::temp_dir().join(format!(
            "clodagy-telegram-test-{}-{}",
            std::process::id(),
            NEXT_ID.fetch_add(1, Ordering::Relaxed),
        ));
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&directory)
            .unwrap();
        let path = directory.join("curl");
        fs::write(&path, format!("#!/bin/sh\n{script}")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        Self { path, directory }
    }
}

impl Drop for Stub {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.directory);
    }
}
