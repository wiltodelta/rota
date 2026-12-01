//! Serialized writes of run history and routines.
//!
//! Runner threads and control-socket threads call the scheduler concurrently. Every
//! read-modify-write of `runs/<routine>.json` holds that routine's `history_write` lock, and every
//! write of `routines.json` holds `routines_write`. Lock order: a write lock first, then `state`;
//! no write lock is taken while `state` is held, at most one routine's history lock is held at a
//! time, and no callback runs under either.

use std::sync::{Arc, Mutex};

use uuid::Uuid;

use crate::model::{Routine, RunOutcome, RunRecord};
use crate::scheduler::Scheduler;

/// Which copy of a session `edit_record` may change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EditScope {
    /// Only the live copy of a running session.
    Active,
    /// The live copy while the session runs, the stored copy once it has finished.
    Any,
}

impl Scheduler {
    /// Saves a whole record. While its session runs, the live copy is written instead, and a
    /// running copy of a session that is no longer active is stale and never overwrites it.
    pub fn save_record(&self, record: &RunRecord) {
        let lock = self.history_lock(&record.routine_id);
        let guard = lock.lock().unwrap();
        let to_write = {
            let g = self.state.lock().unwrap();
            match g.active.get(&record.id) {
                Some(live) => Some(live.clone()),
                None if record.outcome == RunOutcome::Running => None,
                None => Some(record.clone()),
            }
        };
        let Some(to_write) = to_write else {
            return;
        };
        self.write_history(&to_write);
        drop(guard);
        self.bump_revision();
    }

    /// Applies `edit` to the session's current copy and saves it, atomically with respect to
    /// every other history write and to `finish_run`. `edit` returns whether it changed anything;
    /// it runs under the state lock and must only change the record.
    pub(crate) fn edit_record<F>(
        &self,
        id: Uuid,
        routine_id: Option<&str>,
        scope: EditScope,
        edit: F,
    ) -> Option<(RunRecord, bool)>
    where
        F: FnOnce(&mut RunRecord) -> bool,
    {
        // A session never changes routine, so its routine names the lock before the edit reads it.
        let routine_id = match routine_id {
            Some(rid) => rid.to_string(),
            None => {
                let live = self
                    .state
                    .lock()
                    .unwrap()
                    .active
                    .get(&id)
                    .map(|r| r.routine_id.clone());
                match live {
                    Some(rid) => rid,
                    None if scope == EditScope::Active => return None,
                    None => self.stored_record(id, None)?.routine_id,
                }
            }
        };
        let lock = self.history_lock(&routine_id);
        let guard = lock.lock().unwrap();
        let mut g = self.state.lock().unwrap();
        let (record, changed) = if let Some(live) = g.active.get_mut(&id) {
            let changed = edit(live);
            let record = live.clone();
            drop(g);
            (record, changed)
        } else {
            drop(g);
            if scope == EditScope::Active {
                return None;
            }
            let mut stored = self.stored_record(id, Some(&routine_id))?;
            let changed = edit(&mut stored);
            (stored, changed)
        };
        if changed {
            self.write_history(&record);
        }
        drop(guard);
        if changed {
            self.bump_revision();
        }
        Some((record, changed))
    }

    /// Writes the live copy of a running session.
    pub(crate) fn persist_active(&self, id: Uuid) {
        self.edit_record(id, None, EditScope::Active, |_| true);
    }

    /// Runs `body` while no other write of `routine_id`'s history can interleave.
    pub(crate) fn with_history_write<T>(&self, routine_id: &str, body: impl FnOnce() -> T) -> T {
        let lock = self.history_lock(routine_id);
        let _guard = lock.lock().unwrap();
        body()
    }

    /// The lock serializing writes of `routine_id`'s history.
    fn history_lock(&self, routine_id: &str) -> Arc<Mutex<()>> {
        let mut locks = self.history_write.lock().unwrap();
        Arc::clone(locks.entry(routine_id.to_string()).or_default())
    }

    /// The stored copy of `id`, searched in `routine_id`'s history or in every routine's.
    pub(crate) fn stored_record(&self, id: Uuid, routine_id: Option<&str>) -> Option<RunRecord> {
        let routine_ids = match routine_id {
            Some(rid) => vec![rid.to_string()],
            None => self
                .state
                .lock()
                .unwrap()
                .routines
                .iter()
                .map(|r| r.id.clone())
                .collect(),
        };
        routine_ids
            .iter()
            .find_map(|rid| self.history.records(rid).into_iter().find(|r| r.id == id))
    }

    /// Upserts `record`; the caller holds its routine's history lock.
    fn write_history(&self, record: &RunRecord) {
        let err = self.history.upsert(record).err();
        let mut g = self.state.lock().unwrap();
        if let Some(err) = err {
            g.last_error = Some(format!("Could not save run history: {err}"));
        }
        g.invalidate_history(&record.routine_id);
    }

    /// Writes `routines` to `routines.json`; the caller holds `routines_write`.
    pub(crate) fn store_routines(&self, routines: &[Routine]) -> Result<(), String> {
        self.store.save(routines).map_err(|err| {
            let msg = format!("Could not save routines: {err}");
            self.state.lock().unwrap().last_error = Some(msg.clone());
            Self::LOG.error(&msg);
            msg
        })
    }

    /// Applies `edit` to a copy of the routines, saves the copy to `routines.json` and, once saved,
    /// merges into memory only the routines `edit` added, changed or removed, so a field a tick
    /// moved meanwhile on another routine survives. Nothing changes when `edit` or the save fails.
    pub(crate) fn update_routines<T>(
        &self,
        edit: impl FnOnce(&mut Vec<Routine>) -> Result<T, String>,
    ) -> Result<T, String> {
        let writing = self.routines_write.lock().unwrap();
        let before = self.state.lock().unwrap().routines.clone();
        let mut next = before.clone();
        let out = edit(&mut next)?;
        self.store_routines(&next)?;
        let mut g = self.state.lock().unwrap();
        g.routines
            .retain(|r| before.iter().all(|b| b.id != r.id) || next.iter().any(|n| n.id == r.id));
        for routine in &next {
            if before.contains(routine) {
                continue;
            }
            match g.routines.iter().position(|r| r.id == routine.id) {
                Some(pos) => g.routines[pos] = routine.clone(),
                None => g.routines.push(routine.clone()),
            }
        }
        g.invalidate_sessions();
        drop(g);
        drop(writing);
        self.bump_revision();
        Ok(out)
    }

    /// Writes the current in-memory routines, never an earlier copy of them.
    pub(crate) fn persist_routines(&self) {
        let _guard = self.routines_write.lock().unwrap();
        let snapshot = self.state.lock().unwrap().routines.clone();
        let _ = self.store_routines(&snapshot);
    }
}
