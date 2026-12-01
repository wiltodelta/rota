//! Rota runs for days, so a descriptor kept per request eventually exhausts the process limit,
//! and every spawn then fails. These tests lower process-wide limits, so they serialize.

use std::collections::HashMap;
use std::fs::File;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rota_core::{
    ControlClient, ControlServer, RunEvents, RunJournal, RunOutcome, ScreenRun, TranscriptItemKind,
    TranscriptJournal,
};
use serde_json::json;
use uuid::Uuid;

static SERIAL: Mutex<()> = Mutex::new(());

fn open_descriptors() -> usize {
    std::fs::read_dir("/dev/fd").map(Iterator::count).unwrap_or(0)
}

#[test]
fn control_server_releases_each_finished_connection() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let short = &Uuid::new_v4().simple().to_string()[..8];
    let socket = std::env::temp_dir().join(format!("rota-fd-{short}.sock"));
    let handle = ControlServer::start(socket.clone(), Arc::new(|_, _| Ok(json!({})))).unwrap();
    ControlClient::call("ping", json!({}), &socket, Duration::from_secs(2)).unwrap();
    let baseline = open_descriptors();

    for _ in 0..200 {
        ControlClient::call("ping", json!({}), &socket, Duration::from_secs(2)).unwrap();
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    while open_descriptors() > baseline + 5 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    let after = open_descriptors();
    handle.stop();

    assert!(
        after <= baseline + 5,
        "200 finished requests left {} descriptors open",
        after.saturating_sub(baseline)
    );
}

#[test]
fn screen_session_stays_alive_when_screen_cannot_run() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let short = &Uuid::new_v4().simple().to_string()[..8];
    let name = format!("rota-test-{short}");
    let script = std::env::temp_dir().join(format!("{name}.zsh"));
    std::fs::write(&script, "sleep 60\n").unwrap();
    let tmp = std::env::temp_dir().to_string_lossy().into_owned();
    ScreenRun::launch_detached(&name, &script, &tmp, &HashMap::new(), false).unwrap();
    assert!(ScreenRun::alive(&name));

    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) };
    let lowered = libc::rlimit {
        rlim_cur: (open_descriptors() + 8) as libc::rlim_t,
        ..limit
    };
    unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &lowered) };
    let mut hog = Vec::new();
    while let Ok(file) = File::open("/dev/null") {
        hog.push(file);
    }
    let alive_while_exhausted = ScreenRun::alive(&name);
    drop(hog);
    unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &limit) };

    let alive_while_running = ScreenRun::alive(&name);
    ScreenRun::terminate(&name);
    let _ = std::fs::remove_file(&script);

    assert!(
        alive_while_exhausted,
        "a failed `screen -ls` must not end a live session"
    );
    assert!(alive_while_running);
    assert!(!ScreenRun::alive(&name));
}

#[test]
fn finished_journal_releases_log_and_chat_descriptors() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("rota-fd-journal-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let baseline = open_descriptors();

    let mut journals = Vec::new();
    for idx in 0..20 {
        let log = dir.join(format!("run-{idx}.log"));
        let output = File::create(&log).unwrap();
        let transcript = TranscriptJournal::open(&log, false, 0).unwrap();
        let journal = RunJournal::new(output, RunEvents::new(|_| {}, |_| {}), Some(transcript), None);
        journal.record(TranscriptItemKind::Agent, "Hello");
        journal.finish(RunOutcome::Succeeded);
        journal.record(TranscriptItemKind::Agent, "After finish");
        journal.text("late chunk", TranscriptItemKind::Agent, None);
        journal.end_text();
        journal.line("late line");
        journals.push(journal);
    }
    let after = open_descriptors();
    let log = std::fs::read_to_string(dir.join("run-0.log")).unwrap();
    drop(journals);
    let _ = std::fs::remove_dir_all(&dir);

    assert!(
        after <= baseline + 2,
        "20 finished journals kept {} descriptors open",
        after.saturating_sub(baseline)
    );
    assert!(log.contains("Hello"));
    assert!(!log.contains("After finish"));
}
