#[allow(dead_code)]
mod common;

use std::collections::HashMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use common::TempDir;
use rota_core::runners::{AntigravityRun, GrokAcpRun, GrokRecovery};
use rota_core::{
    ClaudeDesktopImport, GrokCatalog, Harness, JsonRpcPeer, LaunchMode, LaunchSpec, MessageTransport,
    NativeTranscript, RunControl, RunEvents, RunJournal, RunOutcome,
};
use serde_json::json;

struct ChannelTransport {
    tx: Mutex<Option<mpsc::Sender<Vec<u8>>>>,
    rx_slot: Mutex<Option<mpsc::Receiver<Vec<u8>>>>,
}

impl ChannelTransport {
    fn pair() -> (Arc<Self>, Arc<Self>) {
        let (tx_ab, rx_ab) = mpsc::channel();
        let (tx_ba, rx_ba) = mpsc::channel();
        let side = |tx, rx| {
            Arc::new(Self {
                tx: Mutex::new(Some(tx)),
                rx_slot: Mutex::new(Some(rx)),
            })
        };
        (side(tx_ab, rx_ba), side(tx_ba, rx_ab))
    }
}

impl MessageTransport for ChannelTransport {
    fn set_handlers(
        &self,
        on_message: Arc<dyn Fn(Vec<u8>) + Send + Sync>,
        on_close: Arc<dyn Fn() + Send + Sync>,
    ) {
        if let Some(rx) = self.rx_slot.lock().unwrap().take() {
            std::thread::spawn(move || {
                while let Ok(msg) = rx.recv() {
                    on_message(msg);
                }
                on_close();
            });
        }
    }

    fn send(&self, message: &[u8]) {
        if let Some(tx) = self.tx.lock().unwrap().as_ref() {
            let _ = tx.send(message.to_vec());
        }
    }

    fn close(&self) {
        let _ = self.tx.lock().unwrap().take();
    }
}

fn spec(dir: &Path, executable: &Path, mode: LaunchMode) -> LaunchSpec {
    let log = dir.join("session.log");
    std::fs::write(&log, b"").expect("create log");
    LaunchSpec {
        executable: executable.to_string_lossy().into_owned(),
        prompt: "Work".into(),
        arguments: Vec::new(),
        working_directory: dir.to_string_lossy().into_owned(),
        environment: HashMap::new(),
        mode,
        timeout_secs: None,
        log,
        resume: None,
        model: None,
        effort: None,
        notice: None,
        terminal_transcript: None,
        adopt: false,
    }
}

fn journal(spec: &LaunchSpec) -> (Arc<RunJournal>, mpsc::Receiver<RunOutcome>) {
    let (tx, rx) = mpsc::channel();
    let tx = Mutex::new(tx);
    let events = RunEvents::new(
        |_| {},
        move |o| {
            let _ = tx.lock().unwrap().send(o);
        },
    );
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(&spec.log)
        .expect("open log");
    (RunJournal::new(file, events, None, None), rx)
}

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
    let (journal, finished) = journal(&spec);
    let run = AntigravityRun::start(spec, journal).expect("start agy");
    std::thread::sleep(Duration::from_millis(200));
    run.stop();
    let outcome = finished.recv_timeout(Duration::from_secs(15));
    let pid = read_pid(&pid_file, Duration::from_millis(100));
    let ended = pid.is_none_or(|p| gone(p, Duration::from_secs(5)));
    kill_leftover(pid);
    assert_eq!(outcome.ok(), Some(RunOutcome::Cancelled));
    assert!(ended, "agy kept running after Stop as {pid:?}");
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
