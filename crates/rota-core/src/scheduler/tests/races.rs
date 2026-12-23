use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::thread;

use serde_json::json;

use super::Harnessed;
use crate::model::serde_ext::uppercase_uuid;
use crate::model::{AgentQuestion, Harness, QuestionAnswer, RunOutcome};

#[test]
fn message_save_never_reverts_a_run_that_finished_meanwhile() {
    let h = Harnessed::new();
    h.routine("agent", "0 9 * * *", Harness::Codex);
    let record = h.sched.run_now("agent").unwrap();
    let events = h.launcher.events(0);
    (events.session)("native-1".to_string());
    let finished = Arc::clone(&events.finished);
    *h.launcher.control(0).on_send.lock().unwrap() = Some(Arc::new(move |_| finished(RunOutcome::Succeeded)));

    let _ = h.sched.send_message(record.id, "hello", &[]);

    assert!(!h.sched.is_session_active(record.id));
    assert_eq!(h.stored("agent", record.id).outcome, RunOutcome::Succeeded);
}

#[test]
fn message_save_keeps_a_question_asked_meanwhile() {
    let h = Harnessed::new();
    h.routine("agent", "0 9 * * *", Harness::Codex);
    let record = h.sched.run_now("agent").unwrap();
    let events = h.launcher.events(0);
    (events.session)("native-1".to_string());
    let mut question = AgentQuestion::new("Pick one");
    question.id = "q-1".to_string();
    let ask = Arc::clone(&events.question);
    *h.launcher.control(0).on_send.lock().unwrap() = Some(Arc::new(move |_| {
        ask(question.clone(), Arc::new(|_: QuestionAnswer| {}));
    }));

    h.sched.send_message(record.id, "hello", &[]).unwrap();

    let has_question = |r: &crate::model::RunRecord| {
        r.questions
            .as_ref()
            .is_some_and(|qs| qs.iter().any(|q| q.id == "q-1"))
    };
    assert!(has_question(&h.sched.current_record(record.id).unwrap()));
    assert!(has_question(&h.stored("agent", record.id)));
}

#[test]
fn concurrent_history_writes_lose_no_update() {
    let h = Harnessed::new();
    h.routine("agent", "0 9 * * *", Harness::Codex);
    let mut ids = Vec::new();
    for i in 0..16 {
        h.set_clock(&format!("2026-10-09T{:02}:00:00Z", 9 + i % 12));
        let record = h.sched.run_now("agent").unwrap();
        (h.launcher.events(i).finished)(RunOutcome::Succeeded);
        ids.push(record.id);
    }
    let start = Arc::new(Barrier::new(ids.len()));
    let workers: Vec<_> = ids
        .iter()
        .map(|&id| {
            let (sched, start) = (Arc::clone(&h.sched), Arc::clone(&start));
            thread::spawn(move || {
                start.wait();
                sched.mark_read(id).unwrap();
            })
        })
        .collect();
    for worker in workers {
        worker.join().unwrap();
    }
    let unread: Vec<_> = ids
        .iter()
        .filter(|&&id| h.stored("agent", id).read_at.is_none())
        .collect();
    assert!(unread.is_empty(), "{} read marks were lost", unread.len());
}

#[test]
fn a_history_read_that_raced_a_save_is_not_cached() {
    let h = Harnessed::new();
    h.routine("agent", "0 9 * * *", Harness::Codex);
    let record = h.sched.run_now("agent").unwrap();
    (h.launcher.events(0).finished)(RunOutcome::Succeeded);

    // Phase 1 saves during `records_for`, phase 2 during `all_sessions`.
    let phase = Arc::new(AtomicUsize::new(1));
    let weak = Arc::downgrade(&h.sched);
    let phase_in = Arc::clone(&phase);
    let id = record.id;
    h.sched.set_history_reader(Arc::new(move |history, routine_id| {
        let stale = history.records(routine_id);
        let sched = weak.upgrade().unwrap();
        match phase_in.swap(0, Ordering::SeqCst) {
            1 => drop(sched.mark_read(id).unwrap()),
            2 => drop(sched.mark_unread(id).unwrap()),
            _ => {}
        }
        stale
    }));

    assert!(
        h.sched.records_for("agent")[0].is_unread(),
        "the racing read returns what it read"
    );
    assert!(
        !h.sched.records_for("agent")[0].is_unread(),
        "but is not kept in the cache"
    );

    phase.store(2, Ordering::SeqCst);
    h.sched.invalidate_caches_and_bump();
    assert_eq!(h.sched.unread_and_attention_counts().0, 0);
    assert_eq!(h.sched.unread_and_attention_counts().0, 1);
}

#[test]
fn ending_a_session_drops_the_hook_answers_its_cancellation_left() {
    let h = Harnessed::new();
    h.routine("agent", "0 9 * * *", Harness::Codex);
    let record = h.sched.run_now("agent").unwrap();
    let question = serde_json::to_value(AgentQuestion::new("Allow?")).unwrap();
    let params = json!({"session": uppercase_uuid(record.id), "question": question});
    h.sched
        .question_command("questions.create", params.as_object().unwrap())
        .unwrap();

    (h.launcher.events(0).finished)(RunOutcome::Succeeded);

    assert!(h.sched.state.lock().unwrap().hook_answers.is_empty());
}

#[test]
fn deleting_a_session_whose_agent_outlived_it_names_the_cause() {
    let h = Harnessed::new();
    h.routine("agent", "0 9 * * *", Harness::Claude);
    let record = h.sched.run_now("agent").unwrap();
    let events = h.launcher.events(0);
    (events.session)("0c53b5e0-1375-4868-8ab0-540548f087bf".to_string());
    (events.finished)(RunOutcome::Failed { exit_code: -1 });
    h.sched.set_session_alive(Arc::new(|_| true));

    let refused = h.sched.delete_session(record.id).unwrap_err();
    assert!(refused.contains("still running outside Rota"), "{refused}");

    h.sched.set_session_alive(Arc::new(|_| false));
    h.sched.delete_session(record.id).unwrap();
    assert_eq!(
        h.sched.delete_session(record.id).unwrap_err(),
        "The session is no longer in history."
    );
}

#[test]
fn only_the_changed_routine_gets_a_new_history_revision() {
    let h = Harnessed::new();
    h.routine("first", "0 9 * * *", Harness::Codex);
    h.routine("second", "0 9 * * *", Harness::Codex);
    h.sched.run_now("first").unwrap();
    h.sched.run_now("second").unwrap();
    let before = h.sched.snapshot_maps().history_revisions;

    (h.launcher.events(0).finished)(RunOutcome::Succeeded);

    let after = h.sched.snapshot_maps().history_revisions;
    assert_ne!(after["first"], before["first"]);
    assert_eq!(after["second"], before["second"]);

    h.sched.invalidate_caches_and_bump();
    assert_ne!(
        h.sched.snapshot_maps().history_revisions["second"],
        after["second"]
    );
}
