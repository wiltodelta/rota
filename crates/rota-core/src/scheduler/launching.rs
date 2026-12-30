//! The reservation that makes a routine's "already running" check and its launch one step.

use jiff::Timestamp;
use uuid::Uuid;

use crate::model::RunRecord;
use crate::scheduler::{Scheduler, SchedulerState};

/// Why a session did not start: refused before launching, or launched and failed.
#[derive(Debug)]
pub(crate) enum StartError {
    Refused(String),
    LaunchFailed(String),
}

impl From<StartError> for String {
    fn from(err: StartError) -> Self {
        match err {
            StartError::Refused(msg) | StartError::LaunchFailed(msg) => msg,
        }
    }
}

/// Releases a routine's `launching` mark when its launch ends before reaching `active`.
pub(crate) struct LaunchReservation<'a> {
    pub scheduler: &'a Scheduler,
    pub routine_id: &'a str,
    pub token: Uuid,
}

impl Drop for LaunchReservation<'_> {
    fn drop(&mut self) {
        let mut g = self.scheduler.state.lock().unwrap();
        if g.launching.get(self.routine_id) == Some(&self.token) {
            g.launching.remove(self.routine_id);
        }
    }
}

/// Launch-conflict checks, made under the state lock that also records the launch.
impl SchedulerState {
    /// Records the launch of `record`. It replaces a recovery still queued for the session or, when
    /// the routine runs `afresh`, for the routine, so neither starts again after this run.
    pub(crate) fn activate(&mut self, record: &RunRecord, launch_id: Uuid, now: Timestamp, afresh: bool) {
        self.pending_resumes.remove(&record.id);
        if afresh {
            self.pending_reruns.remove(&record.routine_id);
        }
        self.active.insert(record.id, record.clone());
        self.launch_ids.insert(record.id, launch_id);
        self.run_starts.insert(record.id, now);
    }

    /// Whether `routine_id` runs or is being launched.
    pub(crate) fn is_busy(&self, routine_id: &str) -> bool {
        self.launching.contains_key(routine_id) || self.active.values().any(|r| r.routine_id == routine_id)
    }

    /// Whether another active or surviving record drives `record`'s native conversation.
    pub(crate) fn native_conflict(&self, record: &RunRecord) -> bool {
        let Some(session) = &record.session_id else {
            return false;
        };
        let matches = |other: &RunRecord| {
            other.id != record.id
                && other.harness == record.harness
                && other.session_id.as_ref() == Some(session)
        };
        self.active.values().any(matches) || self.surviving_sessions.values().any(matches)
    }

    /// Whether a native session of `routine_id` outlived Rota or awaits reconciliation.
    pub(crate) fn has_surviving(&self, routine_id: &str) -> bool {
        self.surviving_sessions
            .values()
            .any(|r| r.routine_id == routine_id)
    }
}
