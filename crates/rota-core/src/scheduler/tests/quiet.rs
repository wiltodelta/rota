use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;

use super::Harnessed;
use crate::model::{AgentQuestion, Harness, QuestionAnswer, Routine, RunOutcome, RunRecord};
use crate::runners::RunEvents;
use crate::transcript::{RunJournal, TranscriptItemKind, TranscriptJournal};

fn write_transcript(record: &RunRecord, user: &str, agent: &str) {
    let log = PathBuf::from(record.log_path.as_deref().unwrap());
    std::fs::create_dir_all(log.parent().unwrap()).unwrap();
    let out = OpenOptions::new().create(true).append(true).open(&log).unwrap();
    let tj = TranscriptJournal::open(&log, false, 0).unwrap();
    let journal = RunJournal::new(out, RunEvents::new(|_| {}, |_| {}), Some(tj), None);
    journal.record(TranscriptItemKind::User, user);
    journal.record(TranscriptItemKind::Agent, agent);
}

fn quiet_routine(h: &Harnessed, id: &str, harness: Harness) {
    let mut routine = Routine::new(id, id, h.tmp.project(), "0 9 * * *", harness, true, "Work");
    routine.quiet = true;
    h.sched.create_routine(routine).unwrap();
    h.sched.set_completion_notifications(true);
}

#[test]
fn quiet_session_returns_to_normal_after_a_follow_up_message() {
    let h = Harnessed::new();
    quiet_routine(&h, "check", Harness::Codex);

    // First unattended run stays quiet: no notification, filed as read.
    let first = h.sched.run_now("check").unwrap();
    let e0 = h.launcher.events(0);
    (e0.session)("native-1".to_string());
    (e0.finished)(RunOutcome::Succeeded);
    assert!(h.notifier.payloads.lock().unwrap().is_empty());
    let stored = h.stored("check", first.id);
    assert!(!stored.has_user_interaction());
    assert!(!stored.is_unread());

    // Even at the exact same timestamp, replying turns off quiet mode and auto-read for this session.
    h.sched.message_encoded(first.id, "Tell me more").unwrap();
    (h.launcher.events(1).finished)(RunOutcome::Succeeded);
    let stored = h.stored("check", first.id);
    assert!(stored.has_user_interaction());
    assert!(stored.is_unread());
    assert_eq!(h.notifier.payloads.lock().unwrap().len(), 1);

    // A brand-new unattended run of the same quiet routine is still quiet.
    let second = h.sched.run_now("check").unwrap();
    (h.launcher.events(2).finished)(RunOutcome::Succeeded);
    assert!(!h.stored("check", second.id).is_unread());
    assert_eq!(h.notifier.payloads.lock().unwrap().len(), 1);
}

#[test]
fn quiet_session_steered_while_running_is_not_auto_read() {
    let h = Harnessed::new();
    quiet_routine(&h, "check", Harness::Codex);

    let rec = h.sched.run_now("check").unwrap();
    let e0 = h.launcher.events(0);
    (e0.session)("native-1".to_string());
    h.sched.send_message(rec.id, "Also check staging", &[]).unwrap();
    (e0.finished)(RunOutcome::Succeeded);

    let stored = h.stored("check", rec.id);
    assert!(stored.has_user_interaction());
    assert!(stored.is_unread());
    assert_eq!(h.notifier.payloads.lock().unwrap().len(), 1);
}

#[test]
fn quiet_session_with_answered_blocking_or_async_question_becomes_normal() {
    let h = Harnessed::new();
    quiet_routine(&h, "check", Harness::Codex);

    // Blocking RPC question answered while running.
    let first = h.sched.run_now("check").unwrap();
    let e0 = h.launcher.events(0);
    (e0.session)("native-1".to_string());
    let mut blocking = AgentQuestion::new("Approve deploy?");
    blocking.id = "q-block".to_string();
    (e0.question)(blocking, Arc::new(|_| {}));
    h.notifier.payloads.lock().unwrap().clear();
    h.sched
        .answer_question(first.id, "q-block", QuestionAnswer::new("accept", HashMap::new()))
        .unwrap();
    (e0.finished)(RunOutcome::Succeeded);
    assert!(h.stored("check", first.id).has_user_interaction());
    assert!(h.stored("check", first.id).is_unread());
    assert_eq!(h.notifier.payloads.lock().unwrap().len(), 1);

    // Async message-delivered question answered after the turn paused.
    let second = h.sched.run_now("check").unwrap();
    let e1 = h.launcher.events(1);
    (e1.session)("native-2".to_string());
    let mut async_q = AgentQuestion::new("Pick region");
    async_q.id = "q-async".to_string();
    async_q.reply_via_message = Some(true);
    (e1.question)(async_q, Arc::new(|_| {}));
    (e1.finished)(RunOutcome::Succeeded);
    h.notifier.payloads.lock().unwrap().clear();
    h.sched
        .answer_question(
            second.id,
            "q-async",
            QuestionAnswer::new("accept", HashMap::new()),
        )
        .unwrap();
    (h.launcher.events(2).finished)(RunOutcome::Succeeded);
    assert!(h.stored("check", second.id).has_user_interaction());
    assert!(h.stored("check", second.id).is_unread());
    assert_eq!(h.notifier.payloads.lock().unwrap().len(), 1);
}

#[test]
fn quiet_session_with_terminal_input_becomes_normal() {
    let h = Harnessed::new();
    quiet_routine(&h, "check", Harness::Claude);

    let rec = h.sched.run_now("check").unwrap();
    let e0 = h.launcher.events(0);
    (e0.session)("native-1".to_string());
    (e0.terminal_input)();
    (e0.finished)(RunOutcome::Succeeded);

    let stored = h.stored("check", rec.id);
    assert!(stored.has_user_interaction());
    assert!(stored.is_unread());
    assert_eq!(h.notifier.payloads.lock().unwrap().len(), 1);
}

#[test]
fn automatic_resume_does_not_disable_quiet_mode() {
    let h = Harnessed::new();
    quiet_routine(&h, "check", Harness::Codex);

    let rec = h.sched.run_now("check").unwrap();
    let e0 = h.launcher.events(0);
    (e0.session)("native-1".to_string());
    h.sched.system_will_sleep();
    (e0.finished)(RunOutcome::Interrupted);
    // Sleep recovery auto-resumes launch 1; clear the interruption notification before checking success.
    h.notifier.payloads.lock().unwrap().clear();
    assert_eq!(h.launcher.launches(), 2);
    (h.launcher.events(1).finished)(RunOutcome::Succeeded);

    let stored = h.stored("check", rec.id);
    assert!(!stored.has_user_interaction());
    assert!(!stored.is_unread());
    assert!(h.notifier.payloads.lock().unwrap().is_empty());
}

#[test]
fn discussing_a_quiet_shell_run_and_restarting_preserve_interaction_state() {
    let h = Harnessed::new();
    quiet_routine(&h, "sh", Harness::Shell);

    let sh = h.sched.run_now("sh").unwrap();
    let log = PathBuf::from(sh.log_path.as_deref().unwrap());
    std::fs::create_dir_all(log.parent().unwrap()).unwrap();
    std::fs::write(&log, "[you] true\nok\n").unwrap();
    (h.launcher.events(0).finished)(RunOutcome::Succeeded);
    assert!(!h.stored("sh", sh.id).is_unread());
    assert!(h.notifier.payloads.lock().unwrap().is_empty());

    // User asks an agent about the quiet shell run -> discussion is user-initiated, so not quiet.
    let disc = h
        .sched
        .discuss_shell_session(sh.id, Harness::Codex, "Explain this output", None, None)
        .unwrap();
    let e1 = h.launcher.events(1);
    (e1.session)("native-disc".to_string());
    write_transcript(&disc, "Explain this output", "It succeeded.");
    (e1.finished)(RunOutcome::Succeeded);
    assert!(h.stored("sh", disc.id).has_user_interaction());
    assert!(h.stored("sh", disc.id).is_unread());
    assert_eq!(h.notifier.payloads.lock().unwrap().len(), 1);

    // Restarting an interacted session on another harness keeps it non-quiet.
    let restarted = h
        .sched
        .restart_session(disc.id, Harness::Claude, None, None)
        .unwrap();
    (h.launcher.events(2).finished)(RunOutcome::Succeeded);
    assert!(h.stored("sh", restarted.id).has_user_interaction());
    assert!(h.stored("sh", restarted.id).is_unread());
    assert_eq!(h.notifier.payloads.lock().unwrap().len(), 2);
}

#[test]
fn continuing_a_quiet_session_outside_rota_marks_user_interaction() {
    let h = Harnessed::new();
    quiet_routine(&h, "agent", Harness::Claude);
    let native = h.tmp.0.join("native.jsonl");
    let found = native.clone();
    h.sched
        .set_terminal_transcript(Arc::new(move |_, _| found.exists().then(|| found.clone())));

    let rec = h.sched.run_now("agent").unwrap();
    write_transcript(&rec, "Work", "Done");
    h.set_clock("2026-10-09T09:05:00Z");
    let e0 = h.launcher.events(0);
    (e0.session)("native-1".to_string());
    (e0.finished)(RunOutcome::Succeeded);
    assert!(!h.stored("agent", rec.id).has_user_interaction());

    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&native)
        .unwrap();
    writeln!(
        file,
        r#"{{"type":"user","timestamp":"2026-10-09T10:00:00Z","message":{{"role":"user","content":"Outside follow-up"}}}}"#
    )
    .unwrap();
    assert!(h.sched.sync_native(rec.id));
    assert!(h.stored("agent", rec.id).has_user_interaction());
}
