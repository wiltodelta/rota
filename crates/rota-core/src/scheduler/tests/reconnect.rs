use super::Harnessed;
use crate::model::{Harness, RunOutcome};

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
