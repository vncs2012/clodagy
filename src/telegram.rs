use serde::Deserialize;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use subtle::ConstantTimeEq;

const CURL: &str = "/usr/bin/curl";
const MAX_TEXT_CHARS: usize = 4_000;
const MAX_RESPONSE_BYTES: u64 = 1024 * 1024;
const UPDATE_LIMIT: usize = 20;
const INVALID_RESPONSE: &str = "O Telegram retornou uma resposta inválida.";

pub(crate) struct Bot {
    pub id: i64,
    pub username: String,
}

pub(crate) struct Batch {
    pub next: Option<i64>,
    pub messages: Vec<Incoming>,
    pub skipped: usize,
}

pub(crate) struct Incoming {
    pub id: i64,
    pub text: String,
    pub time: i64,
}

pub(crate) struct Pairing {
    pub chat: Option<i64>,
    pub next: Option<i64>,
}

pub(crate) fn valid_token(token: &str) -> bool {
    let Some((id, secret)) = token.split_once(':') else {
        return false;
    };
    (1..=19).contains(&id.len())
        && id.bytes().all(|byte| byte.is_ascii_digit())
        && id.parse::<i64>().is_ok_and(|id| id > 0)
        && (20..=128).contains(&secret.len())
        && secret
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}

pub(crate) fn connect(token: &str) -> Result<Bot, String> {
    let bot = request(token, Method::GetMe, &json!({}))?;
    let id = positive_integer(&bot["id"]);
    let username = bot["username"].as_str().filter(|username| {
        (1..=32).contains(&username.len())
            && username
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    });
    match (id, username, bot["is_bot"].as_bool()) {
        (Some(id), Some(username), Some(true)) => Ok(Bot {
            id,
            username: username.to_owned(),
        }),
        _ => Err("O Telegram não confirmou a identidade e o nome de usuário do bot.".into()),
    }
}

pub(crate) fn send(token: &str, chat: i64, text: &str) -> Result<i64, String> {
    validate_chat(chat)?;
    if !valid_text(text) {
        return Err("A mensagem do Telegram deve ter de 1 a 4.000 caracteres.".into());
    }

    let body = json!({
        "chat_id": chat,
        "text": text,
        "link_preview_options": {"is_disabled": true},
    });
    let message = request(token, Method::SendMessage, &body)?;
    if message["chat"]["id"].as_i64() == Some(chat)
        && message["chat"]["type"].as_str() == Some("private")
        && let Some(id) = positive_integer(&message["message_id"])
    {
        return Ok(id);
    }
    Err("O Telegram não confirmou o envio na conversa privada vinculada.".into())
}

pub(crate) fn receive(token: &str, chat: i64, offset: Option<i64>) -> Result<Batch, String> {
    validate_chat(chat)?;
    let updates = get_updates(token, offset)?;
    Ok(receive_batch(chat, offset, &updates))
}

pub(crate) fn pair(token: &str, code: &str, offset: Option<i64>) -> Result<Pairing, String> {
    if code.len() != 32 || !code.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("O código de vínculo do Telegram é inválido.".into());
    }
    let updates = get_updates(token, offset)?;
    Ok(pair_batch(code, offset, &updates))
}

#[derive(Deserialize)]
struct Update {
    update_id: i64,
    #[serde(default)]
    message: Value,
}

fn get_updates(token: &str, offset: Option<i64>) -> Result<Vec<Update>, String> {
    let mut body = json!({"limit": UPDATE_LIMIT, "timeout": 5});
    if let Some(offset) = offset {
        if offset <= 0 {
            return Err("A posição de leitura do Telegram é inválida.".into());
        }
        body["offset"] = json!(offset);
    }
    // Omit allowed_updates so polling preserves the bot's existing setting.
    let result = request(token, Method::GetUpdates, &body)?;
    ordered_updates(result, offset)
}

fn ordered_updates(result: Value, offset: Option<i64>) -> Result<Vec<Update>, String> {
    let mut updates: Vec<Update> =
        serde_json::from_value(result).map_err(|_| INVALID_RESPONSE.to_string())?;
    if updates.len() > UPDATE_LIMIT
        || updates
            .iter()
            .any(|update| !(1..i64::MAX).contains(&update.update_id))
    {
        return Err(INVALID_RESPONSE.into());
    }
    if let Some(offset) = offset {
        updates.retain(|update| update.update_id >= offset);
    }
    updates.sort_by_key(|update| update.update_id);
    updates.dedup_by_key(|update| update.update_id);
    Ok(updates)
}

fn receive_batch(chat: i64, offset: Option<i64>, updates: &[Update]) -> Batch {
    let messages: Vec<_> = updates
        .iter()
        .filter_map(|update| {
            let message = &update.message;
            let (source, text) = private_text(message)?;
            if source != chat
                || !valid_text(text)
                || text.strip_prefix("/start ").is_some_and(|code| {
                    code.len() == 32 && code.bytes().all(|b| b.is_ascii_hexdigit())
                })
            {
                return None;
            }
            Some(Incoming {
                id: positive_integer(&message["message_id"])?,
                time: positive_integer(&message["date"])?,
                text: text.to_owned(),
            })
        })
        .collect();
    Batch {
        next: updates.last().map(|update| update.update_id + 1).or(offset),
        skipped: updates.len() - messages.len(),
        messages,
    }
}

fn pair_batch(code: &str, offset: Option<i64>, updates: &[Update]) -> Pairing {
    let command = format!("/start {code}");
    let mut next = offset;
    for update in updates {
        next = Some(update.update_id + 1);
        if let Some((chat, text)) = private_text(&update.message)
            && bool::from(text.as_bytes().ct_eq(command.as_bytes()))
        {
            return Pairing {
                chat: Some(chat),
                next,
            };
        }
    }
    Pairing { chat: None, next }
}

fn private_text(message: &Value) -> Option<(i64, &str)> {
    let chat = positive_integer(&message["chat"]["id"])?;
    if message["chat"]["type"].as_str() != Some("private")
        || message["from"]["id"].as_i64() != Some(chat)
        || message["from"]["is_bot"].as_bool() != Some(false)
        || !message["sender_chat"].is_null()
        || !message["via_bot"].is_null()
        || !message["sender_business_bot"].is_null()
        || message["is_automatic_forward"].as_bool() == Some(true)
        || message["is_from_offline"].as_bool() == Some(true)
    {
        return None;
    }
    Some((chat, message["text"].as_str()?))
}

fn positive_integer(value: &Value) -> Option<i64> {
    value.as_i64().filter(|&id| id > 0)
}

fn validate_chat(chat: i64) -> Result<(), String> {
    if chat <= 0 {
        return Err("O identificador da conversa privada do Telegram é inválido.".into());
    }
    Ok(())
}

fn valid_text(text: &str) -> bool {
    !text.trim().is_empty()
        && text.chars().take(MAX_TEXT_CHARS + 1).count() <= MAX_TEXT_CHARS
        && !text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
}

enum Method {
    GetMe,
    SendMessage,
    GetUpdates,
}

impl Method {
    fn name(&self) -> &'static str {
        match self {
            Self::GetMe => "getMe",
            Self::SendMessage => "sendMessage",
            Self::GetUpdates => "getUpdates",
        }
    }
}

fn request(token: &str, method: Method, body: &Value) -> Result<Value, String> {
    if !valid_token(token) {
        return Err("O token do bot do Telegram tem um formato inválido.".into());
    }
    let config = curl_config(token, method, body);
    parse_response(&run_curl(Path::new(CURL), &config)?)
}

fn curl_config(token: &str, method: Method, body: &Value) -> String {
    // JSON escapes line breaks and control characters. Escape its quotes and
    // backslashes once more for the quoted value in curl's configuration.
    let data = body.to_string().replace('\\', "\\\\").replace('"', "\\\"");
    format!(
        "url = \"https://api.telegram.org/bot{token}/{}\"\ndata-raw = \"{data}\"\n",
        method.name(),
    )
}

fn run_curl(executable: &Path, config: &str) -> Result<Vec<u8>, String> {
    let response_limit = MAX_RESPONSE_BYTES.to_string();
    let mut child = Command::new(executable)
        // curl requires this as the first argument to ignore startup config.
        .args([
            "--disable",
            "--silent",
            "--globoff",
            "--no-location",
            "--noproxy",
            "*",
            "--proto",
            "=https",
            "--connect-timeout",
            "5",
            "--max-time",
            "15",
            "--max-filesize",
            &response_limit,
            "--header",
            "Content-Type: application/json",
            "--write-out",
            "\n%{http_code}",
            "--config",
            "-",
        ])
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Não foi possível iniciar o curl do sistema para acessar o Telegram.")?;

    let written = child
        .stdin
        .take()
        .expect("curl stdin is piped")
        .write_all(config.as_bytes());
    let mut output = Vec::new();
    let read = child
        .stdout
        .take()
        .expect("curl stdout is piped")
        .take(MAX_RESPONSE_BYTES + 5)
        .read_to_end(&mut output);

    // The last four bytes are curl's newline and three-digit HTTP status.
    let oversized = output.len() as u64 > MAX_RESPONSE_BYTES + 4;
    if oversized || read.is_err() {
        let _ = child.kill();
    }
    let status = child
        .wait()
        .map_err(|_| "Não foi possível concluir a comunicação com o Telegram.")?;
    if oversized || status.code() == Some(63) {
        return Err("A resposta do Telegram excedeu o limite de tamanho.".into());
    }
    if written.is_err() || read.is_err() {
        return Err("A comunicação com o Telegram foi interrompida.".into());
    }
    match status.code() {
        Some(0) => Ok(output),
        Some(28) => Err("O Telegram não respondeu dentro do tempo limite.".into()),
        Some(35 | 51 | 58 | 60 | 77 | 83 | 90 | 91) => {
            Err("Não foi possível verificar a conexão segura com o Telegram.".into())
        }
        _ => Err("Não foi possível concluir a comunicação com o Telegram.".into()),
    }
}

fn parse_response(output: &[u8]) -> Result<Value, String> {
    let mut parts = output.rsplitn(2, |&byte| byte == b'\n');
    let status = parts
        .next()
        .and_then(|status| std::str::from_utf8(status).ok())
        .filter(|status| status.len() == 3 && status.bytes().all(|byte| byte.is_ascii_digit()))
        .and_then(|status| status.parse::<i64>().ok())
        .ok_or_else(|| INVALID_RESPONSE.to_string())?;
    let body = parts.next().ok_or_else(|| INVALID_RESPONSE.to_string())?;
    if !(200..300).contains(&status) {
        return Err(api_error(status));
    }
    let mut response: Value =
        serde_json::from_slice(body).map_err(|_| INVALID_RESPONSE.to_string())?;
    match response["ok"].as_bool() {
        Some(true) if !response["result"].is_null() => Ok(response["result"].take()),
        Some(false) => Err(api_error(response["error_code"].as_i64().unwrap_or(0))),
        _ => Err(INVALID_RESPONSE.into()),
    }
}

fn api_error(status: i64) -> String {
    match status {
        300..=399 => "O Telegram respondeu com um redirecionamento inesperado.",
        400 => "O Telegram recusou os dados da solicitação.",
        401 | 404 => "O Telegram não reconheceu o token do bot.",
        403 => "O Telegram recusou o acesso. Verifique se o bot foi bloqueado na conversa.",
        409 => "O bot já recebe atualizações por webhook ou por outro aplicativo.",
        429 => "O Telegram limitou as solicitações. Aguarde antes de tentar de novo.",
        500..=599 => "O Telegram está temporariamente indisponível.",
        _ => "O Telegram recusou a solicitação.",
    }
    .into()
}

#[cfg(test)]
mod tests;
