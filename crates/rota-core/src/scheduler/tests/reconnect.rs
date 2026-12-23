use std::path::PathBuf;

use uuid::Uuid;

use super::Harnessed;
use crate::model::{Harness, RunOutcome};
use crate::runners::DurableStream;
use crate::storage::RunLease;

#[test]
fn messages_lost_with_the_connection_reach_the_reconnected_session() {
    let h = Harnessed::new();
    h.sched.set_online_flag(true);
    h.routine("agent", "0 9 * * *", Harness::Codex);
    let record = h.sched.run_now("agent").unwrap();
    let events = h.launcher.events(0);
    (events.session)("native-1".to_string());
    (events.reconciliation_required)();

    (events.undelivered)("Why so long?".to_string());
    (events.finished)(RunOutcome::Interrupted);
    (events.undelivered)("Still there?".to_string());

    assert_eq!(
        h.launcher.launches(),
        1,
        "no turn starts beside a native session that may still be working"
    );
    assert!(!h.sched.can_delete(&h.stored("agent", record.id)));

    h.set_clock("2026-10-09T09:05:00Z");
    h.sched.reconcile_pending();

    assert_eq!(h.launcher.launches(), 2);
    assert!(h.launcher.specs.lock().unwrap()[1].adopt);
    assert_eq!(
        h.launcher.control(1).sent.lock().unwrap().clone(),
        vec!["Why so long?".to_string(), "Still there?".to_string()]
    );
}

/// Fires what a runner reports when its connection drops while the native session may still work.
fn lose_session(h: &Harnessed, launch: usize) {
    let events = h.launcher.events(launch);
    (events.session)("native-1".to_string());
    (events.reconciliation_required)();
    (events.finished)(RunOutcome::Interrupted);
}

#[test]
fn a_session_whose_logs_were_moved_names_their_folder_once_and_reconnects_when_they_return() {
    let h = Harnessed::new();
    h.sched.set_online_flag(true);
    h.routine("agent", "0 9 * * *", Harness::Antigravity);
    let record = h.sched.run_now("agent").unwrap();
    lose_session(&h, 0);

    let log = PathBuf::from(h.stored("agent", record.id).log_path.unwrap());
    let folder = log.parent().unwrap().to_string_lossy().into_owned();
    let error = h.sched.last_error().unwrap();
    assert!(error.contains(&folder), "{error}");

    h.sched.set_last_error(None);
    h.set_clock("2026-10-09T09:05:00Z");
    h.sched.reconcile_pending();
    assert_eq!(h.sched.last_error(), None, "a retry does not repeat the error");
    assert_eq!(h.launcher.launches(), 1, "nothing to reconnect to yet");
    assert_eq!(h.stored("agent", record.id).outcome, RunOutcome::Interrupted);

    let streams = DurableStream::folder(&log);
    std::fs::create_dir_all(&streams).unwrap();
    let stream = Uuid::new_v4().to_string();
    std::fs::write(streams.join(format!("{stream}.jsonl")), "").unwrap();
    RunLease::save_pid(std::process::id() as i32, &log, stream).unwrap();
    h.set_clock("2026-10-09T09:10:00Z");
    h.sched.reconcile_pending();
    assert_eq!(h.launcher.launches(), 2);
    assert!(h.launcher.specs.lock().unwrap()[1].adopt);
}

#[test]
fn a_session_lost_again_on_every_retry_reports_it_once() {
    let h = Harnessed::new();
    h.sched.set_online_flag(true);
    h.routine("agent", "0 9 * * *", Harness::Codex);
    h.sched.run_now("agent").unwrap();
    lose_session(&h, 0);
    assert!(h.sched.last_error().is_some());

    h.sched.set_last_error(None);
    h.set_clock("2026-10-09T09:05:00Z");
    h.sched.reconcile_pending();
    assert_eq!(h.launcher.launches(), 2);
    lose_session(&h, 1);

    assert_eq!(h.sched.last_error(), None);
}

#[test]
fn only_a_warned_user_deletes_a_session_whose_logs_are_gone_and_its_routine_runs_again() {
    let h = Harnessed::new();
    h.sched.set_online_flag(true);
    h.routine("agent", "0 9 * * *", Harness::Antigravity);
    let record = h.sched.run_now("agent").unwrap();
    lose_session(&h, 0);
    assert_eq!(h.stored("agent", record.id).logs_missing, Some(true));

    let refused = h.sched.delete_session(record.id).unwrap_err();
    assert!(refused.contains("may still be working"), "{refused}");
    assert!(
        h.sched.run_now("agent").is_err(),
        "the lost session holds its routine"
    );

    let stale = h.stored("agent", record.id);
    h.sched.delete_lost_session(record.id).unwrap();
    h.sched.reserve_unverified(&stale);
    h.set_clock("2026-10-09T09:05:00Z");
    h.sched.reconcile_pending();
    assert!(h.sched.records_for("agent").is_empty());
    h.sched.run_now("agent").unwrap();
}

#[test]
fn a_session_rota_can_still_reconnect_to_is_not_deleted_as_lost() {
    let h = Harnessed::new();
    h.routine("agent", "0 9 * * *", Harness::Codex);
    let record = h.sched.run_now("agent").unwrap();
    assert!(h.sched.delete_lost_session(record.id).is_err());
    lose_session(&h, 0);

    assert!(h.sched.delete_lost_session(record.id).is_err());
    assert_eq!(h.stored("agent", record.id).logs_missing, None);
}
