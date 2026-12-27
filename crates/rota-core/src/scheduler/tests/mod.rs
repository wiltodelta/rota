//! Regression tests for scheduler state shared between runner and control-socket threads.

mod native_sync;
mod quiet;
mod races;
mod reconnect;
mod scheduling;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use jiff::Timestamp;
use jiff::tz::TimeZone;
use rota_platform::NotificationPayload;
use uuid::Uuid;

use crate::model::{Harness, Routine};
use crate::runners::{LaunchError, LaunchSpec, RoutineLaunching, RunControl, RunEvents};
use crate::scheduler::{Scheduler, SchedulerNotifier};
use crate::storage::StorageLocation;

pub(super) type SendHook = Arc<dyn Fn(&str) + Send + Sync>;

pub(super) struct TempDir(pub PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("rota-sched-unit-{}", Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("project")).unwrap();
        Self(dir)
    }

    pub fn project(&self) -> String {
        self.0.join("project").to_string_lossy().into_owned()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Default)]
pub(super) struct FakeControl {
    pub sent: Mutex<Vec<String>>,
    pub on_send: Mutex<Option<SendHook>>,
}

impl RunControl for FakeControl {
    fn stop(&self) {}

    fn send(&self, message: &str) {
        self.sent.lock().unwrap().push(message.to_string());
        let hook = self.on_send.lock().unwrap().clone();
        if let Some(hook) = hook {
            hook(message);
        }
    }
}

#[derive(Default)]
pub(super) struct FakeLauncher {
    pub specs: Mutex<Vec<LaunchSpec>>,
    pub events: Mutex<Vec<RunEvents>>,
    pub controls: Mutex<Vec<Arc<FakeControl>>>,
    pub fail: Mutex<bool>,
}

impl FakeLauncher {
    pub fn events(&self, index: usize) -> RunEvents {
        self.events.lock().unwrap()[index].clone()
    }

    pub fn control(&self, index: usize) -> Arc<FakeControl> {
        Arc::clone(&self.controls.lock().unwrap()[index])
    }

    pub fn launches(&self) -> usize {
        self.specs.lock().unwrap().len()
    }
}

impl RoutineLaunching for FakeLauncher {
    fn launch(&self, spec: LaunchSpec, events: RunEvents) -> Result<Arc<dyn RunControl>, LaunchError> {
        self.specs.lock().unwrap().push(spec);
        if *self.fail.lock().unwrap() {
            return Err(LaunchError::Message("Synthetic launch failure".into()));
        }
        self.events.lock().unwrap().push(events);
        let control = Arc::new(FakeControl::default());
        self.controls.lock().unwrap().push(Arc::clone(&control));
        Ok(control)
    }
}

#[derive(Default)]
pub(super) struct RecordingNotifier {
    pub payloads: Mutex<Vec<NotificationPayload>>,
}

impl SchedulerNotifier for RecordingNotifier {
    fn notify(&self, payload: NotificationPayload) {
        self.payloads.lock().unwrap().push(payload);
    }
}

pub(super) struct Harnessed {
    pub tmp: TempDir,
    pub sched: Arc<Scheduler>,
    pub launcher: Arc<FakeLauncher>,
    pub notifier: Arc<RecordingNotifier>,
    pub clock: Arc<Mutex<Timestamp>>,
}

impl Harnessed {
    pub fn new() -> Self {
        let tmp = TempDir::new();
        let location = StorageLocation::new(tmp.0.join("root"), tmp.0.join("logs"));
        let launcher = Arc::new(FakeLauncher::default());
        let notifier = Arc::new(RecordingNotifier::default());
        let clock = Arc::new(Mutex::new("2026-10-09T09:00:00Z".parse::<Timestamp>().unwrap()));
        let sched = Scheduler::new(location, launcher.clone(), Some(notifier.clone())).unwrap();
        sched.set_time_zone(TimeZone::UTC);
        let clock_ref = Arc::clone(&clock);
        sched.set_clock(Arc::new(move || *clock_ref.lock().unwrap()));
        sched.set_service_probe_sync(|_| true);
        sched.set_session_alive(Arc::new(|_| false));
        Self {
            tmp,
            sched,
            launcher,
            notifier,
            clock,
        }
    }

    pub fn routine(&self, id: &str, schedule: &str, harness: Harness) -> Routine {
        let routine = Routine::new(id, id, self.tmp.project(), schedule, harness, true, "Work");
        self.sched.create_routine(routine).unwrap()
    }

    pub fn set_clock(&self, iso: &str) {
        *self.clock.lock().unwrap() = iso.parse().unwrap();
    }

    pub fn stored(&self, routine_id: &str, id: Uuid) -> crate::model::RunRecord {
        self.sched
            .history
            .records(routine_id)
            .into_iter()
            .find(|r| r.id == id)
            .expect("stored record")
    }
}
