use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::sync::Arc;
use std::time::Duration;

use rota_platform::OwnedProcess;
use serde_json::Value;

use crate::model::{RunOutcome, SessionConfiguration};
use crate::runners::{ClaudeInteractiveRun, ClaudeTranscript, ScreenRun, StreamJsonFormatter};
use crate::transcript::{Outgoing, TranscriptItemKind, TranscriptService, take_lines};

impl ClaudeInteractiveRun {
    /// How long Claude may take to leave after `/exit` before its screen is quit.
    const EXIT_GRACE: Duration = Duration::from_secs(15);

    pub(super) fn poll_loop(self: Arc<Self>) {
        loop {
            if self.journal.is_finished() {
                return;
            }
            self.read_effort();
            self.read_transcript();
            self.dialogs.poll();

            let stopping_alive = self
                .state
                .lock()
                .unwrap()
                .stopping
                .iter()
                .any(OwnedProcess::exists);
            if !stopping_alive {
                let status = self
                    .exit_status()
                    .or_else(|| (!ScreenRun::alive(&self.name)).then(|| self.exit_status().unwrap_or(-1)));
                if let Some(st) = status {
                    self.finish(st);
                    return;
                }
            }

            let now_up = (self.uptime)();
            let should_exit = {
                let mut g = self.state.lock().unwrap();
                let stalled = g.errored_at.is_some_and(|t| now_up - t >= Self::STALL_GRACE_SECS);
                if (g.turn_ended || stalled)
                    && g.unanswered == 0
                    && g.background.is_empty()
                    && !g.exiting
                    && g.stop_reason.is_none()
                {
                    g.exiting = true;
                    true
                } else {
                    false
                }
            };
            if should_exit {
                ScreenRun::type_keys(&self.name, "/exit");
                ScreenRun::type_keys(&self.name, "\r");
                self.quit_after_exit(Self::EXIT_GRACE);
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    }

    /// Quits the screen if Claude has not left `delay` after `/exit`, unless the run has finished:
    /// a Continue by then has a new screen under the same name.
    pub(super) fn quit_after_exit(self: &Arc<Self>, delay: Duration) {
        let root = self.state.lock().unwrap().screen;
        let weak = Arc::downgrade(self);
        self.worker.run_after(delay, move || {
            if let Some(run) = weak.upgrade()
                && !run.journal.is_finished()
            {
                run.quit_screen(root);
            }
        });
    }

    /// Claude reads its input from now on: types the messages that waited for it.
    pub(super) fn take_input(&self) {
        {
            let mut g = self.state.lock().unwrap();
            if g.takes_input || g.stop_reason.is_some() {
                return;
            }
            g.takes_input = true;
        }
        self.on_worker(|run| run.type_queued());
    }

    pub(super) fn type_queued(&self) {
        let messages = {
            let mut g = self.state.lock().unwrap();
            if !g.takes_input {
                return;
            }
            std::mem::take(&mut g.queued)
        };
        for message in messages {
            ScreenRun::type_keys(&self.name, &format!("\x1B[200~{message}\x1B[201~"));
            ScreenRun::type_keys(&self.name, "\r");
        }
    }

    /// Finishes the run, settling the messages it never typed.
    pub(super) fn conclude(&self, outcome: RunOutcome) {
        let queued = {
            let mut g = self.state.lock().unwrap();
            g.exiting = true;
            std::mem::take(&mut g.queued)
        };
        self.journal.settle_queued(queued, false, &outcome);
        self.journal.finish(outcome);
    }

    pub(super) fn read_effort(&self) {
        let Ok(raw) = std::fs::read_to_string(&self.effort_file) else {
            return;
        };
        let trimmed = raw.trim();
        if matches!(trimmed, "low" | "medium" | "high" | "xhigh" | "max") {
            self.journal.configure(SessionConfiguration::new(
                None,
                Some(trimmed.to_string()),
                None,
                None,
            ));
        }
    }

    pub(super) fn read_transcript(&self) {
        let (path, offset) = {
            let mut g = self.state.lock().unwrap();
            if g.transcript.is_none() {
                g.transcript = Self::transcript_file(&self.session);
            }
            let Some(p) = g.transcript.clone() else {
                return;
            };
            (p, g.offset)
        };
        let Ok(mut file) = File::open(&path) else {
            return;
        };
        let _ = file.seek(SeekFrom::Start(offset));
        let mut buf = Vec::new();
        let _ = file.read_to_end(&mut buf);
        if buf.is_empty() {
            return;
        }
        let lines = {
            let mut g = self.state.lock().unwrap();
            g.offset += buf.len() as u64;
            g.partial.extend_from_slice(&buf);
            take_lines(&mut g.partial)
        };
        if !lines.is_empty() {
            self.take_input();
        }
        for line in lines {
            self.handle_entry(&line);
        }
    }

    pub(super) fn restore_state(&self, entry: &ClaudeTranscript) {
        let mut g = self.state.lock().unwrap();
        match entry {
            ClaudeTranscript::User(_) | ClaudeTranscript::Queued(_) => g.turn_ended = false,
            ClaudeTranscript::Service(text) => {
                let tasks = TranscriptService::task_ids(text);
                if !tasks.is_empty() {
                    g.turn_ended = false;
                }
                for t in tasks {
                    g.background.remove(&t);
                }
            }
            ClaudeTranscript::Background { id, running } => {
                if *running {
                    g.background.insert(id.clone());
                } else {
                    g.background.remove(id);
                }
            }
            ClaudeTranscript::TurnEnded => g.turn_ended = true,
            ClaudeTranscript::Assistant { .. } | ClaudeTranscript::ApiError(_) => {
                g.turn_ended = false;
            }
            ClaudeTranscript::Compacted | ClaudeTranscript::Other => {}
        }
    }

    fn record_user_entry(&self, text: &str, check_initial_prompt: bool) {
        let from_terminal = {
            let mut g = self.state.lock().unwrap();
            if check_initial_prompt {
                let is_initial = g.prompt_pending && Outgoing::same_text(text, &self.spec.prompt);
                g.prompt_pending = false;
                if is_initial {
                    return;
                }
            }
            let from_terminal = g.unanswered == 0;
            g.unanswered = g.unanswered.saturating_sub(1);
            from_terminal
        };
        self.journal.record(TranscriptItemKind::User, text);
        if from_terminal {
            self.journal.terminal_input();
        }
    }

    pub fn handle_entry(&self, data: &[u8]) {
        let obj = serde_json::from_slice::<Value>(data).ok();
        let entry = obj
            .as_ref()
            .map_or(ClaudeTranscript::Other, ClaudeTranscript::read_entry);
        self.restore_state(&entry);
        {
            let now_up = (self.uptime)();
            let mut g = self.state.lock().unwrap();
            match entry {
                ClaudeTranscript::ApiError(_) => g.errored_at = Some(now_up),
                // Bookkeeping and tool results show Claude still busy: the silence starts again.
                ClaudeTranscript::Compacted | ClaudeTranscript::Other => {
                    if g.errored_at.is_some() {
                        g.errored_at = Some(now_up);
                    }
                }
                _ => g.errored_at = None,
            }
        }
        if let Some(o) = &obj {
            self.dialogs.track(o, entry.moves_on());
        }
        match entry {
            ClaudeTranscript::User(text) => self.record_user_entry(&text, true),
            ClaudeTranscript::Queued(text) => self.record_user_entry(&text, false),
            ClaudeTranscript::Assistant { model, items } => {
                let write_header = {
                    let mut g = self.state.lock().unwrap();
                    if !items.is_empty() {
                        g.failed = false;
                    }
                    if !g.header_written && model.is_some() {
                        g.header_written = true;
                        true
                    } else {
                        false
                    }
                };
                self.journal
                    .configure(SessionConfiguration::new(model.clone(), None, None, None));
                if write_header && let Some(m) = &model {
                    self.journal.line(&format!("[session started, {m}]"));
                }
                for item in items {
                    self.journal.record(item.kind, &item.text);
                }
            }
            ClaudeTranscript::Service(text) => {
                self.journal.record(TranscriptItemKind::Status, &text);
            }
            ClaudeTranscript::Compacted => {
                self.journal
                    .record(TranscriptItemKind::Status, TranscriptService::COMPACTED);
            }
            ClaudeTranscript::ApiError(text) => {
                self.state.lock().unwrap().failed = true;
                self.journal.line(&format!("[error] {text}"));
            }
            ClaudeTranscript::TurnEnded => {
                let bg = self.state.lock().unwrap().background.len();
                if bg > 0 {
                    self.journal
                        .record(TranscriptItemKind::Status, &TranscriptService::waiting(bg));
                }
            }
            ClaudeTranscript::Background { .. } | ClaudeTranscript::Other => {
                for item in StreamJsonFormatter::items(data) {
                    self.journal.record(item.kind, &item.text);
                }
            }
        }
    }
}
