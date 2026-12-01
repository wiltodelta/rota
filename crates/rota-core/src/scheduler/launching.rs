//! The reservation that makes a routine's "already running" check and its launch one step.

use uuid::Uuid;

use crate::scheduler::Scheduler;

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
