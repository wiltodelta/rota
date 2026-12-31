use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Barrier, Mutex};
use std::thread;

use jiff::Timestamp;

use super::Harnessed;
use crate::model::{Harness, Routine, RunOutcome};
use crate::runners::ClaudeUserSettings;
use crate::storage::RoutineStore;

#[test]
fn launch_failure_consumes_its_slot_instead_of_retrying_every_tick() {
    let h = Harnessed::new();
    h.routine("hourly", "0 * * * *", Harness::Codex);
    *h.launcher.fail.lock().unwrap() = true;

    h.set_clock("2026-10-09T10:00:10Z");
    h.sched.tick();
    h.set_clock("2026-10-09T10:00:40Z");
    h.sched.tick();

    assert_eq!(
        h.launcher.launches(),
        1,
        "a failed launch is not retried on the next tick"
    );
    let records = h.sched.records_for("hourly");
    assert_eq!(records.len(), 1);
    assert!(matches!(records[0].outcome, RunOutcome::LaunchFailed(_)));
    let routine = h.sched.routine("hourly").unwrap();
    assert_eq!(routine.scheduled_run_count, 1);
    assert_eq!(
        routine.next_fire,
        Some("2026-10-09T11:00:00Z".parse::<Timestamp>().unwrap())
    );
}

#[test]
fn launch_failure_completes_a_one_time_schedule() {
    let h = Harnessed::new();
    let mut once = Routine::new("once", "Once", h.tmp.project(), "", Harness::Codex, true, "Work");
    once.repeats = false;
    once.scheduled_at = Some("2026-10-09T10:00:00Z".parse().unwrap());
    h.sched.create_routine(once).unwrap();
    *h.launcher.fail.lock().unwrap() = true;

    h.set_clock("2026-10-09T10:00:10Z");
    h.sched.tick();
    h.sched.tick();

    assert!(h.sched.routine("once").unwrap().is_schedule_complete());
    assert_eq!(h.launcher.launches(), 1);
}

#[test]
fn refused_reservation_keeps_the_due_slot() {
    let h = Harnessed::new();
    h.routine("hourly", "0 * * * *", Harness::Codex);
    let file = h.sched.location().routines_file();
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();

    h.set_clock("2026-10-09T10:00:10Z");
    h.sched.tick();

    assert_eq!(h.launcher.launches(), 0);
    let routine = h.sched.routine("hourly").unwrap();
    assert_eq!(routine.scheduled_run_count, 0);
    assert_eq!(
        routine.next_fire,
        Some("2026-10-09T10:00:00Z".parse::<Timestamp>().unwrap())
    );
}

#[test]
fn concurrent_starts_of_one_routine_launch_it_once() {
    let h = Harnessed::new();
    h.routine("solo", "0 9 * * *", Harness::Claude);
    let entered = Arc::new(Barrier::new(2));
    let release = Arc::new(Barrier::new(2));
    let first = Arc::new(AtomicBool::new(true));
    let (entered_in, release_in) = (Arc::clone(&entered), Arc::clone(&release));
    // Claude settings are read between the "already running" check and the launch.
    h.sched.set_claude_settings_provider(Arc::new(move || {
        if first.swap(false, Ordering::SeqCst) {
            entered_in.wait();
            release_in.wait();
        }
        ClaudeUserSettings::default()
    }));

    let sched = Arc::clone(&h.sched);
    let starter = thread::spawn(move || sched.run_now("solo"));
    entered.wait();
    let second = h.sched.run_now("solo");
    release.wait();
    let first_result = starter.join().unwrap();

    assert!(first_result.is_ok());
    assert!(second.is_err(), "the second start sees the first one in progress");
    assert_eq!(h.launcher.launches(), 1);
}

#[test]
fn tick_never_writes_back_a_stale_routine_list() {
    let h = Harnessed::new();
    // February 31 never comes, so every tick recomputes this routine and saves the list.
    h.routine("never", "0 0 31 2 *", Harness::Shell);
    let created = Arc::new(Mutex::new(Vec::<String>::new()));
    let done = Arc::new(AtomicBool::new(false));

    let ticker = {
        let (sched, done) = (Arc::clone(&h.sched), Arc::clone(&done));
        thread::spawn(move || {
            while !done.load(Ordering::SeqCst) {
                sched.tick();
            }
        })
    };
    let checker = {
        let (created, done) = (Arc::clone(&created), Arc::clone(&done));
        let store = RoutineStore::new(h.sched.location().clone());
        thread::spawn(move || {
            let mut lost = Vec::new();
            while !done.load(Ordering::SeqCst) {
                let expected = created.lock().unwrap().clone();
                let on_disk: Vec<String> = store.load().unwrap().into_iter().map(|r| r.id).collect();
                lost.extend(expected.into_iter().filter(|id| !on_disk.contains(id)));
            }
            lost
        })
    };
    for i in 0..60 {
        let id = format!("r{i}");
        let routine = Routine::new(
            &id,
            &id,
            h.tmp.project(),
            "0 9 * * *",
            Harness::Shell,
            true,
            "true",
        );
        h.sched.create_routine(routine).unwrap();
        created.lock().unwrap().push(id);
    }
    done.store(true, Ordering::SeqCst);
    ticker.join().unwrap();
    let lost = checker.join().unwrap();
    assert!(
        lost.is_empty(),
        "routines vanished from disk after their save: {lost:?}"
    );
}

#[test]
fn late_message_continues_the_session_before_an_automatic_resume() {
    let h = Harnessed::new();
    h.routine("agent", "0 9 * * *", Harness::Codex);
    let record = h.sched.run_now("agent").unwrap();
    let events = h.launcher.events(0);
    (events.session)("native-1".to_string());

    h.sched.system_will_sleep();
    (events.undelivered)("Late question".to_string());
    (events.finished)(RunOutcome::Interrupted);

    assert_eq!(h.launcher.launches(), 2);
    let spec = h.launcher.specs.lock().unwrap().last().cloned().unwrap();
    assert_eq!(spec.prompt, "Late question");
    assert!(h.sched.is_session_active(record.id));
}

#[test]
fn repeated_launch_failures_pause_the_routine() {
    let h = Harnessed::new();
    h.routine("hourly", "0 * * * *", Harness::Codex);
    *h.launcher.fail.lock().unwrap() = true;

    for hour in 10..14 {
        h.set_clock(&format!("2026-10-09T{hour}:00:10Z"));
        h.sched.tick();
    }
    assert!(
        h.sched.routine("hourly").unwrap().enabled,
        "four failures leave it on"
    );

    h.set_clock("2026-10-09T14:00:10Z");
    h.sched.tick();
    assert_eq!(h.launcher.launches(), 5);
    assert!(
        !h.sched.routine("hourly").unwrap().enabled,
        "the fifth failed launch in a row pauses the routine"
    );

    *h.launcher.fail.lock().unwrap() = false;
    h.sched.set_enabled("hourly", true).unwrap();
    h.sched.run_now("hourly").unwrap();
    (h.launcher.events(0).finished)(RunOutcome::Succeeded);
    assert!(
        h.sched.routine("hourly").unwrap().enabled,
        "a manual success leaves a re-enabled routine on"
    );

    *h.launcher.fail.lock().unwrap() = true;
    for hour in 15..19 {
        h.set_clock(&format!("2026-10-09T{hour}:00:10Z"));
        h.sched.tick();
        assert!(
            h.sched.routine("hourly").unwrap().enabled,
            "failures from before it was turned back on do not count"
        );
    }
    h.set_clock("2026-10-09T19:00:10Z");
    h.sched.tick();
    assert!(
        !h.sched.routine("hourly").unwrap().enabled,
        "five new failures pause it again"
    );
}
