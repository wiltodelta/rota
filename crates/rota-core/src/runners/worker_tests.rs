use std::os::unix::fs::PermissionsExt;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};

use jiff::Timestamp;
use rota_platform::OwnedProcess;
use serde_json::json;

use super::fake_screen_tests::{FakeScreen, journal, journal_text, spec};
use crate::model::{QuestionAnswer, RunOutcome};
use crate::runners::{
    ClaudeDialog, ClaudeDialogBridge, ClaudeInteractiveRun, QuestionReplyFn, RunControl, RunEvents,
    ScreenRun, SerialWorker, TerminalRun,
};

const PROMPT: Duration = Duration::from_millis(300);
const SESSION: &str = "5ca1ab1e-0000-4000-8000-000000000000";

fn events() -> RunEvents {
    RunEvents::new(|_| {}, |_| {})
}

fn claude_run(fake: &FakeScreen) -> Arc<ClaudeInteractiveRun> {
    let run = starting_claude_run(fake);
    run.take_input();
    run
}

/// A run whose Claude has not written to its transcript yet.
fn starting_claude_run(fake: &FakeScreen) -> Arc<ClaudeInteractiveRun> {
    let journal = journal(&fake.dir, events());
    ClaudeInteractiveRun::new_for_test(spec(&fake.dir), journal, SESSION, &fake.dir, Arc::new(|| 0.0))
}

#[test]
fn claude_types_an_early_message_once_it_takes_input() {
    let fake = FakeScreen::new(0.0);
    let run = starting_claude_run(&fake);
    let transcript = fake.dir.join("native.jsonl");
    std::fs::write(&transcript, b"").unwrap();
    run.state.lock().unwrap().transcript = Some(transcript.clone());

    run.send("first");
    run.send("second");
    run.read_transcript();
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        fake.commands().is_empty(),
        "nothing is typed into a starting Claude"
    );

    std::fs::write(&transcript, b"{\"type\":\"mode\"}\n").unwrap();
    run.read_transcript();
    let calls = fake.wait_for(Duration::from_secs(15), |c| c.len() >= 4);
    let typed: String = calls
        .iter()
        .map(|(_, a)| a.split_once("|stuff|").unwrap().1)
        .collect();
    assert_eq!(typed, "\x1B[200~first\x1B[201~\r\x1B[200~second\x1B[201~\r");
}

#[test]
fn claude_says_an_early_message_was_not_delivered_when_it_never_starts() {
    let fake = FakeScreen::new(0.0);
    let run = starting_claude_run(&fake);
    run.send("hello");
    run.finish(1);
    assert!(journal_text(&fake.dir).contains("message not delivered"));
    assert!(fake.commands().is_empty());
}

#[test]
fn claude_stop_keeps_an_early_message_from_being_typed() {
    let fake = FakeScreen::new(0.0);
    let run = starting_claude_run(&fake);
    run.send("hello");
    run.stop();
    run.take_input();
    let calls = fake.wait_for(Duration::from_secs(15), |c| {
        c.iter().any(|(_, a)| a.ends_with("-X|quit"))
    });
    assert!(!calls.iter().any(|(_, a)| a.contains("hello")), "{calls:?}");
    run.finish(0);
    assert!(journal_text(&fake.dir).contains("message not delivered"));
}

#[test]
fn claude_send_and_stop_return_at_once_and_type_in_order() {
    let mut fake = FakeScreen::new(1.0);
    let run = claude_run(&fake);
    let name = ClaudeInteractiveRun::screen_name(SESSION);
    let root = fake.process();
    fake.list(root, &name);

    let started = Instant::now();
    run.send("hello");
    run.stop();
    assert!(started.elapsed() < PROMPT, "took {:?}", started.elapsed());

    let calls = fake.wait_for(Duration::from_secs(15), |c| {
        c.iter().any(|(_, a)| a.ends_with("-X|quit"))
    });
    let args: Vec<&str> = calls.iter().map(|(_, a)| a.as_str()).collect();
    assert_eq!(
        args,
        vec![
            format!("-S|{name}|-p|0|-X|stuff|\x1B[200~hello\x1B[201~"),
            format!("-S|{name}|-p|0|-X|stuff|\r"),
            format!("-S|{name}|-p|0|-X|stuff|\x1B"),
            format!("-S|{root}.{name}|-X|quit"),
        ]
    );
}

#[test]
fn claude_long_message_is_typed_whole_in_pieces_screen_accepts() {
    let fake = FakeScreen::new(0.0);
    let run = claude_run(&fake);
    let message = "\u{43f}\u{440}\u{438}\u{432}\u{435}\u{442} ".repeat(300);
    run.send(&message);

    let calls = fake.wait_for(Duration::from_secs(15), |c| {
        c.iter().any(|(_, a)| a.ends_with("|stuff|\r"))
    });
    let pieces: Vec<&str> = calls
        .iter()
        .map(|(_, a)| a.split_once("|stuff|").unwrap().1)
        .collect();
    assert!(pieces.iter().all(|p| p.len() <= 700), "screen drops longer text");
    assert_eq!(pieces.concat(), format!("\x1B[200~{message}\x1B[201~\r"));
}

#[test]
fn claude_stop_before_the_launch_starts_nothing() {
    let fake = FakeScreen::new(0.0);
    let run = claude_run(&fake);
    run.stop();
    let launching = Arc::clone(&run);
    std::thread::spawn(move || launching.launch_worker());

    assert!(run.journal.wait_finished(Duration::from_secs(15)));
    assert!(journal_text(&fake.dir).contains("Stopped after"));
    assert!(!fake.commands().iter().any(|(_, a)| a.contains("-dmS")));
}

#[test]
fn claude_stop_racing_the_launch_ends_the_new_screen() {
    let mut fake = FakeScreen::new(0.0);
    let run = claude_run(&fake);
    let name = ClaudeInteractiveRun::screen_name(SESSION);
    let launching = Arc::clone(&run);
    std::thread::spawn(move || launching.launch_worker());
    fake.wait_for(Duration::from_secs(15), |c| {
        c.iter().any(|(_, a)| a.contains("-dmS"))
    });
    run.stop();
    // Stop looks for a screen before the new one is listed.
    fake.wait_for(Duration::from_secs(15), |c| {
        c.iter().any(|(_, a)| a.ends_with("-X|quit"))
    });
    let root = fake.process();
    fake.list(root, &name);

    let quit = format!("-S|{root}.{name}|-X|quit");
    let calls = fake.wait_for(Duration::from_secs(15), |c| c.iter().any(|(_, a)| *a == quit));
    assert!(calls.iter().any(|(_, a)| *a == quit), "{calls:?}");
}

#[test]
fn claude_exit_quit_spares_a_finished_run_and_a_later_screen() {
    let mut fake = FakeScreen::new(0.0);
    let name = ClaudeInteractiveRun::screen_name(SESSION);
    let own = fake.process();
    let later = fake.process();
    fake.list(later, &name);

    let finished = claude_run(&fake);
    finished.state.lock().unwrap().screen = OwnedProcess::capture(own);
    finished.quit_after_exit(Duration::from_millis(100));
    finished.journal.finish(RunOutcome::Interrupted);
    std::thread::sleep(Duration::from_millis(600));
    assert!(fake.commands().is_empty(), "a finished run quits nothing");

    let running = claude_run(&fake);
    running.state.lock().unwrap().screen = OwnedProcess::capture(own);
    running.quit_after_exit(Duration::from_millis(100));
    let calls = fake.wait_for(Duration::from_secs(5), |c| !c.is_empty());
    let args: Vec<&str> = calls.iter().map(|(_, a)| a.as_str()).collect();
    assert_eq!(
        args,
        vec![format!("-S|{own}.{name}|-X|quit")],
        "never the later screen"
    );
}

#[test]
fn terminal_stop_types_ctrl_c_then_quits_after_grace() {
    let fake = FakeScreen::new(0.5);
    let transcript = fake.dir.join("native.jsonl");
    std::fs::write(&transcript, b"").unwrap();
    let name = "rota-terminal-test";
    let run = TerminalRun::new_for_test(name, &fake.dir, transcript, journal(&fake.dir, events()));

    let started = Instant::now();
    run.stop();
    assert!(started.elapsed() < PROMPT, "took {:?}", started.elapsed());

    let calls = fake.wait_for(Duration::from_secs(10), |c| c.len() >= 2);
    let args: Vec<&str> = calls.iter().map(|(_, a)| a.as_str()).collect();
    assert_eq!(
        args,
        vec![format!("-S|{name}|-X|stuff|\x03"), format!("-S|{name}|-X|quit")]
    );
    let grace = calls[1].0 - calls[0].0;
    assert!(
        grace >= TerminalRun::INTERRUPT_GRACE.as_secs_f64() - 0.6,
        "quit {grace} s after Ctrl-C"
    );
}

#[test]
fn screen_stop_returns_at_once() {
    let fake = FakeScreen::new(1.0);
    let name = "rota-worker-test";
    let run = ScreenRun::new_for_test(name, &fake.dir, journal(&fake.dir, events()));

    let started = Instant::now();
    run.stop();
    assert!(started.elapsed() < PROMPT, "took {:?}", started.elapsed());
    let calls = fake.wait_for(Duration::from_secs(10), |c| !c.is_empty());
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].1, format!("-S|{name}|-X|quit"));
}

#[test]
fn dialog_answer_runs_off_the_caller_and_reports_a_closed_dialog() {
    let fake = FakeScreen::new(0.0);
    let reply: Arc<Mutex<Option<QuestionReplyFn>>> = Arc::default();
    let mut events = events();
    let captured = Arc::clone(&reply);
    events.question = Arc::new(move |_, answer| *captured.lock().unwrap() = Some(answer));
    let journal = journal(&fake.dir, events);
    let typed: Arc<Mutex<Vec<String>>> = Arc::default();
    let typed_by = Arc::clone(&typed);
    let bridge = ClaudeDialogBridge::with_screen(
        "rota-claude-test",
        SESSION,
        &fake.dir,
        journal,
        Arc::new(SerialWorker::default()),
        Some(Arc::new(|| {
            std::thread::sleep(Duration::from_millis(500));
            Some(ClaudeDialog {
                prompt: vec!["Allow?".into()],
                options: vec!["Yes".into(), "No".into()],
                selected: 0,
                numbered: true,
            })
        })),
        Some(Arc::new(move |keys: &str| {
            typed_by.lock().unwrap().push(keys.to_string())
        })),
    );
    let shown = json!({"hook_event_name": "Notification", "message": "Allow?"});
    std::fs::write(&bridge.file, format!("{shown}\n")).unwrap();
    bridge.poll();
    let answer = reply.lock().unwrap().clone().expect("the dialog was asked");

    let started = Instant::now();
    answer(QuestionAnswer {
        action: "Maybe".into(),
        values: Default::default(),
    });
    assert!(started.elapsed() < PROMPT, "took {:?}", started.elapsed());

    let deadline = Instant::now() + Duration::from_secs(5);
    while !journal_text(&fake.dir).contains("Rota typed nothing") && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(journal_text(&fake.dir).contains("Rota typed nothing"));
    assert!(typed.lock().unwrap().is_empty());
}

#[test]
fn adoption_skips_entries_up_to_the_log_change_within_its_second() {
    let fake = FakeScreen::new(0.0);
    let run = claude_run(&fake);
    let second: i64 = 1_796_000_000;
    let at = |ms: i64| {
        Timestamp::from_millisecond(second * 1000 + ms)
            .unwrap()
            .to_string()
    };
    let log = std::fs::File::options().write(true).open(&run.spec.log).unwrap();
    log.set_modified(UNIX_EPOCH + Duration::from_millis(second as u64 * 1000 + 600))
        .unwrap();
    let shown = format!("{}\n", json!({"type": "system", "timestamp": at(200)}));
    let unseen = format!("{}\n", json!({"type": "system", "timestamp": at(900)}));

    let start = run.replay_before_log(format!("{shown}{unseen}").as_bytes());
    assert_eq!(
        start,
        shown.len(),
        "the entry after the log change is still shown once"
    );
}

#[test]
fn question_marker_file_is_private() {
    let fake = FakeScreen::new(0.0);
    let path = fake.dir.join("marker.dialog");
    ClaudeDialog::append_question_marker(true, Some(&path.to_string_lossy()));
    let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
}
