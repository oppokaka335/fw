//! Anthropic ↔ OpenAI мост (эталон — `../../src/anthropic.js`).
//!
//! Запрос: POST /v1/messages (Anthropic) → OpenAI chat.completions.
//! Ответ: OpenAI JSON → Anthropic Message. Стриминг: OpenAI SSE → Anthropic SSE.

/// Anthropic-запрос → OpenAI chat.completions.
///
/// - `system` строкой ИЛИ массивом блоков `{type:"text",text}` — оба варианта,
///   попадает первым сообщением role=system;
/// - `max_tokens` (по умолчанию 4096);
/// - `stop_sequences` → `stop`;
/// - temperature/top_p прокидываются, если заданы.
pub fn anthropic_to_openai(body: &serde_json::Value) -> serde_json::Value {
    let mut messages: Vec<serde_json::Value> = Vec::new();
    if let Some(system) = body.get("system") {
        let text = match system {
            serde_json::Value::String(s) => s.clone(),
            serde_json::Value::Array(blocks) => blocks
                .iter()
                .filter_map(|b| b.get("text").and_then(|t| t.as_str()))
                .collect::<Vec<_>>()
                .join("\n"),
            other => other.to_string(),
        };
        if !text.is_empty() {
            messages.push(serde_json::json!({"role": "system", "content": text}));
        }
    }
    if let Some(list) = body.get("messages").and_then(|m| m.as_array()) {
        for msg in list {
            // Строковый контент проходит как есть; массив блоков текста склеиваем.
            let content = match msg.get("content") {
                Some(serde_json::Value::String(s)) => serde_json::Value::String(s.clone()),
                Some(serde_json::Value::Array(blocks)) => {
                    let text = blocks
                        .iter()
                        .filter_map(|b| b.get("text").and_then(|t| t.as_str()))
                        .collect::<Vec<_>>()
                        .join("\n");
                    serde_json::Value::String(text)
                }
                _ => continue,
            };
            let role = msg
                .get("role")
                .and_then(|r| r.as_str())
                .unwrap_or("user")
                .to_string();
            if content.as_str().map(str::is_empty).unwrap_or(true) {
                continue;
            }
            messages.push(serde_json::json!({"role": role, "content": content}));
        }
    }

    let mut out = serde_json::json!({
        "model": body.get("model").cloned().unwrap_or(serde_json::json!("glm")),
        "messages": messages,
        "max_tokens": body.get("max_tokens").cloned().unwrap_or(serde_json::json!(4096)),
        "stream": body.get("stream").cloned().unwrap_or(serde_json::json!(false)),
    });
    for (from, to) in [("temperature", "temperature"), ("top_p", "top_p")] {
        if let Some(v) = body.get(from).filter(|v| !v.is_null()) {
            out[to] = v.clone();
        }
    }
    if let Some(stop) = body.get("stop_sequences") {
        out["stop"] = stop.clone();
    }
    out
}

const STOP_REASON: [(&str, &str); 3] = [
    ("tool_calls", "tool_use"),
    ("length", "max_tokens"),
    ("stop", "end_turn"),
];

/// OpenAI-ответ → Anthropic Message (не-стриминг).
pub fn openai_to_anthropic(json: &serde_json::Value, model: &str) -> serde_json::Value {
    let choice = json
        .get("choices")
        .and_then(|c| c.get(0))
        .cloned()
        .unwrap_or_else(|| serde_json::json!({}));
    let text = choice
        .pointer("/message/content")
        .and_then(|c| c.as_str())
        .unwrap_or("")
        .to_string();
    let finish = choice
        .get("finish_reason")
        .and_then(|f| f.as_str())
        .unwrap_or("");
    let stop_reason = STOP_REASON
        .iter()
        .find(|(k, _)| *k == finish)
        .map(|(_, v)| *v)
        .unwrap_or("end_turn");
    let input = json
        .pointer("/usage/prompt_tokens")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let output = json
        .pointer("/usage/completion_tokens")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);

    serde_json::json!({
        "id": format!("msg_{}", crate::ids::new_id().to_lowercase()),
        "type": "message",
        "role": "assistant",
        "model": model,
        "content": [{"type": "text", "text": text}],
        "stop_reason": stop_reason,
        "stop_sequence": null,
        "usage": {"input_tokens": input, "output_tokens": output},
    })
}

/// Конвертер потока OpenAI SSE → поток Anthropic SSE.
/// Кормится строками апстрима, выдаёт готовые куски байт ответа.
#[derive(Default)]
pub struct AnthropicStream {
    started: bool,
    block_open: bool,
    model: String,
    /// Оценка входных токенов (символы промпта / 3.5), как в эталоне.
    input_tokens_estimate: i64,
}

impl AnthropicStream {
    pub fn new(model: &str, input_tokens_estimate: i64) -> Self {
        Self {
            started: false,
            block_open: false,
            model: model.to_string(),
            input_tokens_estimate,
        }
    }

    fn message_start(&self) -> String {
        let event = serde_json::json!({
            "type": "message_start",
            "message": {
                "id": format!("msg_{}", crate::ids::new_id().to_lowercase()),
                "type": "message",
                "role": "assistant",
                "model": self.model,
                "content": [],
                "stop_reason": null,
                "usage": {"input_tokens": self.input_tokens_estimate, "output_tokens": 0},
            }
        });
        format!("event: message_start\ndata: {event}\n\n")
    }

    /// Обработать кусок апстрима, вернуть куски ответа клиенту (может быть пусто).
    pub fn feed(&mut self, chunk: &str) -> Vec<u8> {
        let mut out = Vec::new();
        if !self.started && !chunk.trim().is_empty() {
            self.started = true;
            out.extend_from_slice(self.message_start().as_bytes());
        }
        for line in chunk.lines() {
            let raw = match line.strip_prefix("data:") {
                Some(r) => r.trim(),
                None => continue,
            };
            if raw.is_empty() || raw == "[DONE]" {
                continue;
            }
            let Ok(v) = serde_json::from_str::<serde_json::Value>(raw) else {
                continue;
            };
            let Some(delta) = v
                .pointer("/choices/0/delta/content")
                .and_then(|d| d.as_str())
            else {
                continue;
            };
            if delta.is_empty() {
                continue;
            }
            if !self.block_open {
                self.block_open = true;
                out.extend_from_slice(
                    "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n"
                        .as_bytes(),
                );
            }
            let ev = serde_json::json!({
                "type": "content_block_delta",
                "index": 0,
                "delta": {"type": "text_delta", "text": delta},
            });
            out.extend_from_slice(format!("event: content_block_delta\ndata: {ev}\n\n").as_bytes());
        }
        out
    }

    /// Финал потока: закрыть блок и сообщение.
    pub fn finish(&mut self, output_tokens: i64) -> Vec<u8> {
        let mut out = Vec::new();
        if !self.started {
            out.extend_from_slice(self.message_start().as_bytes());
        }
        if self.block_open {
            out.extend_from_slice(
                "event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":0}\n\n"
                    .as_bytes(),
            );
        }
        let ev = serde_json::json!({
            "type": "message_delta",
            "delta": {"stop_reason": "end_turn", "stop_sequence": null},
            "usage": {"output_tokens": output_tokens.max(1)},
        });
        out.extend_from_slice(format!("event: message_delta\ndata: {ev}\n\n").as_bytes());
        out.extend_from_slice(
            "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n".as_bytes(),
        );
        out
    }
}
