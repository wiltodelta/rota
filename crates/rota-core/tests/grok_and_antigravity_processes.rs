#[allow(dead_code)]
mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use common::{ChannelTransport, TempDir, journal, spec};
use rota_core::runners::{
    AntigravityCatalog, AntigravityConfiguration, AntigravityRow, AntigravityRun, GrokAcpRun, GrokRecovery,
    ModelOption,
};
use rota_core::{
    ClaudeDesktopImport, GrokCatalog, Harness, JsonRpcPeer, LaunchMode, NativeTranscript, RunControl,
    RunOutcome,
};
use serde_json::json;

fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("write script");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    path
}

fn read_pid(file: &Path, wait: Duration) -> Option<i32> {
    let deadline = Instant::now() + wait;
    loop {
        if let Some(pid) = std::fs::read_to_string(file)
            .ok()
            .and_then(|t| t.trim().parse().ok())
        {
            return Some(pid);
        }
        if Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// True once `pid` is neither running nor an unreaped zombie of this process.
fn gone(pid: i32, wait: Duration) -> bool {
    let deadline = Instant::now() + wait;
    loop {
        let out = std::process::Command::new("/bin/ps")
            .args(["-o", "stat=", "-p", &pid.to_string()])
            .output()
            .expect("ps");
        if String::from_utf8_lossy(&out.stdout).trim().is_empty() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn kill_leftover(pid: Option<i32>) {
    if let Some(pid) = pid {
        // SAFETY: cleanup of a test-owned process group or process.
        unsafe {
            libc::kill(-pid, libc::SIGKILL);
            libc::kill(pid, libc::SIGKILL);
            libc::waitpid(pid, std::ptr::null_mut(), libc::WNOHANG);
        }
    }
}

/// A message sent during a Grok run was prompted without closing its prompt, so the run
/// never finished and Stop retried forever.
#[test]
fn grok_message_during_run_closes_its_prompt() {
    let dir = TempDir::new("rota-grok-send");
    let spec = spec(dir.path(), Path::new("/usr/bin/false"), LaunchMode::GrokAcp);
    let (journal, finished) = journal(&spec);
    let (client, server_side) = ChannelTransport::pair();
    let server = JsonRpcPeer::new(server_side, true);
    let (prompt_tx, prompt_rx) = mpsc::channel();
    let prompt_tx = Mutex::new(prompt_tx);
    server.set_on_request_async(Arc::new(move |_id, method, _params, reply| {
        match method.as_str() {
            "initialize" => reply(Some(json!({}))),
            "session/new" => reply(Some(json!({"sessionId": "grok-session"}))),
            "session/prompt" => {
                let _ = prompt_tx.lock().unwrap().send(reply);
            }
            _ => reply(None),
        }
    }));
    let run = GrokAcpRun::start(spec, journal, Some(client));
    let routine = prompt_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("routine prompt");
    run.send("One more thing");
    let message = prompt_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("message prompt");
    routine(Some(json!({"stopReason": "end_turn"})));
    message(Some(json!({"stopReason": "end_turn"})));
    let outcome = finished.recv_timeout(Duration::from_secs(5));
    assert_eq!(outcome.ok(), Some(RunOutcome::Succeeded));
}

/// Stop while a continued session loaded left the run open: no prompt was sent, so nothing ended it.
#[test]
fn grok_stop_while_loading_finishes_and_reports_the_queued_message() {
    let dir = TempDir::new("rota-grok-load");
    let mut spec = spec(dir.path(), Path::new("/usr/bin/false"), LaunchMode::GrokAcp);
    spec.resume = Some("rota-test-absent-session".into());
    let log = spec.log.clone();
    let (journal, finished) = journal(&spec);
    let (client, server_side) = ChannelTransport::pair();
    let server = JsonRpcPeer::new(server_side, true);
    let (load_tx, load_rx) = mpsc::channel();
    let load_tx = Mutex::new(load_tx);
    let prompted = Arc::new(Mutex::new(false));
    let saw_prompt = Arc::clone(&prompted);
    server.set_on_request_async(Arc::new(move |_id, method, _params, reply| {
        match method.as_str() {
            "initialize" => reply(Some(json!({}))),
            "session/load" => load_tx.lock().unwrap().send(reply).unwrap(),
            "session/prompt" => *saw_prompt.lock().unwrap() = true,
            _ => reply(None),
        }
    }));
    let run = GrokAcpRun::start(spec, journal, Some(client));
    let load = load_rx.recv_timeout(Duration::from_secs(5)).expect("load");
    run.send("One more thing");
    run.stop();
    load(Some(json!({})));
    assert_eq!(
        finished.recv_timeout(Duration::from_secs(5)).ok(),
        Some(RunOutcome::Cancelled)
    );
    assert!(!*prompted.lock().unwrap());
    let text = std::fs::read_to_string(log).unwrap();
    assert!(text.contains("message not delivered"), "{text}");
}

const FAKE_GROK: &str = r#"
import json, os, sys, time
open(sys.argv[1], "w").write(str(os.getpid()))
def send(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()
for line in sys.stdin:
    msg = json.loads(line)
    method = msg.get("method")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": msg["id"], "result": {}})
    elif method == "session/new":
        send({"jsonrpc": "2.0", "id": msg["id"], "result": {"sessionId": "s1"}})
    elif method == "session/prompt":
        send({"jsonrpc": "2.0", "method": "_x.ai/queue/changed",
              "params": {"sessionId": "s1", "runningPromptId": "p2", "entries": []}})
        send({"jsonrpc": "2.0", "id": msg["id"], "result": {"stopReason": "end_turn"}})
        time.sleep(0.3)
        sys.exit(0)
"#;

/// When Grok's pipe closed, the run finished but never reaped the process: a zombie.
#[test]
fn grok_connection_loss_reaps_the_process() {
    let dir = TempDir::new("rota-grok-lost");
    let pid_file = dir.path().join("pid");
    // Answers until a prompt succeeds while another prompt still runs, then exits: only the
    // closed pipe can end that run.
    let server = dir.path().join("grok.py");
    std::fs::write(&server, FAKE_GROK).unwrap();
    let body = format!(
        "exec /usr/bin/python3 '{}' '{}'",
        server.display(),
        pid_file.display()
    );
    let fake = script(dir.path(), "grok", &body);
    let spec = spec(dir.path(), &fake, LaunchMode::GrokAcp);
    let (journal, finished) = journal(&spec);
    let _run = GrokAcpRun::start(spec, journal, None);
    let outcome = finished.recv_timeout(Duration::from_secs(20));
    assert_eq!(outcome.ok(), Some(RunOutcome::Interrupted));
    let pid = read_pid(&pid_file, Duration::from_secs(1)).expect("fake grok pid");
    let reaped = gone(pid, Duration::from_secs(5));
    kill_leftover(Some(pid));
    assert!(reaped, "grok process {pid} was left unreaped");
}

/// A Stop before the worker stored the child finished the run, then the worker spawned Grok
/// anyway and left it running.
#[test]
fn grok_stop_during_startup_ends_the_process() {
    let dir = TempDir::new("rota-grok-stop");
    let pid_file = dir.path().join("pid");
    let body = format!("echo $$ > '{}'\nwhile :; do sleep 0.1; done", pid_file.display());
    let fake = script(dir.path(), "grok", &body);
    let spec = spec(dir.path(), &fake, LaunchMode::GrokAcp);
    let (journal, finished) = journal(&spec);
    let run = GrokAcpRun::start(spec, journal, None);
    run.stop();
    assert_eq!(
        finished.recv_timeout(Duration::from_secs(5)).ok(),
        Some(RunOutcome::Cancelled)
    );
    let pid = read_pid(&pid_file, Duration::from_secs(5));
    let ended = pid.is_none_or(|p| gone(p, Duration::from_secs(8)));
    kill_leftover(pid);
    assert!(ended, "Grok started after Stop kept running as {pid:?}");
}

/// Probe children got SIGKILL, so a CLI never ran its TERM cleanup.
#[test]
fn grok_catalog_probe_terminates_with_sigterm() {
    let dir = TempDir::new("rota-grok-probe");
    let marker = dir.path().join("term");
    let body = format!(
        "trap 'echo term > \"{}\"; exit 0' TERM\nwhile :; do sleep 0.05; done",
        marker.display()
    );
    let fake = script(dir.path(), "grok", &body);
    let models = GrokCatalog::read(&fake.to_string_lossy(), Duration::from_millis(1500));
    assert!(models.is_none());
    // The probe is reaped in the background once the read returns.
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let mut text = String::new();
    while std::time::Instant::now() < deadline {
        text = std::fs::read_to_string(&marker).unwrap_or_default();
        if !text.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(text.trim(), "term", "the probe must receive SIGTERM first");
}

/// Stop while the run read agy's configuration was dropped, and agy then ran to completion.
#[test]
fn antigravity_stop_during_startup_is_honored() {
    let dir = TempDir::new("rota-agy-stop");
    let pid_file = dir.path().join("pid");
    let body = format!(
        "if [ \"$1\" = \"-p\" ]; then sleep 1; exit 1; fi\necho $$ > '{}'\nwhile :; do sleep 0.1; done",
        pid_file.display()
    );
    let fake = script(dir.path(), "agy", &body);
    let spec = spec(dir.path(), &fake, LaunchMode::AntigravityStream);
    let log = spec.log.clone();
    let (journal, finished) = journal(&spec);
    let run = AntigravityRun::start(spec, journal).expect("start agy");
    std::thread::sleep(Duration::from_millis(200));
    run.send("One more thing");
    run.stop();
    let outcome = finished.recv_timeout(Duration::from_secs(15));
    let pid = read_pid(&pid_file, Duration::from_millis(100));
    let ended = pid.is_none_or(|p| gone(p, Duration::from_secs(5)));
    kill_leftover(pid);
    assert_eq!(outcome.ok(), Some(RunOutcome::Cancelled));
    assert!(ended, "agy kept running after Stop as {pid:?}");
    let text = std::fs::read_to_string(log).unwrap();
    assert!(text.contains("message not delivered"), "{text}");
}

/// A message queued behind the turn vanished when agy exited without a result.
#[test]
fn antigravity_exit_reports_the_queued_message() {
    let dir = TempDir::new("rota-agy-queued");
    let fake = script(
        dir.path(),
        "agy",
        "if [ \"$1\" = \"-p\" ]; then exit 1; fi\nread line\nexit 3",
    );
    let spec = spec(dir.path(), &fake, LaunchMode::AntigravityStream);
    let log = spec.log.clone();
    let (journal, finished) = journal(&spec);
    let run = AntigravityRun::start(spec, journal).expect("start agy");
    run.send("One more thing");
    assert_eq!(
        finished.recv_timeout(Duration::from_secs(20)).ok(),
        Some(RunOutcome::Failed { exit_code: 3 })
    );
    let text = std::fs::read_to_string(log).unwrap();
    assert!(text.contains("message not delivered"), "{text}");
}

/// Recovery stopped at the first non-UTF-8 line and lost every later update.
#[test]
fn grok_recovery_skips_undecodable_lines() {
    let dir = TempDir::new("rota-grok-recovery");
    let file = dir.path().join("updates.jsonl");
    let done = json!({"params": {"sessionId": "s1", "update": {
        "sessionUpdate": "turn_completed", "stop_reason": "end_turn"}}});
    let mut bytes = b"{\"params\": \"\xff\xfe\"}\n".to_vec();
    bytes.extend(serde_json::to_vec(&done).unwrap());
    bytes.push(b'\n');
    std::fs::write(&file, bytes).unwrap();
    assert_eq!(
        GrokRecovery::load_from(&file, "s1").outcome,
        Some(RunOutcome::Succeeded)
    );
}

fn within<T: Send + 'static>(limit: Duration, work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(work());
    });
    rx.recv_timeout(limit).ok()
}

fn symlink_loops(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    for name in ["l1", "l2", "l3"] {
        std::os::unix::fs::symlink(".", dir.join(name)).unwrap();
    }
}

/// Directory walks followed symlinked directories, so a link back up the tree never ended.
#[test]
fn store_walks_do_not_follow_symlinked_directories() {
    let home = TempDir::new("rota-walk-loop");
    let sessions = home.path().join(".grok/sessions");
    symlink_loops(&sessions);
    let real = sessions.join("group/s1/updates.jsonl");
    std::fs::create_dir_all(real.parent().unwrap()).unwrap();
    std::fs::write(&real, b"{}\n").unwrap();
    let root = home.path().to_path_buf();
    let found = within(Duration::from_secs(10), move || {
        (
            NativeTranscript::locate_in(Harness::Grok, "s1", &root, false),
            NativeTranscript::locate_in(Harness::Grok, "absent", &root, false),
        )
    });
    assert_eq!(found, Some((Some(real), None)), "the session walk must end");

    let claude = home
        .path()
        .join("Library/Application Support/Claude/claude-code-sessions");
    symlink_loops(&claude);
    let tasks = claude.join("a/b/scheduled-tasks.json");
    std::fs::create_dir_all(tasks.parent().unwrap()).unwrap();
    std::fs::write(&tasks, b"{\"scheduledTasks\": []}").unwrap();
    let root = home.path().to_path_buf();
    let located = within(Duration::from_secs(10), move || {
        ClaudeDesktopImport::locate(&root)
    });
    assert_eq!(located, Some(Some(tasks)), "the import walk must end");
}

#[test]
fn antigravity_catalog_handles_orchestrator_and_xhigh_suffix() {
    assert_eq!(
        ModelOption::strip_effort_suffix("Gemini 4 Hydrogen (XHigh)", "xhigh"),
        "Gemini 4 Hydrogen"
    );
    assert_eq!(
        ModelOption::strip_effort_suffix("Orchestrator (Carbon)", ""),
        "Orchestrator (Carbon)"
    );
    assert_eq!(
        ModelOption::strip_effort_suffix("Fixed (Medium)", "medium"),
        "Fixed"
    );

    let orch_rows = [AntigravityRow {
        id: "gemini-pro-orchestrator".into(),
        title: "Orchestrator (Carbon)".into(),
    }];
    let orch = AntigravityCatalog::family(
        "gemini-pro-orchestrator",
        &orch_rows,
        Some(&json!({"id": "gemini-pro-orchestrator", "label": "Orchestrator (Carbon)"})),
        Some(&json!({"adjustable": false})),
        Some("gemini-pro-orchestrator"),
    )
    .expect("fixed Orchestrator without effort key must be accepted");
    assert_eq!(orch.title, "Orchestrator (Carbon)");
    assert!(orch.efforts.is_empty());
    assert!(orch.is_default);

    assert!(
        AntigravityCatalog::family(
            "gemini-pro-orchestrator",
            &orch_rows,
            Some(&json!({"id": "gemini-pro-orchestrator", "label": "Orchestrator (Carbon)", "effort": 42})),
            Some(&json!({"adjustable": false})),
            None,
        )
        .is_none(),
        "non-string effort must be rejected even when not adjustable"
    );
    assert!(
        AntigravityCatalog::family(
            "gemini-pro-orchestrator",
            &orch_rows,
            Some(&json!({"id": "gemini-pro-orchestrator", "label": "Orchestrator (Carbon)", "effort": ""})),
            Some(&json!({"adjustable": false})),
            None,
        )
        .is_none(),
        "empty string effort must be rejected"
    );
    assert!(
        AntigravityCatalog::family(
            "gemini-4-hydrogen",
            &[AntigravityRow {
                id: "gemini-4-hydrogen-xhigh".into(),
                title: "Gemini 4 Hydrogen (XHigh)".into(),
            }],
            Some(&json!({"id": "gemini-4-hydrogen-xhigh", "label": "Gemini 4 Hydrogen (XHigh)"})),
            Some(&json!({"adjustable": true, "available": ["low", "xhigh"]})),
            None,
        )
        .is_none(),
        "adjustable model without effort must be rejected"
    );

    let dir = TempDir::new("rota-agy-cfg");
    let fixture_src =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/fixtures/antigravity-catalog.sh");
    let fixture = dir.path().join("agy-catalog.sh");
    std::fs::copy(&fixture_src, &fixture).expect("copy fixture");
    std::fs::set_permissions(&fixture, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    let (models, complete) = AntigravityCatalog::read_result(fixture.to_str().unwrap());
    assert!(complete, "synthetic antigravity-catalog.sh must complete");
    let ids: Vec<&str> = models.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, vec!["model-a", "fixed", "orchestrator-carbon"]);
    assert_eq!(models[0].efforts, vec!["low", "high", "xhigh"]);
    assert_eq!(models[2].title, "Orchestrator (Carbon)");
    assert!(models[2].efforts.is_empty());

    let mut s = spec(dir.path(), &fixture, LaunchMode::AntigravityStream);
    s.model = Some("model-a".into());
    s.effort = Some("xhigh".into());
    let cfg = AntigravityConfiguration::read(&s).expect("read xhigh config");
    assert_eq!(cfg.model_title.as_deref(), Some("Model A"));
    assert_eq!(cfg.effort.as_deref(), Some("xhigh"));
}
