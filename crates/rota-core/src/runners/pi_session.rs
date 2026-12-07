//! Pi's native session files (`~/.pi/agent/sessions/--<cwd>--/<time>_<id>.jsonl`).

use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::model::{RunOutcome, SessionConfiguration, TerminalState};
use crate::runners::{NativeTranscriptEvent, PiCatalog, PiStream};

pub struct PiSession;

impl PiSession {
    pub fn store(home: &Path) -> PathBuf {
        home.join(".pi/agent/sessions")
    }

    /// The session file whose name ends in `_<session>.jsonl`, in any project folder.
    pub fn locate_in(session: &str, home: &Path) -> Option<PathBuf> {
        if session.is_empty() || session.contains('/') {
            return None;
        }
        let suffix = format!("_{session}.jsonl");
        for folder in std::fs::read_dir(Self::store(home)).ok()?.flatten() {
            if !folder.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            for entry in std::fs::read_dir(folder.path()).into_iter().flatten().flatten() {
                let path = entry.path();
                if path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.ends_with(&suffix))
                {
                    return Some(path);
                }
            }
        }
        None
    }

    /// The folder the session header records; Pi resumes a session only from its own folder.
    pub fn directory(file: &Path) -> Option<String> {
        let mut first = Vec::new();
        BufReader::new(File::open(file).ok()?)
            .read_until(b'\n', &mut first)
            .ok()?;
        let header: Value = serde_json::from_slice(&first).ok()?;
        if header.get("type").and_then(Value::as_str) != Some("session") {
            return None;
        }
        header
            .get("cwd")
            .and_then(Value::as_str)
            .filter(|c| c.starts_with('/'))
            .map(ToOwned::to_owned)
    }

    /// How the session's latest turn ended, read from its last message.
    pub fn outcome(file: &Path) -> Option<RunOutcome> {
        let reader = BufReader::new(File::open(file).ok()?);
        let mut last: Option<(String, Option<String>)> = None;
        for line in reader.split(b'\n').map_while(Result::ok) {
            let Ok(entry) = serde_json::from_slice::<Value>(&line) else {
                continue;
            };
            let Some(message) = entry.get("message").filter(|_| Self::is_message(&entry)) else {
                continue;
            };
            let role = message.get("role").and_then(Value::as_str).unwrap_or("");
            if role == "system" {
                continue;
            }
            let stop = message
                .get("stopReason")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
            last = Some((role.to_string(), stop));
        }
        match last? {
            (role, Some(stop)) if role == "assistant" && matches!(stop.as_str(), "stop" | "length") => {
                Some(RunOutcome::Succeeded)
            }
            (role, Some(stop)) if role == "assistant" && stop == "error" => {
                Some(RunOutcome::Failed { exit_code: 1 })
            }
            _ => Some(RunOutcome::Interrupted),
        }
    }

    fn is_message(entry: &Value) -> bool {
        entry.get("type").and_then(Value::as_str) == Some("message")
    }

    /// Terminal-run events for one session-file line.
    pub fn events(entry: &Value) -> Vec<NativeTranscriptEvent> {
        let Some(message) = entry.get("message").filter(|_| Self::is_message(entry)) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let role = message.get("role").and_then(Value::as_str);
        if role == Some("assistant") {
            out.push(NativeTranscriptEvent::Configuration(PiStream::configuration(
                message,
            )));
        }
        out.extend(
            PiStream::message_items(message)
                .into_iter()
                .map(|(kind, text)| NativeTranscriptEvent::Item(kind, text)),
        );
        match role {
            Some("user") => out.push(NativeTranscriptEvent::State(TerminalState::Working)),
            Some("assistant") if message.get("stopReason").and_then(Value::as_str) != Some("toolUse") => {
                out.push(NativeTranscriptEvent::State(TerminalState::Waiting));
            }
            _ => {}
        }
        out
    }

    /// The configuration a `get_state` model object and thinking level describe.
    pub fn configuration(model: &Value, thinking: Option<&str>) -> SessionConfiguration {
        SessionConfiguration::new(
            PiCatalog::id(model),
            thinking.map(ToOwned::to_owned),
            model.get("name").and_then(Value::as_str).map(ToOwned::to_owned),
            None,
        )
    }
}
