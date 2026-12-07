//! Pi's configured models, read from `get_available_models` in a throwaway RPC process.

use std::collections::HashMap;
use std::process::Stdio;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use serde_json::{Value, json};

use crate::rpc::{LineTransport, MessageTransport};
use crate::runners::{ModelOption, ProcessLauncher};

/// Pi's thinking levels in order; `xhigh` and `max` exist only where a model maps them.
const LEVELS: [&str; 7] = ["off", "minimal", "low", "medium", "high", "xhigh", "max"];

pub struct PiCatalog;

impl PiCatalog {
    pub fn read(executable: &str, timeout: Duration) -> Vec<ModelOption> {
        let args: Vec<String> = ["--mode", "rpc", "--no-session", "--offline"]
            .into_iter()
            .map(Into::into)
            .collect();
        let mut cmd =
            ProcessLauncher::login_shell_command(executable, &args, &std::env::temp_dir(), &HashMap::new());
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let Ok(mut child) = cmd.spawn() else {
            return Vec::new();
        };
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            rota_platform::terminate_child(&mut child, super::CHILD_TERM_GRACE);
            return Vec::new();
        };
        let transport = LineTransport::spawn(stdin, stdout);
        let replies: Arc<Mutex<(Option<Value>, Option<Value>)>> = Arc::default();
        let (tx, rx) = mpsc::channel::<()>();
        let tx_close = tx.clone();
        let sink = Arc::clone(&replies);
        transport.set_handlers(
            Arc::new(move |line| {
                let Ok(mut record) = serde_json::from_slice::<Value>(&line) else {
                    return;
                };
                if record.get("type").and_then(Value::as_str) != Some("response") {
                    return;
                }
                let data = record.as_object_mut().and_then(|r| r.remove("data"));
                let mut g = sink.lock().unwrap();
                match record.get("id").and_then(Value::as_str) {
                    Some("models") => g.0 = data,
                    Some("state") => g.1 = data,
                    _ => return,
                }
                if g.0.is_some() && g.1.is_some() {
                    let _ = tx.send(());
                }
            }),
            Arc::new(move || {
                let _ = tx_close.send(());
            }),
        );
        for (id, command) in [("models", "get_available_models"), ("state", "get_state")] {
            transport.send(&serde_json::to_vec(&json!({"id": id, "type": command})).unwrap_or_default());
        }
        let _ = rx.recv_timeout(timeout);
        transport.close();
        // The answer is in; reap the probe without making the caller wait for it to exit.
        rota_platform::terminate_child_detached(child, super::CHILD_TERM_GRACE);
        let g = replies.lock().unwrap();
        g.0.as_ref()
            .map(|models| Self::parse(models, g.1.as_ref()))
            .unwrap_or_default()
    }

    /// Options from `get_available_models` data; `state` (`get_state` data) names the default.
    pub fn parse(models: &Value, state: Option<&Value>) -> Vec<ModelOption> {
        let Some(rows) = models.get("models").and_then(Value::as_array) else {
            return Vec::new();
        };
        let current = state.and_then(|s| s.get("model")).and_then(Self::id);
        let mut names: HashMap<&str, usize> = HashMap::new();
        for row in rows {
            if let Some(name) = row.get("name").and_then(Value::as_str) {
                *names.entry(name).or_default() += 1;
            }
        }
        rows.iter()
            .filter_map(|row| {
                let id = Self::id(row)?;
                let provider = row.get("provider").and_then(Value::as_str).unwrap_or("");
                let title = match row.get("name").and_then(Value::as_str) {
                    Some(name) if names.get(name).copied().unwrap_or(0) > 1 => format!("{name} ({provider})"),
                    Some(name) => name.to_string(),
                    None => id.clone(),
                };
                let is_default = current.as_deref() == Some(id.as_str());
                Some(ModelOption::new(
                    id,
                    title,
                    Self::levels(row),
                    is_default,
                    Vec::new(),
                ))
            })
            .collect()
    }

    pub(crate) fn id(model: &Value) -> Option<String> {
        let provider = model.get("provider").and_then(Value::as_str)?;
        let id = model.get("id").and_then(Value::as_str)?;
        Some(format!("{provider}/{id}"))
    }

    /// The thinking levels Pi accepts for `model`, following its `getSupportedThinkingLevels`.
    pub fn levels(model: &Value) -> Vec<String> {
        if model.get("reasoning").and_then(Value::as_bool) != Some(true) {
            return Vec::new();
        }
        let map = model.get("thinkingLevelMap");
        LEVELS
            .into_iter()
            .filter(|level| match map.and_then(|m| m.get(*level)) {
                Some(Value::Null) => false,
                Some(_) => true,
                None => !matches!(*level, "xhigh" | "max"),
            })
            .map(ToOwned::to_owned)
            .collect()
    }
}
