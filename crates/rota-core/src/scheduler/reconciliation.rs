//! Reconnecting to native sessions whose state Rota lost: a session waits, refusing deletes and
//! reruns, until Rota adopts it again, and the messages its lost connection held back follow.

use jiff::Timestamp;
use uuid::Uuid;

use crate::model::RunRecord;
use crate::scheduler::Scheduler;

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

    pub(crate) fn reserve_unverified(&self, record: &RunRecord) {
        let mut updated = record.clone();
        updated.needs_reconciliation = Some(true);
        self.save_record(&updated);
        let retry_at = Timestamp::from_second(self.now().as_second() + Self::RETRY_DELAY_SECS)
            .unwrap_or_else(|_| self.now());
        let mut g = self.state.lock().unwrap();
        g.surviving_sessions.insert(updated.id, updated.clone());
        g.reconciliation_retry.insert(updated.id, retry_at);
        g.last_error = Some(
            "The native session state is unknown. Rota will check it before starting another run."
                .to_string(),
        );
    }

    pub(crate) fn reconcile_native(&self, record: &RunRecord) {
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
            self.reconcile_native(&rec);
        }
    }
}
