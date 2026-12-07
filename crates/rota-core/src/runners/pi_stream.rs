//! Decodes Pi's RPC records (`pi --mode rpc`) and its session-file messages into Rota events.

use serde_json::Value;

use crate::model::{RunOutcome, SessionConfiguration};
use crate::runners::ClaudeTranscript;
use crate::transcript::{ToolOutput, ToolStep, TranscriptItemKind, TranscriptService};

#[derive(Debug, Clone, PartialEq)]
pub enum PiEvent {
    /// A reply to one of Rota's commands.
    Response {
        id: Option<String>,
        command: String,
        success: bool,
        data: Value,
        error: Option<String>,
    },
    /// An extension dialog or notification (`extension_ui_request`).
    Interaction(Value),
    /// A streamed delta of an assistant text or thinking block.
    Delta {
        kind: TranscriptItemKind,
        native_id: String,
        text: String,
    },
    /// The authoritative content of an assistant text or thinking block.
    BlockEnd {
        kind: TranscriptItemKind,
        native_id: String,
        text: String,
    },
    Item {
        kind: TranscriptItemKind,
        text: String,
        native_id: Option<String>,
    },
    Configuration(SessionConfiguration),
    /// An assistant message finished with this `stopReason`.
    AssistantEnded(String),
    Started,
    Settled {
        aborted: bool,
    },
}

/// Per-run decoder state: the timestamp of the assistant message being streamed names its blocks.
#[derive(Default)]
pub struct PiStream {
    message: Option<i64>,
}

impl PiStream {
    pub fn events(&mut self, data: &[u8]) -> Vec<PiEvent> {
        let Ok(obj) = serde_json::from_slice::<Value>(data) else {
            let text = String::from_utf8_lossy(data).trim().to_string();
            return if text.is_empty() {
                Vec::new()
            } else {
                vec![Self::item(TranscriptItemKind::Error, text)]
            };
        };
        let str_of = |key: &str| obj.get(key).and_then(Value::as_str);
        match str_of("type").unwrap_or("") {
            "response" => vec![PiEvent::Response {
                id: str_of("id").map(ToOwned::to_owned),
                command: str_of("command").unwrap_or("").to_string(),
                success: obj.get("success").and_then(Value::as_bool) == Some(true),
                data: obj.get("data").cloned().unwrap_or(Value::Null),
                error: str_of("error").map(ToOwned::to_owned),
            }],
            "extension_ui_request" => vec![PiEvent::Interaction(obj)],
            "agent_start" => vec![PiEvent::Started],
            "agent_settled" => vec![PiEvent::Settled {
                aborted: obj.get("aborted").and_then(Value::as_bool) == Some(true),
            }],
            "message_start" => {
                let message = obj.get("message").unwrap_or(&Value::Null);
                if message.get("role").and_then(Value::as_str) == Some("assistant") {
                    self.message = message.get("timestamp").and_then(Value::as_i64);
                }
                Vec::new()
            }
            "message_update" => self.update(obj.get("assistantMessageEvent").unwrap_or(&Value::Null)),
            "message_end" => {
                let message = obj.get("message").unwrap_or(&Value::Null);
                if message.get("role").and_then(Value::as_str) != Some("assistant") {
                    return Vec::new();
                }
                self.message = None;
                let mut out = Self::assistant_end(message);
                if let Some(reason) = message.get("stopReason").and_then(Value::as_str) {
                    out.push(PiEvent::AssistantEnded(reason.to_string()));
                }
                out
            }
            "tool_execution_end" => {
                let id = str_of("toolCallId").unwrap_or("");
                Self::tool_result(
                    obj.get("result").and_then(|r| r.get("content")),
                    obj.get("isError").and_then(Value::as_bool) == Some(true),
                )
                .map(|(kind, text)| PiEvent::Item {
                    kind,
                    text,
                    native_id: Some(format!("pi/tool/{id}/output")),
                })
                .into_iter()
                .collect()
            }
            "compaction_end" if obj.get("aborted").and_then(Value::as_bool) != Some(true) => {
                let note = if obj.get("result").is_some_and(|r| !r.is_null()) {
                    TranscriptService::COMPACTED
                } else {
                    TranscriptService::COMPACTION_FAILED
                };
                vec![Self::item(TranscriptItemKind::Status, note)]
            }
            "auto_retry_start" => vec![Self::item(
                TranscriptItemKind::Status,
                "Pi is retrying its request",
            )],
            "auto_retry_end" if obj.get("success").and_then(Value::as_bool) == Some(false) => {
                let err = str_of("finalError").unwrap_or("Pi gave up retrying the request.");
                vec![Self::item(TranscriptItemKind::Error, err)]
            }
            "extension_error" => vec![Self::item(
                TranscriptItemKind::Error,
                format!(
                    "Pi extension error ({}): {}",
                    str_of("extensionPath").unwrap_or("extension"),
                    str_of("error").unwrap_or("unknown error")
                ),
            )],
            _ => Vec::new(),
        }
    }

    fn item(kind: TranscriptItemKind, text: impl Into<String>) -> PiEvent {
        PiEvent::Item {
            kind,
            text: text.into(),
            native_id: None,
        }
    }

    fn block_id(&self, index: Option<i64>) -> Option<String> {
        Some(format!("pi/{}/{}", self.message?, index?))
    }

    fn update(&mut self, event: &Value) -> Vec<PiEvent> {
        let index = event.get("contentIndex").and_then(Value::as_i64);
        let kind = match event.get("type").and_then(Value::as_str) {
            Some("text_delta" | "text_end") => TranscriptItemKind::Agent,
            Some("thinking_delta" | "thinking_end") => TranscriptItemKind::Reasoning,
            _ => return Vec::new(),
        };
        let Some(native_id) = self.block_id(index) else {
            return Vec::new();
        };
        if let Some(text) = event.get("delta").and_then(Value::as_str) {
            return vec![PiEvent::Delta {
                kind,
                native_id,
                text: text.to_string(),
            }];
        }
        match event.get("content").and_then(Value::as_str) {
            Some(text) => vec![PiEvent::BlockEnd {
                kind,
                native_id,
                text: text.to_string(),
            }],
            None => Vec::new(),
        }
    }

    /// The configuration, tool calls and failure an assistant message reports once it completes.
    /// Text and thinking arrive through the stream and are reconciled at their block ends.
    fn assistant_end(message: &Value) -> Vec<PiEvent> {
        let mut out = vec![PiEvent::Configuration(Self::configuration(message))];
        for block in message
            .get("content")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if block.get("type").and_then(Value::as_str) == Some("toolCall")
                && let Some((kind, text)) = Self::tool_call(block)
            {
                let id = block.get("id").and_then(Value::as_str).unwrap_or_default();
                out.push(PiEvent::Item {
                    kind,
                    text,
                    native_id: Some(format!("pi/tool/{id}")),
                });
            }
        }
        out.extend(Self::failure(message).map(|(kind, text)| Self::item(kind, text)));
        out
    }

    pub fn configuration(message: &Value) -> SessionConfiguration {
        let model = match (
            message.get("provider").and_then(Value::as_str),
            message.get("model").and_then(Value::as_str),
        ) {
            (Some(provider), Some(model)) => Some(format!("{provider}/{model}")),
            _ => None,
        };
        let effort = message
            .get("thinkingLevel")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);
        SessionConfiguration::new(model, effort, None, None)
    }

    fn tool_call(block: &Value) -> Option<(TranscriptItemKind, String)> {
        block.get("id").and_then(Value::as_str)?;
        let name = block.get("name").and_then(Value::as_str).unwrap_or("tool");
        Some((
            TranscriptItemKind::Tool,
            ToolStep::format_call(name, block.get("arguments")),
        ))
    }

    fn tool_result(content: Option<&Value>, is_error: bool) -> Option<(TranscriptItemKind, String)> {
        let text = ToolOutput::content(content).filter(|t| !t.is_empty())?;
        let kind = if is_error {
            TranscriptItemKind::Error
        } else {
            TranscriptItemKind::Output
        };
        Some((kind, text))
    }

    fn failure(message: &Value) -> Option<(TranscriptItemKind, String)> {
        if message.get("stopReason").and_then(Value::as_str) != Some("error") {
            return None;
        }
        let text = message
            .get("errorMessage")
            .and_then(Value::as_str)
            .filter(|t| !t.is_empty())
            .unwrap_or("The model request failed.");
        Some((TranscriptItemKind::Error, text.to_string()))
    }

    /// The transcript items one persisted session message holds, in order.
    pub fn message_items(message: &Value) -> Vec<(TranscriptItemKind, String)> {
        let blocks = message.get("content");
        match message.get("role").and_then(Value::as_str) {
            Some("user") => blocks
                .and_then(ClaudeTranscript::content_text)
                .map(|t| vec![(TranscriptItemKind::User, t)])
                .unwrap_or_default(),
            Some("assistant") => {
                let mut out = Vec::new();
                for block in blocks.and_then(Value::as_array).into_iter().flatten() {
                    let text = |key: &str| {
                        block
                            .get(key)
                            .and_then(Value::as_str)
                            .filter(|t| !t.trim().is_empty())
                            .map(ToOwned::to_owned)
                    };
                    match block.get("type").and_then(Value::as_str) {
                        Some("text") => out.extend(text("text").map(|t| (TranscriptItemKind::Agent, t))),
                        Some("thinking") => {
                            out.extend(text("thinking").map(|t| (TranscriptItemKind::Reasoning, t)));
                        }
                        Some("toolCall") => out.extend(Self::tool_call(block)),
                        _ => {}
                    }
                }
                out.extend(Self::failure(message));
                out
            }
            Some("toolResult") => Self::tool_result(
                blocks,
                message.get("isError").and_then(Value::as_bool) == Some(true),
            )
            .into_iter()
            .collect(),
            Some("compactionSummary") => vec![(
                TranscriptItemKind::Status,
                TranscriptService::COMPACTED.to_string(),
            )],
            _ => Vec::new(),
        }
    }

    /// The run outcome a settled agent reports, given the last assistant `stopReason`.
    pub fn outcome(aborted: bool, last_stop: Option<&str>) -> RunOutcome {
        if aborted || last_stop == Some("aborted") {
            return RunOutcome::Interrupted;
        }
        match last_stop {
            Some("error") => RunOutcome::Failed { exit_code: 1 },
            _ => RunOutcome::Succeeded,
        }
    }
}
