//! API 키나 직접 입력한 주소로 연결하는 방식.

use super::{truncate, Provider};
use serde_json::{json, Value};
use std::net::IpAddr;
use std::time::Duration;

/// 추론 모델은 생각하는 데 쓴 토큰도 한도에 들어가므로 답변 길이보다 넉넉하게 둔다.
const MAX_TOKENS: u32 = 8000;

pub struct Call<'a> {
    pub provider: &'a Provider,
    pub base_url: &'a str,
    pub key: Option<&'a str>,
    pub model: &'a str,
    pub temperature: f32,
    pub max_tokens: u32,
    pub timeout: Duration,
}

pub async fn chat(call: Call<'_>, system: &str, user: &str) -> Result<String, String> {
    let anthropic = call.provider.id == "anthropic";
    let path = if anthropic { "messages" } else { "chat/completions" };
    let client = reqwest::Client::builder()
        .timeout(call.timeout)
        // 키가 든 헤더가 다른 주소로 따라가지 않게 한다.
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| e.to_string())?;
    let mut request = client
        .post(format!("{}/{path}", call.base_url))
        .json(&body(&call, system, user));
    if anthropic {
        request = request.header("anthropic-version", "2023-06-01");
    }
    if let Some(key) = call.key {
        request = if anthropic { request.header("x-api-key", key) } else { request.bearer_auth(key) };
    }

    let resp = request.send().await.map_err(|e| {
        if e.is_timeout() {
            msg!("AI가 제한 시간 안에 답하지 않았습니다.", "The AI did not answer in time.")
        } else {
            msg!("AI 요청 실패: {e}", "AI request failed: {e}")
        }
    })?;
    let status = resp.status();
    let text = resp.text().await.map_err(|e| e.to_string())?;
    if !status.is_success() {
        return Err(msg!("AI 오류 {status}: {}", "AI error {status}: {}", truncate(&text, 300)));
    }
    let value: Value = serde_json::from_str(&text).map_err(|e| msg!("응답 파싱 실패: {e}", "Could not read the response: {e}"))?;
    if anthropic { anthropic_text(&value) } else { openai_text(&value) }
}

fn body(call: &Call, system: &str, user: &str) -> Value {
    let chat = json!([
        { "role": "system", "content": system },
        { "role": "user", "content": user }
    ]);
    match call.provider.id {
        "anthropic" => json!({
            "model": call.model,
            "max_tokens": MAX_TOKENS,
            "system": system,
            "messages": [{ "role": "user", "content": user }]
        }),
        // 추론 모델은 max_tokens와 temperature를 거부할 수 있다.
        "openai" | "xai" => json!({
            "model": call.model,
            "max_completion_tokens": MAX_TOKENS,
            "messages": chat
        }),
        _ => json!({
            "model": call.model,
            "temperature": call.temperature,
            "max_tokens": call.max_tokens,
            "messages": chat
        }),
    }
}

fn non_empty(s: Option<&str>) -> Option<String> {
    s.filter(|s| !s.trim().is_empty()).map(str::to_string)
}

fn openai_text(value: &Value) -> Result<String, String> {
    let msg = &value["choices"][0]["message"];
    non_empty(msg["content"].as_str())
        .or_else(|| non_empty(msg["reasoning_content"].as_str()))
        .ok_or_else(|| msg!("AI가 빈 응답을 반환했습니다.", "The AI returned an empty response."))
}

fn anthropic_text(value: &Value) -> Result<String, String> {
    if value["stop_reason"] == "refusal" {
        return Err(msg!("AI가 이 항목에 대한 답변을 거절했습니다.", "The AI declined to answer about this item."));
    }
    let text: String = value["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|b| b["type"] == "text")
        .filter_map(|b| b["text"].as_str())
        .collect();
    non_empty(Some(&text)).ok_or_else(|| msg!("AI가 빈 응답을 반환했습니다.", "The AI returned an empty response."))
}

/// 입력한 주소를 `.../v1` 꼴로 다듬는다. 전체 경로를 붙여 넣어도 받아 준다.
pub fn clean_base_url(input: &str) -> Result<String, String> {
    let trimmed = input.trim().trim_end_matches('/');
    let base = trimmed
        .strip_suffix("/chat/completions")
        .unwrap_or(trimmed)
        .trim_end_matches('/');
    let url = reqwest::Url::parse(base).map_err(|_| {
        msg!("주소 형식이 올바르지 않습니다. 예: http://localhost:11434/v1", "The address is not valid. Example: http://localhost:11434/v1")
    })?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(msg!("주소는 http:// 또는 https://로 시작해야 합니다.", "The address must start with http:// or https://."));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(msg!("주소에 계정 정보를 넣지 말고 API 키 칸을 사용하세요.", "Do not put sign-in details in the address. Use the API key field."));
    }
    Ok(base.to_string())
}

/// 암호화하지 않는 http로 키를 보내도 되는 곳은 이 PC와 사설망뿐이다.
pub fn key_may_be_sent(base: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(base) else { return false };
    if url.scheme() == "https" {
        return true;
    }
    let host = url.host_str().unwrap_or_default().trim_matches(['[', ']']);
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        Ok(IpAddr::V6(ip)) => ip.is_loopback() || ip.is_unique_local(),
        Err(_) => host == "localhost" || host.ends_with(".localhost") || host.ends_with(".local"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn base_url_is_cleaned_and_checked() {
        let ok = |s: &str| clean_base_url(s).unwrap();
        assert_eq!(ok(" http://localhost:11434/v1/ "), "http://localhost:11434/v1");
        assert_eq!(ok("https://a.com/v1/chat/completions"), "https://a.com/v1");
        for bad in ["", "localhost:11434", "file:///etc/passwd", "https://u:p@a.com/v1"] {
            assert!(clean_base_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn keys_do_not_travel_over_public_http() {
        for ok in ["https://a.com/v1", "http://localhost:1/v1", "http://192.168.0.5/v1", "http://[::1]:8/v1"] {
            assert!(key_may_be_sent(ok), "{ok}");
        }
        for bad in ["http://a.com/v1", "http://8.8.8.8/v1", "http://localhost.a.com/v1"] {
            assert!(!key_may_be_sent(bad), "{bad}");
        }
    }

    /// 요청 하나를 받아 정해진 답을 주고, 받은 요청을 돌려준다.
    fn serve(reply: &'static str) -> (String, std::thread::JoinHandle<String>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        let handle = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut got = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                let n = s.read(&mut buf).unwrap();
                got.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&got).to_string();
                let Some((head, body)) = text.split_once("\r\n\r\n") else { continue };
                let len: usize = head
                    .lines()
                    .find_map(|l| l.to_lowercase().strip_prefix("content-length: ").map(|v| v.parse().unwrap()))
                    .unwrap();
                if body.len() >= len {
                    break;
                }
            }
            write!(s, "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}", reply.len()).unwrap();
            String::from_utf8(got).unwrap()
        });
        (base, handle)
    }

    fn ask(provider: &str, key: Option<&str>, reply: &'static str) -> (Result<String, String>, String) {
        let (base, server) = serve(reply);
        let call = Call {
            provider: super::super::provider(provider).unwrap(),
            base_url: &base,
            key,
            model: "m",
            temperature: 0.3,
            max_tokens: 100,
            timeout: Duration::from_secs(10),
        };
        let out = tauri::async_runtime::block_on(chat(call, "sys", "질문"));
        (out, server.join().unwrap().to_lowercase())
    }

    #[test]
    fn each_api_gets_its_own_request_shape() {
        let chat_reply = r#"{"choices":[{"message":{"content":"ok"}}]}"#;
        let (out, req) = ask("anthropic", Some("k1"), r#"{"stop_reason":"end_turn","content":[{"type":"thinking","thinking":""},{"type":"text","text":"ok"}]}"#);
        assert_eq!(out.unwrap(), "ok");
        assert!(req.starts_with("post /v1/messages ") && req.contains("x-api-key: k1"));
        assert!(!req.contains("authorization:"));

        let (out, req) = ask("xai", Some("k2"), chat_reply);
        assert_eq!(out.unwrap(), "ok");
        assert!(req.starts_with("post /v1/chat/completions ") && req.contains("authorization: bearer k2"));
        assert!(req.contains("max_completion_tokens") && !req.contains("temperature"));

        let (out, req) = ask("endpoint", None, chat_reply);
        assert_eq!(out.unwrap(), "ok");
        assert!(req.contains("\"max_tokens\":100") && !req.contains("authorization:"));
    }

    #[test]
    fn refusal_and_empty_answers_are_errors() {
        assert!(ask("anthropic", None, r#"{"stop_reason":"refusal","content":[]}"#).0.is_err());
        assert!(ask("endpoint", None, r#"{"choices":[]}"#).0.is_err());
    }
}
