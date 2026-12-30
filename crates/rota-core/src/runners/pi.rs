//! Runs a routine on Pi in RPC mode (`pi --mode rpc`): JSONL commands on stdin, events on stdout.
//!
//! Closing stdin ends a Pi RPC process and aborts its turn, so the process lives exactly as long as
//! Rota's pipe. A run Rota lost (a restart) is settled from the native session file instead.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use rota_platform::home_dir;
use serde_json::{Value, json};

use crate::model::{HarnessInput, LaunchMode, QuestionRequest, RunOutcome};
use crate::rpc::{LineTransport, MessageTransport};
use crate::runners::{LaunchSpec, ProcessLauncher, RunControl};
use crate::transcript::{RunJournal, TranscriptItemKind};

pub use super::pi_catalog::PiCatalog;
pub use super::pi_session::PiSession;
pub use super::pi_stream::{PiEvent, PiStream};

const STATE_ID: &str = "rota-state";
const ABORT_ID: &str = "rota-abort";
const STDERR_LIMIT: usize = 4000;

#[derive(Default)]
struct PiState {
    child: Option<Child>,
    transport: Option<Arc<LineTransport>>,
    stream: PiStream,
    /// Messages that arrived before the routine's own prompt reached Pi, in order; `None` once
    /// that prompt is out and messages go straight to Pi.
    early: Option<Vec<String>>,
    next_prompt: usize,
    open_prompts: usize,
    busy: bool,
    last_stop: Option<String>,
    outcome: Option<RunOutcome>,
    stop_reason: Option<RunOutcome>,
    closing: bool,
}

pub struct PiRpcRun {
    this: Weak<Self>,
    spec: LaunchSpec,
    journal: Arc<RunJournal>,
    state: Mutex<PiState>,
    stderr: Arc<Mutex<String>>,
}

impl PiRpcRun {
    pub fn arguments(spec: &LaunchSpec) -> Vec<String> {
        let mut args = vec!["--mode".to_string(), "rpc".to_string()];
        args.extend(spec.model_flags("--thinking"));
        if let Some(session) = &spec.resume {
            args.push("--session".to_string());
            args.push(session.clone());
        }
        args
    }

    /// One `prompt` command; while Pi is working it steers the turn, otherwise it starts one.
    pub fn prompt_bytes(message: &str, id: &str) -> Vec<u8> {
        let mut blocks = HarnessInput::blocks(message, LaunchMode::PiRpc).into_iter();
        let text = blocks
            .next()
            .and_then(|b| b.get("text").and_then(Value::as_str).map(ToOwned::to_owned))
            .unwrap_or_default();
        let images: Vec<Value> = blocks.collect();
        let mut command = json!({
            "id": id,
            "type": "prompt",
            "message": text,
            "streamingBehavior": "steer",
        });
        if !images.is_empty() {
            command["images"] = Value::Array(images);
        }
        serde_json::to_vec(&command).unwrap_or_default()
    }

    pub fn start(spec: LaunchSpec, journal: Arc<RunJournal>) -> Arc<Self> {
        let run = Arc::new_cyclic(|this| Self {
            this: this.clone(),
            spec,
            journal,
            state: Mutex::new(PiState {
                early: Some(Vec::new()),
                ..PiState::default()
            }),
            stderr: Arc::new(Mutex::new(String::new())),
        });
        let worker = Arc::clone(&run);
        std::thread::spawn(move || {
            if worker.spec.adopt {
                worker.settle_from_session();
            } else {
                worker.launch();
            }
        });
        run
    }

    fn session_file(&self) -> Option<PathBuf> {
        let home: PathBuf = self
            .spec
            .environment
            .get("HOME")
            .map_or_else(home_dir, Into::into);
        PiSession::locate_in(self.spec.resume.as_deref()?, &home)
    }

    fn send_json(transport: &LineTransport, value: &Value) {
        transport.send(&serde_json::to_vec(value).unwrap_or_default());
    }

    /// Rota restarted while this run was live; Pi ended with its pipe, so read how the turn ended.
    fn settle_from_session(&self) {
        let file = self.session_file();
        if let Some(session) = &self.spec.resume {
            self.journal.session(session);
        }
        let outcome = file.as_deref().and_then(PiSession::outcome);
        if outcome.is_none() {
            self.journal.record(
                TranscriptItemKind::Error,
                "Pi's session file could not be read. The session may be incomplete.",
            );
        }
        self.journal.finish(outcome.unwrap_or(RunOutcome::Interrupted));
    }

    fn launch(self: &Arc<Self>) {
        let directory = self
            .session_file()
            .and_then(|f| PiSession::directory(&f))
            .filter(|d| Path::new(d).is_dir())
            .unwrap_or_else(|| self.spec.working_directory.clone());
        let mut cmd = ProcessLauncher::login_shell_command(
            &self.spec.executable,
            &Self::arguments(&self.spec),
            Path::new(&directory),
            &self.spec.environment,
        );
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(err) => {
                self.finish(RunOutcome::LaunchFailed(err.to_string()));
                return;
            }
        };
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            rota_platform::terminate_child(&mut child, super::CHILD_TERM_GRACE);
            self.finish(RunOutcome::LaunchFailed("Missing Pi pipes".into()));
            return;
        };
        if let Some(mut err) = child.stderr.take() {
            let sink = Arc::clone(&self.stderr);
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                while let Ok(n) = err.read(&mut buf) {
                    if n == 0 {
                        break;
                    }
                    let mut g = sink.lock().unwrap();
                    g.push_str(&String::from_utf8_lossy(&buf[..n]));
                    if g.len() > STDERR_LIMIT {
                        let mut cut = g.len() - STDERR_LIMIT;
                        while !g.is_char_boundary(cut) {
                            cut += 1;
                        }
                        g.drain(..cut);
                    }
                }
            });
        }
        let transport = LineTransport::spawn(stdin, stdout);
        let early_stop = {
            let mut g = self.state.lock().unwrap();
            g.child = Some(child);
            g.transport = Some(Arc::clone(&transport));
            g.stop_reason.clone()
        };
        let on_line = Arc::clone(self);
        let on_close = Arc::clone(self);
        transport.set_handlers(
            Arc::new(move |line| on_line.handle_line(&line)),
            Arc::new(move || on_close.exited()),
        );
        if early_stop.is_some() {
            // A Stop raced the launch: end Pi before it starts the routine's turn.
            transport.close();
            return;
        }
        Self::send_json(&transport, &json!({"id": STATE_ID, "type": "get_state"}));
        self.prompt(&self.spec.prompt);
        // Messages sent meanwhile follow the routine's prompt; later ones go straight to Pi.
        loop {
            let early = {
                let mut g = self.state.lock().unwrap();
                match g.early.as_mut() {
                    Some(queue) if !queue.is_empty() => std::mem::take(queue),
                    _ => {
                        g.early = None;
                        break;
                    }
                }
            };
            for message in early {
                self.prompt(&message);
            }
        }
        if let Some(secs) = self.spec.timeout_secs {
            super::spawn_run_timer(self, &self.journal, super::timeout_limit(secs), |me| {
                me.cancel(RunOutcome::TimedOut);
            });
        }
    }

    fn prompt(&self, message: &str) {
        let (transport, id) = {
            let mut g = self.state.lock().unwrap();
            let Some(t) = g.transport.clone() else {
                return;
            };
            g.next_prompt += 1;
            g.open_prompts += 1;
            (t, format!("rota-prompt-{}", g.next_prompt))
        };
        transport.send(&Self::prompt_bytes(message, &id));
    }

    pub fn handle_line(self: &Arc<Self>, line: &[u8]) {
        if self.journal.is_finished() {
            return;
        }
        let events = self.state.lock().unwrap().stream.events(line);
        for event in events {
            self.handle_event(event);
        }
    }

    fn handle_event(self: &Arc<Self>, event: PiEvent) {
        match event {
            PiEvent::Response {
                id,
                command,
                success,
                data,
                error,
            } => self.responded(id.as_deref(), &command, success, &data, error),
            PiEvent::Interaction(request) => self.interact(&request),
            PiEvent::Delta {
                kind,
                native_id,
                text,
            } => self.journal.text(&text, kind, Some(&native_id)),
            PiEvent::BlockEnd {
                kind,
                native_id,
                text,
            } => self.journal.reconcile_text(&text, kind, &native_id),
            PiEvent::Item {
                kind,
                text,
                native_id,
            } => {
                self.journal.record_with_native(kind, &text, native_id.as_deref());
            }
            PiEvent::Configuration(cfg) => self.journal.configure(cfg),
            PiEvent::AssistantEnded(reason) => self.state.lock().unwrap().last_stop = Some(reason),
            PiEvent::Started => self.state.lock().unwrap().busy = true,
            PiEvent::Settled { aborted } => {
                self.journal.end_text();
                {
                    let mut g = self.state.lock().unwrap();
                    g.busy = false;
                    let outcome = PiStream::outcome(aborted, g.last_stop.take().as_deref());
                    if g.outcome.is_none() || outcome.is_failure() || outcome == RunOutcome::Interrupted {
                        g.outcome = Some(outcome);
                    }
                }
                self.close_when_idle();
            }
        }
    }

    fn responded(&self, id: Option<&str>, command: &str, success: bool, data: &Value, error: Option<String>) {
        if id == Some(STATE_ID) && success {
            if let Some(session) = data.get("sessionId").and_then(Value::as_str) {
                self.journal.session(session);
                let cfg = PiSession::configuration(
                    data.get("model").unwrap_or(&Value::Null),
                    data.get("thinkingLevel").and_then(Value::as_str),
                );
                if let Some(model) = &cfg.model {
                    self.journal.line(&format!("[session started, {model}]"));
                }
                self.journal.configure(cfg);
            }
            return;
        }
        if id == Some(ABORT_ID) {
            // Pi answers an abort once idle; end the process so its exit finishes the run.
            self.close();
            return;
        }
        if command != "prompt" {
            return;
        }
        {
            let mut g = self.state.lock().unwrap();
            g.open_prompts = g.open_prompts.saturating_sub(1);
            if success && data.get("disposition").and_then(Value::as_str) == Some("started") {
                g.busy = true;
            }
        }
        if !success {
            let text = error.unwrap_or_else(|| "Pi rejected the message.".to_string());
            self.journal.record(TranscriptItemKind::Error, &text);
            let mut g = self.state.lock().unwrap();
            if g.outcome.is_none() {
                g.outcome = Some(RunOutcome::Failed { exit_code: 1 });
            }
        }
        self.close_when_idle();
    }

    fn interact(self: &Arc<Self>, request: &Value) {
        let method = request.get("method").and_then(Value::as_str).unwrap_or("");
        if method == "notify" {
            if let Some(text) = request.get("message").and_then(Value::as_str) {
                let kind = if request.get("notifyType").and_then(Value::as_str) == Some("error") {
                    TranscriptItemKind::Error
                } else {
                    TranscriptItemKind::Status
                };
                self.journal.record(kind, text);
            }
            return;
        }
        let Some(req) = QuestionRequest::pi(request) else {
            return;
        };
        if let Some(ms) = request.get("timeout").and_then(Value::as_u64) {
            // Pi answers a timed dialog itself; withdraw it from Rota once that happens.
            let id = req.question.id.clone();
            super::spawn_run_timer(self, &self.journal, Duration::from_millis(ms), move |me| {
                me.journal.resolve_question(&id);
            });
        }
        let transport = self.state.lock().unwrap().transport.clone();
        let respond = req.response;
        self.journal.ask(req.question, true, move |answer| {
            if let Some(t) = &transport {
                Self::send_json(t, &respond(&answer));
            }
        });
    }

    fn close_when_idle(&self) {
        let idle = {
            let g = self.state.lock().unwrap();
            !g.busy && g.open_prompts == 0 && !g.closing
        };
        if idle {
            self.close();
        }
    }

    fn close(&self) {
        let transport = {
            let mut g = self.state.lock().unwrap();
            g.closing = true;
            g.transport.clone()
        };
        if let Some(t) = transport {
            t.close();
        }
    }

    /// Pi's stdout closed: reap it and finish with the outcome its events reported.
    fn exited(&self) {
        self.journal.end_text();
        let child = {
            let mut g = self.state.lock().unwrap();
            g.closing = true;
            g.child.take()
        };
        let status = child.map_or(-1, Self::reap);
        let (outcome, stop_reason) = {
            let g = self.state.lock().unwrap();
            (g.outcome.clone(), g.stop_reason.clone())
        };
        let stderr = self.stderr.lock().unwrap().trim().to_string();
        if stop_reason.is_none() && (outcome.is_none() || status != 0) {
            let detail = if stderr.is_empty() {
                format!("Pi exited with status {status} without a result. The session may be incomplete.")
            } else {
                stderr
            };
            self.journal.record(TranscriptItemKind::Error, &detail);
        }
        let native = match (status, outcome) {
            (0, Some(o)) => o,
            (0 | -1, None) => RunOutcome::Interrupted,
            (_, Some(o)) if !matches!(o, RunOutcome::Succeeded | RunOutcome::Failed { .. }) => o,
            (code, _) => RunOutcome::Failed { exit_code: code },
        };
        self.finish(stop_reason.unwrap_or(native));
    }

    fn finish(&self, outcome: RunOutcome) {
        let early = self.state.lock().unwrap().early.take().unwrap_or_default();
        self.journal.settle_queued(early, false, &outcome);
        self.journal.finish(outcome);
    }

    fn reap(mut child: Child) -> i32 {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match child.try_wait() {
                Ok(Some(status)) => return status.code().unwrap_or(-1),
                Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
                _ => {
                    rota_platform::terminate_child(&mut child, super::CHILD_TERM_GRACE);
                    return -1;
                }
            }
        }
    }

    fn cancel(self: &Arc<Self>, reason: RunOutcome) {
        if self.journal.is_finished() {
            return;
        }
        let transport = {
            let mut g = self.state.lock().unwrap();
            if g.stop_reason.is_some() {
                return;
            }
            g.stop_reason = Some(reason.clone());
            g.transport.clone()
        };
        let Some(transport) = transport else {
            // Pi is still starting; the launch thread ends it once it exists.
            return;
        };
        Self::send_json(&transport, &json!({"id": ABORT_ID, "type": "abort"}));
        super::spawn_run_timer(self, &self.journal, Duration::from_secs(15), |me| {
            me.journal.record(
                TranscriptItemKind::Status,
                "Pi has not confirmed the stop; ending its process",
            );
            let child = me.state.lock().unwrap().child.take();
            me.close();
            if let Some(c) = child {
                rota_platform::terminate_child_detached(c, super::CHILD_TERM_GRACE);
            }
        });
    }
}

impl RunControl for PiRpcRun {
    fn stop(&self) {
        let Some(me) = self.this.upgrade() else {
            return;
        };
        me.cancel(RunOutcome::Cancelled);
    }

    fn send(&self, message: &str) {
        // `Some(true)`: prompt now; `Some(false)`: queued behind the routine's prompt.
        let deliver_now = {
            let mut g = self.state.lock().unwrap();
            if self.spec.adopt || g.closing || self.journal.is_finished() {
                None
            } else if let Some(queue) = g.early.as_mut() {
                queue.push(message.to_string());
                Some(false)
            } else {
                Some(true)
            }
        };
        let Some(now) = deliver_now else {
            self.journal.undelivered(message);
            return;
        };
        self.journal.record(TranscriptItemKind::User, message);
        if now {
            self.prompt(message);
        }
    }
}
