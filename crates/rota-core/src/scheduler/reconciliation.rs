//! Reconnecting to native sessions whose state Rota lost: a session waits, refusing deletes and
//! reruns, until Rota adopts it again, and the messages its lost connection held back follow.

use std::path::Path;

use jiff::Timestamp;
use uuid::Uuid;

use crate::model::{LaunchMode, RunRecord};
use crate::runners::DurableStream;
use crate::scheduler::Scheduler;
use crate::scheduler::persistence::EditScope;
use crate::storage::RunLease;

impl Scheduler {
    pub(crate) fn refresh_surviving_sessions(&self) {
        let candidates: Vec<(Uuid, RunRecord)> = self
            .state
            .lock()
            .unwrap()
            .surviving_sessions
            .iter()
            .map(|(k, v)| (*k, v.clone()))
            .collect();
        let mut dead = Vec::new();
        for (id, rec) in candidates {
            if rec.needs_reconciliation != Some(true) && !self.still_running(&rec) {
                dead.push(id);
            }
        }
        if !dead.is_empty() {
            let mut g = self.state.lock().unwrap();
            for id in dead {
                g.surviving_sessions.remove(&id);
            }
        }
    }

    /// Holds the session's routine until it reconnects. Edits the stored copy, so a session deleted
    /// meanwhile stays deleted.
    pub(crate) fn reserve_unverified(&self, record: &RunRecord) {
        let missing = Self::logs_missing(record);
        let edited = self.edit_record(record.id, Some(&record.routine_id), EditScope::Any, |rec| {
            // A failed attempt to reconnect may have stored its own outcome.
            rec.outcome = record.outcome.clone();
            rec.ended_at = record.ended_at;
            rec.needs_reconciliation = Some(true);
            rec.logs_missing = missing.then_some(true);
            true
        });
        let Some((updated, _)) = edited else {
            return;
        };
        let retry_at = Timestamp::from_second(self.now().as_second() + Self::RETRY_DELAY_SECS)
            .unwrap_or_else(|_| self.now());
        let problem = if missing {
            self.missing_logs_problem(&updated)
        } else {
            "The native session state is unknown. Rota will check it before starting another run.".to_string()
        };
        let mut g = self.state.lock().unwrap();
        g.reconciliation_retry.insert(updated.id, retry_at);
        if g.reconciliation_told.get(&updated.id) != Some(&problem) {
            Self::LOG.warning(&format!("{}: {problem}", updated.routine_id));
            g.reconciliation_told.insert(updated.id, problem.clone());
            g.last_error = Some(problem);
        }
        g.surviving_sessions.insert(updated.id, updated);
    }

    /// Whether the files reconnecting depends on are gone, for example after an app cleaner moved
    /// them to the Trash.
    pub(crate) fn logs_missing(record: &RunRecord) -> bool {
        let Some(log) = record.log_path.as_deref().map(Path::new) else {
            return false;
        };
        match record.effective_launch_mode() {
            LaunchMode::ClaudeStream | LaunchMode::AntigravityStream => !DurableStream::restorable(log),
            LaunchMode::Terminal(_) => RunLease::read(log).is_none(),
            // These reconnect through the harness's service, its own archive or a screen.
            LaunchMode::ClaudeInteractive
            | LaunchMode::CodexDaemon
            | LaunchMode::GrokAcp
            | LaunchMode::PiRpc
            | LaunchMode::Screen => false,
        }
    }

    fn missing_logs_problem(&self, record: &RunRecord) -> String {
        let name = self
            .routine(&record.routine_id)
            .map_or_else(|| record.routine_id.clone(), |routine| routine.name);
        let folder = record
            .log_path
            .as_deref()
            .and_then(|path| Path::new(path).parent())
            .unwrap_or(Path::new(""));
        format!(
            "Rota lost track of a session of \"{name}\": its log files were deleted or moved. \
Put them back in {}, for example from the Trash, and Rota will reconnect. \
Or delete the session to let the routine run again.",
            folder.display()
        )
    }

    pub(crate) fn reconcile_native(&self, record: &RunRecord) {
        // An attempt without the files can only fail, and would leave an empty log in their place.
        if Self::logs_missing(record) {
            self.reserve_unverified(record);
            return;
        }
        {
            let mut g = self.state.lock().unwrap();
            g.surviving_sessions.remove(&record.id);
            g.reconciliation_retry.remove(&record.id);
        }
        if self.adopt_interrupted(record) {
            self.deliver_held_messages(record);
        } else {
            self.reserve_unverified(record);
        }
    }

    pub(crate) fn hold_for_reconnect(&self, run_id: Uuid, messages: impl IntoIterator<Item = String>) {
        self.state
            .lock()
            .unwrap()
            .reconnect_messages
            .entry(run_id)
            .or_default()
            .extend(messages);
    }

    /// Sends the messages a lost connection held back into the reconnected session.
    fn deliver_held_messages(&self, adopted: &RunRecord) {
        let Some(messages) = self.state.lock().unwrap().reconnect_messages.remove(&adopted.id) else {
            return;
        };
        for message in messages {
            let delivered = self
                .current_record_in(adopted.id, Some(&adopted.routine_id))
                .is_some_and(|record| self.deliver_message(&message, &record, |_| {}));
            if !delivered {
                Self::LOG.error(&format!(
                    "{}: a message held during reconnection could not be delivered",
                    adopted.routine_id
                ));
            }
        }
    }

    pub(crate) fn reconcile_pending(&self) {
        if !self.is_online() {
            return;
        }
        let now = self.now();
        let due: Vec<RunRecord> = {
            let g = self.state.lock().unwrap();
            g.surviving_sessions
                .values()
                .filter(|r| {
                    r.needs_reconciliation == Some(true)
                        && !g.active.contains_key(&r.id)
                        && g.reconciliation_retry
                            .get(&r.id)
                            .is_none_or(|&retry_at| retry_at <= now)
                })
                .cloned()
                .collect()
        };
        for rec in due {
            // Already reserved and reported; nothing changes until the files return.
            if rec.logs_missing == Some(true) && Self::logs_missing(&rec) {
                continue;
            }
            self.reconcile_native(&rec);
        }
    }
}
