pub mod editing;
pub mod events;
pub mod handoff;
mod launching;
pub mod messaging;
mod native_sync;
pub mod notifier;
mod persistence;
pub mod questions;
mod reconciliation;
pub mod resilience;
pub mod seams;
pub mod sessions;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};

use jiff::Timestamp;
use rota_platform::{Logger, bundled_helper_path};
use uuid::Uuid;

use crate::model::serde_ext::uppercase_uuid;
use crate::model::{Harness, LaunchMode, QuestionAnswer, Routine, RunOutcome, RunRecord, RunTrigger};
use crate::runners::{ClaudeUserSettings, LaunchSpec, QuestionReplyFn, RoutineLaunching, RunControl};
use crate::storage::{RoutineStore, RunHistory, StorageLocation};

pub use handoff::SessionRestart;
use launching::LaunchReservation;
pub(crate) use launching::StartError;
pub use notifier::{
    SchedulerNotifier, build_routine_added_payload, build_routine_paused_payload, build_run_ended_payload,
    build_session_notified_payload,
};
pub use resilience::{NetworkFailure, ServiceProbe, ServiceProbeFn};
use seams::SchedulerSeams;
pub use seams::{
    ClaudeSettingsFn, ClockFn, HistoryReaderFn, OnlineFn, SessionAliveFn, TerminalOpenerFn,
    TranscriptLookupFn,
};

pub(crate) struct SchedulerState {
    pub routines: Vec<Routine>,
    pub active: HashMap<Uuid, RunRecord>,
    pub surviving_sessions: HashMap<Uuid, RunRecord>,
    pub reconciliation_retry: HashMap<Uuid, Timestamp>,
    /// What each lost session last told the user, so its retries do not repeat it.
    pub reconciliation_told: HashMap<Uuid, String>,
    pub slept_through: HashSet<Uuid>,
    pub pending_resumes: HashMap<Uuid, String>,
    pub pending_reruns: HashMap<String, RunTrigger>,
    pub reruns: HashMap<String, usize>,
    pub retry_scheduled: bool,
    pub opening_terminals: HashSet<Uuid>,
    pub question_deliveries: HashMap<Uuid, HashSet<String>>,
    pub question_replies: HashMap<Uuid, HashMap<String, QuestionReplyFn>>,
    pub hook_answers: HashMap<String, QuestionAnswer>,
    pub controls: HashMap<Uuid, Arc<dyn RunControl>>,
    pub launch_ids: HashMap<Uuid, Uuid>,
    pub run_starts: HashMap<Uuid, Timestamp>,
    pub late_messages: HashMap<Uuid, Vec<String>>,
    /// Messages a lost connection left undelivered, sent once the session is reconnected.
    pub reconnect_messages: HashMap<Uuid, Vec<String>>,
    pub cached_history: HashMap<String, Vec<RunRecord>>,
    pub cached_sessions: Option<Vec<RunRecord>>,
    /// Advances on every history change, so a cache fill that started before it is dropped.
    pub cache_generation: u64,
    /// The generation of each routine's last history change, so the app rereads only that file.
    pub history_revisions: HashMap<String, u64>,
    /// Routines between their "already running" check and their entry in `active`, with the
    /// token of the launch that reserved each.
    pub launching: HashMap<String, Uuid>,
    pub last_error: Option<String>,
    pub executable_overrides: HashMap<Harness, String>,
    pub command_path: Option<String>,
}

/// Owns scheduled routines, active runs, session state, resilience, and control commands.
pub struct Scheduler {
    pub(crate) self_weak: Weak<Self>,
    location: StorageLocation,
    pub(crate) store: RoutineStore,
    pub(crate) history: RunHistory,
    pub(crate) launcher: Arc<dyn RoutineLaunching>,
    pub(crate) notifier: Option<Arc<dyn SchedulerNotifier>>,
    revision: AtomicU64,
    pub(crate) claude_interactive: AtomicBool,
    pub(crate) completion_notifications: AtomicBool,
    pub(crate) online: Arc<AtomicBool>,
    pub(crate) seams: Mutex<SchedulerSeams>,
    pub(crate) state: Mutex<SchedulerState>,
    /// One lock per routine serializing read-modify-write of its `runs/<routine>.json`; taken
    /// before `state`, never under it. The map's own lock is held only to look a lock up.
    pub(crate) history_write: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    pub(crate) native: native_sync::NativeSync,
    /// Serializes writes of `routines.json`; taken before `state`, never under it.
    pub(crate) routines_write: Mutex<()>,
}

impl SchedulerState {
    pub(crate) fn invalidate_history(&mut self, routine_id: &str) {
        self.cached_history.remove(routine_id);
        self.invalidate_sessions();
        self.history_revisions
            .insert(routine_id.to_string(), self.cache_generation);
    }

    pub(crate) fn invalidate_all(&mut self) {
        self.cached_history.clear();
        self.invalidate_sessions();
        for routine in &self.routines {
            self.history_revisions
                .insert(routine.id.clone(), self.cache_generation);
        }
    }

    pub(crate) fn invalidate_sessions(&mut self) {
        self.cache_generation += 1;
        self.cached_sessions = None;
    }
}

impl Scheduler {
    pub(crate) const LOG: Logger = Logger::new("scheduler");

    pub fn new(
        location: StorageLocation,
        launcher: Arc<dyn RoutineLaunching>,
        notifier: Option<Arc<dyn SchedulerNotifier>>,
    ) -> Result<Arc<Self>, String> {
        let store = RoutineStore::new(location.clone());
        let history = RunHistory::new(location.clone());
        let routines = store.load().map_err(|e| format!("Couldn't read routines: {e}"))?;
        let command_path = bundled_helper_path().map(|p| p.to_string_lossy().into_owned());
        let online = Arc::new(AtomicBool::new(true));

        Ok(Arc::new_cyclic(|weak| Self {
            self_weak: weak.clone(),
            location,
            store,
            history,
            launcher,
            notifier,
            revision: AtomicU64::new(1),
            claude_interactive: AtomicBool::new(false),
            completion_notifications: AtomicBool::new(false),
            online,
            seams: Mutex::new(SchedulerSeams::default()),
            state: Mutex::new(SchedulerState {
                routines,
                active: HashMap::new(),
                surviving_sessions: HashMap::new(),
                reconciliation_retry: HashMap::new(),
                reconciliation_told: HashMap::new(),
                slept_through: HashSet::new(),
                pending_resumes: HashMap::new(),
                pending_reruns: HashMap::new(),
                reruns: HashMap::new(),
                retry_scheduled: false,
                opening_terminals: HashSet::new(),
                question_deliveries: HashMap::new(),
                question_replies: HashMap::new(),
                hook_answers: HashMap::new(),
                controls: HashMap::new(),
                launch_ids: HashMap::new(),
                run_starts: HashMap::new(),
                late_messages: HashMap::new(),
                reconnect_messages: HashMap::new(),
                cached_history: HashMap::new(),
                cached_sessions: None,
                cache_generation: 0,
                history_revisions: HashMap::new(),
                launching: HashMap::new(),
                last_error: None,
                executable_overrides: HashMap::new(),
                command_path,
            }),
            history_write: Mutex::new(HashMap::new()),
            native: native_sync::NativeSync::default(),
            routines_write: Mutex::new(()),
        }))
    }

    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    pub(crate) fn bump_revision(&self) {
        let next = self.revision.fetch_add(1, Ordering::AcqRel) + 1;
        if let Some(notifier) = &self.notifier {
            notifier.on_revision_changed(next);
        }
    }

    pub(crate) fn invalidate_caches_and_bump(&self) {
        self.state.lock().unwrap().invalidate_all();
        self.bump_revision();
    }

    pub fn location(&self) -> &StorageLocation {
        &self.location
    }

    pub fn history(&self) -> &RunHistory {
        &self.history
    }

    pub fn last_error(&self) -> Option<String> {
        self.state.lock().unwrap().last_error.clone()
    }

    pub fn routines(&self) -> Vec<Routine> {
        self.state.lock().unwrap().routines.clone()
    }

    pub fn routine(&self, id: &str) -> Option<Routine> {
        self.state
            .lock()
            .unwrap()
            .routines
            .iter()
            .find(|r| r.id == id)
            .cloned()
    }

    pub fn run_now(&self, routine_id: &str) -> Result<RunRecord, String> {
        let Some(routine) = self.routine(routine_id) else {
            return Err(format!("No routine {routine_id}."));
        };
        self.run_routine(&routine, RunTrigger::Manual, true)
    }

    pub fn run_routine(
        &self,
        routine: &Routine,
        trigger: RunTrigger,
        consuming_scheduled_slot: bool,
    ) -> Result<RunRecord, String> {
        Ok(self.launch_routine(routine, trigger, consuming_scheduled_slot)?)
    }

    /// Starts `routine`. The "already running" check and the reservation of the routine are one
    /// step under the state lock, so a tick and `rota run` never launch it twice.
    pub(crate) fn launch_routine(
        &self,
        routine: &Routine,
        trigger: RunTrigger,
        consuming_scheduled_slot: bool,
    ) -> Result<RunRecord, StartError> {
        self.refresh_surviving_sessions();
        let token = Uuid::new_v4();
        {
            let mut g = self.state.lock().unwrap();
            if g.is_busy(&routine.id) {
                return Err(StartError::Refused(format!("{} is already running.", routine.id)));
            }
            if g.has_surviving(&routine.id) {
                let msg =
                    "This routine still has a native session running. Close it before starting another."
                        .to_string();
                g.last_error = Some(msg.clone());
                return Err(StartError::Refused(msg));
            }
            g.launching.insert(routine.id.clone(), token);
        }
        let _reservation = LaunchReservation {
            scheduler: self,
            routine_id: &routine.id,
            token,
        };
        if consuming_scheduled_slot
            && matches!(trigger, RunTrigger::Scheduled | RunTrigger::CatchUp)
            && !self.reserve_scheduled_run(routine)
        {
            return Err(StartError::Refused(
                "This schedule is already complete.".to_string(),
            ));
        }
        let mut record = RunRecord::new(
            routine.id.clone(),
            trigger,
            routine.harness,
            self.now(),
            RunOutcome::Running,
        );
        record.model = routine.model.clone();
        record.effort = routine.effort.clone();
        let log_path = self.history.log_file(&record);
        record.log_path = Some(log_path.to_string_lossy().into_owned());
        let spec = self.build_spec(routine, &record, routine.harness, &routine.prompt, log_path, None);
        let id = record.id;
        self.start_launch_reserved(record.clone(), spec, Some(token))?;
        Ok(self.current_record_in(id, Some(&routine.id)).unwrap_or(record))
    }

    pub(crate) fn build_spec(
        &self,
        routine: &Routine,
        record: &RunRecord,
        harness: Harness,
        prompt: &str,
        log: PathBuf,
        resume: Option<String>,
    ) -> LaunchSpec {
        let settings = if harness == Harness::Claude {
            self.claude_settings()
        } else {
            ClaudeUserSettings::default()
        };
        let mut env = HashMap::new();
        env.insert("ROTA_SESSION".to_string(), uppercase_uuid(record.id));
        env.insert("ROTA_ROUTINE".to_string(), record.routine_id.clone());
        if let Some(cli) = self.state.lock().unwrap().command_path.clone() {
            env.insert("ROTA_CLI".to_string(), cli);
        }
        let mut mode = harness.launch_mode();
        let mut notice = None;
        if harness == Harness::Claude && self.claude_interactive() {
            if settings.trusts(&routine.working_directory) {
                mode = LaunchMode::ClaudeInteractive;
            } else {
                notice = Some(
                    "ran with claude -p: Claude Code has not been trusted in this folder; \
open Claude Code there once and trust it to run interactively, with computer use"
                        .to_string(),
                );
            }
        }
        LaunchSpec {
            executable: self.executable_for(harness),
            prompt: prompt.to_string(),
            arguments: harness.claude_arguments(settings.chrome_by_default, resume.as_deref()),
            working_directory: routine.working_directory.clone(),
            environment: env,
            mode,
            timeout_secs: routine.time_limit_minutes.map(|m| (m * 60) as f64),
            log,
            resume,
            model: record.model.clone(),
            effort: record.effort.clone(),
            notice,
            terminal_transcript: None,
            adopt: false,
        }
    }

    pub(crate) fn start_launch(&self, record: RunRecord, spec: LaunchSpec) -> Result<(), StartError> {
        self.start_launch_reserved(record, spec, None)
    }

    /// Launches `record`; `reservation` is the `launching` token its routine holds until the
    /// record enters `active`.
    fn start_launch_reserved(
        &self,
        mut record: RunRecord,
        spec: LaunchSpec,
        reservation: Option<Uuid>,
    ) -> Result<(), StartError> {
        let now = self.now();
        let id = record.id;
        let launch_id = Uuid::new_v4();
        record.updated_at = Some(now);
        record.launch_mode = Some(spec.mode);
        record.executable_path = Some(spec.executable.clone());
        record.cli_version = None;
        record.server_version = None;
        record.needs_reconciliation = None;
        record.logs_missing = None;
        record.native_offset = None;
        record.read_at = None;
        record.execution_id = Some(launch_id);
        if !spec.adopt {
            record.launched_at = Some(now);
        }

        {
            // Only a reopened chat journal can be the one an import is writing.
            let _native = (spec.resume.is_some() || spec.adopt).then(|| self.native.sources.lock().unwrap());
            let mut g = self.state.lock().unwrap();
            if g.active.contains_key(&id) {
                return Err(StartError::Refused(format!(
                    "{} is already running.",
                    record.routine_id
                )));
            }
            // Checked under the same lock as the insert, so two continuations of one native
            // conversation from different records can never both launch.
            if g.native_conflict(&record) {
                return Err(StartError::Refused(
                    "Native conversation is already active.".to_string(),
                ));
            }
            g.activate(&record, launch_id, now, spec.resume.is_none());
            if reservation.is_some() && g.launching.get(&record.routine_id) == reservation.as_ref() {
                g.launching.remove(&record.routine_id);
            }
            g.invalidate_history(&record.routine_id);
        }
        self.bump_revision();

        let events = self.build_events(&record, launch_id);
        match self.launcher.launch(spec, events) {
            Ok(control) => {
                {
                    let mut g = self.state.lock().unwrap();
                    if g.launch_ids.get(&id) != Some(&launch_id) {
                        return Ok(());
                    }
                    g.controls.insert(id, control);
                }
                // The launch may already have reported the session; save what is live, not the copy.
                self.persist_active(id);
                Self::LOG.info(&format!(
                    "Started {} on {}",
                    uppercase_uuid(id),
                    record.harness.as_str()
                ));
                Ok(())
            }
            Err(err) => {
                let err_msg = err.to_string();
                let still_current = {
                    let mut g = self.state.lock().unwrap();
                    if g.launch_ids.get(&id) == Some(&launch_id) {
                        g.launch_ids.remove(&id);
                        g.run_starts.remove(&id);
                        g.active.remove(&id);
                        g.last_error = Some(err_msg.clone());
                        true
                    } else {
                        false
                    }
                };
                if still_current {
                    record.outcome = RunOutcome::LaunchFailed(err_msg.clone());
                    record.ended_at = Some(self.now());
                    self.save_record(&record);
                    self.report_run_ended(&record);
                }
                Err(StartError::LaunchFailed(err_msg))
            }
        }
    }

    pub fn stop_routine(&self, routine_id: &str) -> Result<Option<RunRecord>, String> {
        if self.routine(routine_id).is_none() {
            return Err(format!("No routine {routine_id}."));
        }
        let active_ids: Vec<Uuid> = self
            .state
            .lock()
            .unwrap()
            .active
            .values()
            .filter(|r| r.routine_id == routine_id)
            .map(|r| r.id)
            .collect();
        if active_ids.is_empty() {
            return Ok(None);
        }
        let mut last = None;
        for id in active_ids {
            if let Ok(rec) = self.stop_session(id) {
                last = Some(rec);
            }
        }
        Ok(last)
    }

    pub fn stop_session(&self, session_id: Uuid) -> Result<RunRecord, String> {
        let (record_opt, ctrl_opt) = {
            let g = self.state.lock().unwrap();
            (
                g.active.get(&session_id).cloned(),
                g.controls.get(&session_id).cloned(),
            )
        };
        if let Some(rec) = &record_opt {
            self.cancel_questions(rec);
        }
        if let Some(ctrl) = ctrl_opt {
            ctrl.stop();
        }
        self.current_record(session_id)
            .or(record_opt)
            .ok_or_else(|| format!("No session {session_id}."))
    }

    pub fn stop_all(&self) {
        let ids: Vec<Uuid> = self.state.lock().unwrap().controls.keys().copied().collect();
        for id in ids {
            let _ = self.stop_session(id);
        }
    }
}
