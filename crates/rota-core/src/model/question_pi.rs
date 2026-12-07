use std::sync::Arc;

use serde_json::{Value, json};

use crate::model::{AgentQuestion, QuestionField, QuestionFieldKind, QuestionOption, QuestionRequest};

/// The question title when the dialog's own title labels its field instead.
const FALLBACK_TITLE: &str = "Pi needs your reply";

impl QuestionRequest {
    /// A Pi extension dialog (`extension_ui_request` with `select`, `confirm`, `input` or
    /// `editor`) as a question; its response is the matching `extension_ui_response`.
    pub fn pi(request: &Value) -> Option<Self> {
        let id = request.get("id").and_then(Value::as_str)?.to_string();
        let method = request.get("method").and_then(Value::as_str)?;
        let title = request
            .get("title")
            .and_then(Value::as_str)
            .filter(|t| !t.is_empty())
            .unwrap_or(FALLBACK_TITLE)
            .to_string();
        let mut question = AgentQuestion::new(FALLBACK_TITLE.to_string());
        question.id = id.clone();
        match method {
            "select" => {
                let options: Vec<QuestionOption> = request
                    .get("options")
                    .and_then(Value::as_array)?
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|o| QuestionOption::new(o, o))
                    .collect();
                if options.is_empty() {
                    return None;
                }
                let mut field = QuestionField::new("value", title);
                field.kind = QuestionFieldKind::Choice;
                field.options = options;
                field.allows_other = false;
                question.fields = vec![field];
            }
            "confirm" => {
                question.title = title;
                question.detail = request
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                question.actions = vec![QuestionOption::new("accept", "Confirm")];
                question.allows_decline = Some(true);
            }
            "input" | "editor" => {
                let mut field = QuestionField::new("value", title);
                let hint = if method == "input" {
                    "placeholder"
                } else {
                    "prefill"
                };
                field.detail = request
                    .get(hint)
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                question.fields = vec![field];
            }
            _ => return None,
        }
        let confirm = method == "confirm";
        Some(Self {
            question,
            response: Arc::new(move |answer| {
                let mut out = json!({"type": "extension_ui_response", "id": id});
                match answer.action.as_str() {
                    "accept" if confirm => out["confirmed"] = json!(true),
                    "decline" if confirm => out["confirmed"] = json!(false),
                    "accept" => {
                        let value = answer
                            .values
                            .get("value")
                            .map(|v| v.join(", "))
                            .unwrap_or_default();
                        out["value"] = json!(value);
                    }
                    _ => out["cancelled"] = json!(true),
                }
                out
            }),
        })
    }
}
