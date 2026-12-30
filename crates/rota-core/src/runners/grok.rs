use std::collections::HashMap;
use std::path::Path;
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use serde_json::{Value, json};

use crate::model::{Harness, HarnessInput, LaunchMode, QuestionRequest, RunOutcome, SessionConfiguration};
use crate::rpc::{JsonRpcError, JsonRpcPeer, LineTransport, MessageTransport};
use crate::runners::{LaunchSpec, NativeTranscript, ProcessLauncher, RunControl};
use crate::transcript::{RunJournal, TranscriptItemKind, TranscriptService};

pub use super::grok_activity::{GrokActivity, GrokToolOutput};
pub use super::grok_recovery::GrokRecovery;

pub(super) struct GrokState {
    pub(super) child: Option<Child>,
    pub(super) peer: Option<Arc<JsonRpcPeer>>,
    pub(super) session_id: Option<String>,
    pub(super) stop_reason: Option<RunOutcome>,
    pub(super) open_prompts: isize,
    pub(super) routine_outcome: Option<RunOutcome>,
    pub(super) loading: bool,
    pub(super) early: Vec<String>,
    pub(super) activity: GrokActivity,
    pub(super) applied: SessionConfiguration,
    pub(super) effort_options: Vec<String>,
}

pub struct GrokAcpRun {
    this: Weak<Self>,
    pub(super) spec: LaunchSpec,
    pub(super) journal: Arc<RunJournal>,
    pub(super) state: Mutex<GrokState>,
}

impl GrokAcpRun {
    pub fn start(
        spec: LaunchSpec,
        journal: Arc<RunJournal>,
        transport: Option<Arc<dyn MessageTransport>>,
    ) -> Arc<Self> {
        let run = Arc::new_cyclic(|this| Self {
            this: this.clone(),
            spec,
            journal,
            state: Mutex::new(GrokState {
                child: None,
                peer: None,
                session_id: None,
                stop_reason: None,
                open_prompts: 0,
                routine_outcome: None,
                loading: false,
                early: Vec::new(),
                activity: GrokActivity::default(),
                applied: SessionConfiguration::default(),
                effort_options: Vec::new(),
            }),
        });
        let worker = Arc::clone(&run);
        std::thread::spawn(move || {
            if let Some(session) = &worker.spec.resume {
                let restored = GrokRecovery::load(session);
                let mut g = worker.state.lock().unwrap();
                g.activity = restored.activity;
                if worker.spec.adopt {
                    g.routine_outcome = restored.outcome;
                }
            }
            if let Some(t) = transport {
                worker.connect_transport(t);
            } else {
                worker.connect_process();
            }
        });
        run
    }

    pub fn session_rule(environment: &HashMap<String, String>) -> Option<String> {
        let vars = ProcessLauncher::session_variables(environment);
        let session = vars.get("ROTA_SESSION")?;
        let routine = vars.get("ROTA_ROUTINE")?;
        let mut rule = format!(
            "This session is a run of the Rota routine {routine}, Rota session {session}. \
The environment variables ROTA_SESSION, ROTA_ROUTINE and ROTA_CLI are not set in your commands"
        );
        if let Some(cli) = vars.get("ROTA_CLI") {
            rule.push_str(&format!(
                "; to show the user a Mac notification that opens this session, run \
'{cli}' notify --session {session} \"message\", adding --needs-reply when they must answer \
or confirm something"
            ));
        }
        rule.push('.');
        Some(rule)
    }

    pub fn auto_answer(method: &str, params: &Value) -> Option<Value> {
        if method != "session/request_permission" {
            return None;
        }
        let options = params.get("options")?.as_array()?;
        let allow = options.iter().find(|o| {
            o.get("kind")
                .and_then(Value::as_str)
                .is_some_and(|k| k.starts_with("allow"))
        })?;
        let option_id = allow.get("optionId")?;
        Some(json!({"outcome": {"outcome": "selected", "optionId": option_id}}))
    }

    fn connect_process(self: &Arc<Self>) {
        let mut args = vec![
            "agent".to_string(),
            "--leader".to_string(),
            "--always-approve".to_string(),
        ];
        args.extend(self.spec.model_flags("--reasoning-effort"));
        args.push("stdio".to_string());
        let mut cmd = ProcessLauncher::login_shell_command(
            &self.spec.executable,
            &args,
            &ProcessLauncher::helper_directory(),
            &HashMap::new(),
        );
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(err) => {
                self.refuse(err.to_string());
                return;
            }
        };
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            rota_platform::terminate_child(&mut child, super::CHILD_TERM_GRACE);
            self.refuse("Missing Grok pipes");
            return;
        };
        {
            // A Stop during startup has already finished the run; end the process it raced.
            let mut g = self.state.lock().unwrap();
            if self.journal.is_finished() {
                drop(g);
                rota_platform::terminate_child(&mut child, super::CHILD_TERM_GRACE);
                return;
            }
            g.child = Some(child);
        }
        self.connect_transport(LineTransport::spawn(stdin, stdout));
    }

    fn connect_transport(self: &Arc<Self>, transport: Arc<dyn MessageTransport>) {
        let peer = JsonRpcPeer::new(transport, true);
        self.state.lock().unwrap().peer = Some(Arc::clone(&peer));

        let weak_n = Arc::downgrade(self);
        peer.set_on_notification(Arc::new(move |method, params| {
            if let Some(me) = weak_n.upgrade() {
                me.handle_notification(&method, &params);
            }
        }));

        let weak_r = Arc::downgrade(self);
        peer.set_on_request_async(Arc::new(move |id, method, params, reply| {
            let Some(me) = weak_r.upgrade() else {
                reply(None);
                return;
            };
            let sid = me.state.lock().unwrap().session_id.clone();
            if params.get("sessionId").and_then(Value::as_str) != sid.as_deref() {
                if let Some(p) = me.state.lock().unwrap().peer.clone() {
                    p.dismiss_request(&id);
                }
                return;
            }
            if method == "session/request_permission"
                && let Some(auto) = Self::auto_answer(&method, &params)
            {
                reply(Some(auto));
                return;
            }
            let Some(mut req) = QuestionRequest::grok(&method, &params) else {
                reply(None);
                return;
            };
            req.question.id = id;
            let resp_fn = req.response;
            let once = Mutex::new(Some(reply));
            me.journal.ask(req.question, true, move |ans| {
                if let Some(cb) = once.lock().unwrap().take() {
                    cb(Some(resp_fn(&ans)));
                }
            });
        }));

        let weak_c = Arc::downgrade(self);
        peer.set_on_close(Arc::new(move || {
            if let Some(me) = weak_c.upgrade() {
                me.connection_lost();
            }
        }));

        let weak_init = Arc::downgrade(self);
        peer.request(
            "initialize",
            json!({"protocolVersion": 1, "clientCapabilities": {}}),
            move |res| {
                if let Some(me) = weak_init.upgrade() {
                    me.initialized(res);
                }
            },
        );

        if let Some(secs) = self.spec.timeout_secs {
            super::spawn_run_timer(self, &self.journal, super::timeout_limit(secs), |me| {
                me.cancel(RunOutcome::TimedOut);
            });
        }
    }

    pub(super) fn begin_prompt(self: &Arc<Self>, id: &str) {
        if self.journal.is_finished() || self.finish_stopped() {
            return;
        }
        let early = std::mem::take(&mut self.state.lock().unwrap().early);
        self.prompt(&self.spec.prompt, id);
        for msg in early {
            self.prompt(&msg, id);
        }
    }

    pub(super) fn prompt(&self, message: &str, session_id: &str) {
        let Some(me) = self.this.upgrade() else {
            return;
        };
        let peer = {
            let mut g = self.state.lock().unwrap();
            let Some(peer) = g.peer.clone() else {
                return;
            };
            g.open_prompts += 1;
            peer
        };
        peer.request(
            "session/prompt",
            json!({
                "sessionId": session_id,
                "prompt": HarnessInput::blocks(message, LaunchMode::GrokAcp),
            }),
            move |res| me.prompt_ended(res),
        );
    }

    fn prompt_ended(&self, result: Result<Value, JsonRpcError>) {
        self.journal.end_text();
        let (open_prompts, stop_reason, running_bg, outcome) = {
            let mut g = self.state.lock().unwrap();
            g.open_prompts -= 1;
            let stop = g.stop_reason.clone();
            let outcome = match &result {
                Ok(val) => stop
                    .clone()
                    .unwrap_or_else(|| GrokRecovery::outcome(val.get("stopReason").and_then(Value::as_str))),
                Err(err) => {
                    if err.connection_closed {
                        self.journal.require_reconciliation();
                    }
                    self.journal.line(&format!("[error] {}", err.message));
                    stop.clone().unwrap_or(RunOutcome::Failed { exit_code: 1 })
                }
            };
            if g.routine_outcome.is_none() || outcome != RunOutcome::Succeeded {
                g.routine_outcome = Some(outcome.clone());
            }
            (g.open_prompts, stop, g.activity.running(), outcome)
        };
        if open_prompts <= 0 && outcome == RunOutcome::Succeeded && stop_reason.is_none() && running_bg > 0 {
            self.journal.record(
                TranscriptItemKind::Status,
                &TranscriptService::waiting(running_bg),
            );
        }
        self.finish_if_idle();
    }

    pub(super) fn cancel(self: &Arc<Self>, reason: RunOutcome) {
        if self.journal.is_finished() {
            return;
        }
        let (sid, peer) = {
            let mut g = self.state.lock().unwrap();
            g.stop_reason = Some(reason.clone());
            (g.session_id.clone(), g.peer.clone())
        };
        if sid.is_none() && self.spec.resume.is_none() {
            self.finish(reason, false);
            return;
        }
        if let (Some(sid), Some(peer)) = (sid, peer) {
            peer.notify("session/cancel", json!({"sessionId": sid}));
        }
        super::spawn_run_timer(self, &self.journal, Duration::from_secs(15), |me| {
            me.journal.record(
                TranscriptItemKind::Status,
                "Grok has not confirmed cancellation; waiting for the native session",
            );
            let r = me.state.lock().unwrap().stop_reason.clone();
            if let Some(r) = r {
                me.cancel(r);
            }
        });
    }

    pub(super) fn fail(&self, result: Result<Value, JsonRpcError>, step: &str) {
        if self.journal.is_finished() {
            return;
        }
        let (reason, unknown) = match result {
            Ok(_) => ("Malformed reply".to_string(), false),
            Err(err) => (
                err.message.clone(),
                self.spec.resume.is_some() && !self.is_absent(&err, step),
            ),
        };
        self.finish(RunOutcome::LaunchFailed(format!("{step}: {reason}")), unknown);
    }

    /// Whether the session to load is gone from Grok, its archive included.
    fn is_absent(&self, err: &JsonRpcError, step: &str) -> bool {
        step == "session/load"
            && err.server_code.as_deref() == Some("FS_NOT_FOUND")
            && self
                .spec
                .resume
                .as_deref()
                .and_then(|s| NativeTranscript::locate(Harness::Grok, s))
                .is_none()
            && Path::new(&self.spec.working_directory).exists()
    }

    /// Ends a run stopped before its prompt was sent: no reply will come to end it later.
    pub(super) fn finish_stopped(&self) -> bool {
        let reason = self.state.lock().unwrap().stop_reason.clone();
        let Some(reason) = reason else {
            return false;
        };
        self.finish(reason, false);
        true
    }

    /// Ends a run that never got its prompt to Grok.
    pub(super) fn refuse(&self, reason: impl Into<String>) {
        self.finish(RunOutcome::LaunchFailed(reason.into()), false);
    }

    /// Finishes the run and drops its connection; `unknown` when the native session may still work.
    pub(super) fn finish(&self, outcome: RunOutcome, unknown: bool) {
        if unknown {
            self.journal.require_reconciliation();
        }
        let early = std::mem::take(&mut self.state.lock().unwrap().early);
        self.journal.settle_queued(early, unknown, &outcome);
        self.journal.finish(outcome);
        self.disconnect();
    }

    fn connection_lost(&self) {
        if !self.journal.is_finished() {
            let has_session = self.state.lock().unwrap().session_id.is_some() || self.spec.resume.is_some();
            self.finish(RunOutcome::Interrupted, has_session);
        }
        // The pipe closed, so the process is ending or gone; reap it either way.
        self.disconnect();
    }

    pub fn disconnect(&self) {
        let (peer, child) = {
            let mut g = self.state.lock().unwrap();
            (g.peer.take(), g.child.take())
        };
        if let Some(p) = peer {
            p.close();
        }
        if let Some(c) = child {
            rota_platform::terminate_child_detached(c, super::CHILD_TERM_GRACE);
        }
    }
}

impl RunControl for GrokAcpRun {
    fn stop(&self) {
        if let Some(me) = self.this.upgrade() {
            me.cancel(RunOutcome::Cancelled);
        }
    }

    fn send(&self, message: &str) {
        if self.journal.is_finished() {
            self.journal.undelivered(message);
            return;
        }
        self.journal.record(TranscriptItemKind::User, message);
        let sid = {
            let mut g = self.state.lock().unwrap();
            match (g.session_id.clone(), g.loading) {
                (Some(sid), false) => Some(sid),
                _ => {
                    g.early.push(message.to_string());
                    None
                }
            }
        };
        // Through prompt so its reply closes the prompt like the routine's own.
        if let Some(sid) = sid {
            self.prompt(message, &sid);
        }
    }
}
