use std::sync::Arc;

use uuid::Uuid;

use crate::model::{QuestionAnswer, RunOutcome, RunRecord, RunTrigger, SessionConfiguration, TerminalState};
use crate::runners::RunEvents;
use crate::scheduler::Scheduler;
use crate::scheduler::persistence::EditScope;

impl Scheduler {
    pub const FAILURES_BEFORE_PAUSE: usize = 5;

    pub(crate) fn build_events(&self, record: &RunRecord, launch_id: Uuid) -> RunEvents {
        let run_id = record.id;
        let routine_id = record.routine_id.clone();

        let w_sess = self.self_weak.clone();
        let w_fin = self.self_weak.clone();
        let w_cfg = self.self_weak.clone();
        let rid_cfg = routine_id.clone();
        let w_q = self.self_weak.clone();
        let w_qr = self.self_weak.clone();
        let w_ts = self.self_weak.clone();
        let w_ti = self.self_weak.clone();
        let w_late = self.self_weak.clone();
        let rid_late = routine_id;
        let w_prov = self.self_weak.clone();
        let w_rec = self.self_weak.clone();

        RunEvents {
            session: Arc::new(move |session| {
                if let Some(s) = w_sess.upgrade()
                    && s.is_current_launch(run_id, launch_id)
                {
                    s.attach_session(&session, run_id);
                }
            }),
            finished: Arc::new(move |outcome| {
                if let Some(s) = w_fin.upgrade()
                    && s.is_current_launch(run_id, launch_id)
                {
                    s.finish_run(run_id, outcome);
                }
            }),
            configuration: Arc::new(move |cfg| {
                if let Some(s) = w_cfg.upgrade()
                    && s.is_current_launch(run_id, launch_id)
                {
                    s.update_configuration(cfg, &rid_cfg, run_id);
                }
            }),
            question: Arc::new(move |question, reply| {
                if let Some(s) = w_q.upgrade()
                    && s.is_current_launch(run_id, launch_id)
                {
                    s.receive_question(question, run_id, reply);
                } else {
                    reply(QuestionAnswer::cancel());
                }
            }),
            question_resolved: Arc::new(move |qid| {
                if let Some(s) = w_qr.upgrade()
                    && s.is_current_launch(run_id, launch_id)
                {
                    s.resolve_question(&qid, run_id);
                }
            }),
            terminal_state: Arc::new(move |state| {
                if let Some(s) = w_ts.upgrade()
                    && s.is_current_launch(run_id, launch_id)
                {
                    s.apply_terminal_state(run_id, state);
                }
            }),
            terminal_input: Arc::new(move || {
                if let Some(s) = w_ti.upgrade()
                    && s.is_current_launch(run_id, launch_id)
                {
                    let _ = s.dismiss_attention(run_id);
                }
            }),
            undelivered: Arc::new(move |msg| {
                if let Some(s) = w_late.upgrade() {
                    s.receive_late(&msg, &rid_late, run_id);
                }
            }),
            provenance: Arc::new(move |cli, srv| {
                if let Some(s) = w_prov.upgrade() {
                    s.update_provenance(cli, srv, run_id, launch_id);
                }
            }),
            reconciliation_required: Arc::new(move || {
                if let Some(s) = w_rec.upgrade()
                    && s.is_current_launch(run_id, launch_id)
                {
                    s.mark_reconciliation_required(run_id);
                }
            }),
        }
    }

    fn is_current_launch(&self, run_id: Uuid, launch_id: Uuid) -> bool {
        self.state.lock().unwrap().launch_ids.get(&run_id) == Some(&launch_id)
    }

    pub(crate) fn attach_session(&self, session: &str, run_id: Uuid) {
        self.edit_record(run_id, None, EditScope::Active, |rec| {
            rec.session_id = Some(session.to_string());
            true
        });
    }

    fn apply_terminal_state(&self, run_id: Uuid, state: TerminalState) {
        let now = self.now();
        let changed = self.edit_record(run_id, None, EditScope::Active, |rec| {
            if rec.terminal_state == Some(state) {
                return false;
            }
            rec.updated_at = Some(now);
            rec.terminal_state = Some(state);
            true
        });
        if state == TerminalState::Working && changed.is_some_and(|(_, changed)| changed) {
            let mut g = self.state.lock().unwrap();
            if g.active.contains_key(&run_id) {
                g.run_starts.insert(run_id, now);
            }
        }
    }

    fn mark_reconciliation_required(&self, run_id: Uuid) {
        self.edit_record(run_id, None, EditScope::Active, |rec| {
            rec.needs_reconciliation = Some(true);
            true
        });
    }

    pub(crate) fn finish_run(&self, run_id: Uuid, outcome: RunOutcome) {
        let Some(initial) = self.state.lock().unwrap().active.get(&run_id).cloned() else {
            return;
        };
        let routine_id = initial.routine_id.clone();
        self.cancel_questions(&initial);

        // Take the live copy and leave `active` in one step: an edit racing this finish either
        // lands in the copy saved below or finds the session gone and writes nothing.
        let (mut record, slept, late, quiet) = {
            let mut g = self.state.lock().unwrap();
            let Some(record) = g.active.remove(&run_id) else {
                return;
            };
            g.launch_ids.remove(&run_id);
            g.controls.remove(&run_id);
            g.run_starts.remove(&run_id);
            let slept = g.slept_through.remove(&run_id);
            let late = g.late_messages.remove(&run_id);
            let quiet = g.routines.iter().any(|r| r.id == routine_id && r.quiet);
            (record, slept, late, quiet)
        };
        record.outcome = outcome.clone();
        record.ended_at = Some(self.now());
        // A quiet routine's success needs no look: file it as read unless the agent asked for one.
        if quiet && outcome == RunOutcome::Succeeded && record.attention.is_none() {
            record.read_at = record.ended_at;
        }
        self.save_record(&record);

        let unknown = record.needs_reconciliation == Some(true);
        let resume = if unknown {
            self.reserve_unverified(&record);
            false
        } else {
            self.state.lock().unwrap().reconciliation_told.remove(&run_id);
            self.recover(&record, slept)
        };
        Self::LOG.info(&format!("{routine_id} ended: {}", outcome.title()));
        self.report_run_ended(&record);
        if let Some(messages) = late {
            // The native session may still be working; its messages wait for Rota to reconnect.
            if unknown {
                self.hold_for_reconnect(run_id, messages);
            } else if !self.continue_session(&record, &messages.join("\n\n")) {
                Self::LOG.error(&format!(
                    "{routine_id}: a late message could not continue the session"
                ));
            }
        }
        // Late messages continue the session first; an automatic "Continue" then finds it active.
        if resume {
            self.resume_pending();
        }
    }

    fn receive_late(&self, message: &str, routine_id: &str, run_id: Uuid) {
        {
            let mut g = self.state.lock().unwrap();
            if g.active.contains_key(&run_id) {
                g.late_messages
                    .entry(run_id)
                    .or_default()
                    .push(message.to_string());
                return;
            }
        }
        match self.current_record_in(run_id, Some(routine_id)) {
            Some(record) if record.needs_reconciliation == Some(true) => {
                self.hold_for_reconnect(run_id, [message.to_string()]);
            }
            Some(record)
                if record.outcome != RunOutcome::Running && !self.continue_session(&record, message) =>
            {
                Self::LOG.error(&format!(
                    "{routine_id}: a late message could not continue the session"
                ));
            }
            _ => {}
        }
    }

    /// Tells the user a run ended and pauses its routine after repeated failures. Every ended run
    /// comes through here, including one whose launch failed and so never finished.
    pub(crate) fn report_run_ended(&self, record: &RunRecord) {
        if let (Some(notifier), Some(routine)) = (&self.notifier, self.routine(&record.routine_id)) {
            notifier.run_ended(record, &routine, self.completion_notifications());
        }
        self.pause_after_repeated_failures(&record.routine_id);
    }

    fn pause_after_repeated_failures(&self, routine_id: &str) {
        let Some(routine) = self.routine(routine_id) else {
            return;
        };
        if !routine.enabled {
            return;
        }
        let scheduled: Vec<RunRecord> = self
            .history
            .records(routine_id)
            .into_iter()
            .filter(|r| {
                r.trigger != RunTrigger::Manual
                    && r.terminal_state.is_none()
                    && r.outcome != RunOutcome::Running
                    && !r.is_skip()
            })
            .take(Self::FAILURES_BEFORE_PAUSE)
            .collect();
        if scheduled.len() != Self::FAILURES_BEFORE_PAUSE || !scheduled.iter().all(|r| r.outcome.is_failure())
        {
            return;
        }
        let _ = self.set_enabled(routine_id, false);
        Self::LOG.warning(&format!(
            "{routine_id} paused after {} failures",
            Self::FAILURES_BEFORE_PAUSE
        ));
        if let Some(notifier) = &self.notifier {
            notifier.routine_paused(&routine, Self::FAILURES_BEFORE_PAUSE);
        }
    }

    pub(crate) fn update_configuration(
        &self,
        configuration: SessionConfiguration,
        routine_id: &str,
        run_id: Uuid,
    ) {
        self.edit_record(run_id, None, EditScope::Active, |record| {
            if record.routine_id != routine_id {
                return false;
            }
            let prev = record.clone();
            if let Some(model) = configuration.model {
                if record.reported_model.as_deref() != Some(model.as_str()) {
                    record.reported_model_title = None;
                }
                record.reported_model = Some(model);
            }
            if let Some(title) = configuration.model_title {
                record.reported_model_title = Some(title);
            }
            if let Some(effort) = configuration.effort {
                record.reported_effort = Some(effort);
            }
            if let Some(start) = configuration.from_item {
                let mut marks: Vec<_> = record
                    .configurations
                    .clone()
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|m| m.from_item != start)
                    .collect();
                let mark = record.reported_mark(start);
                if marks.last().is_none_or(|last| !last.labels_like(&mark)) {
                    marks.push(mark);
                }
                record.configurations = Some(marks);
            }
            *record != prev
        });
    }

    fn update_provenance(&self, cli: Option<String>, server: Option<String>, run_id: Uuid, launch_id: Uuid) {
        self.edit_record(run_id, None, EditScope::Any, |record| {
            if record.execution_id != Some(launch_id) {
                return false;
            }
            if let Some(c) = cli {
                record.cli_version = Some(c);
            }
            if let Some(s) = server {
                record.server_version = Some(s);
            }
            true
        });
    }
}
