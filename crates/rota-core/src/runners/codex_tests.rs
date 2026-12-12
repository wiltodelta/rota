//! Regression tests for `CodexDaemonRun` driven over a scripted in-memory transport.

use std::collections::HashMap;
use std::fs::File;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use uuid::Uuid;

use crate::model::{AgentQuestion, LaunchMode, QuestionAnswer, QuestionReceipt, RunOutcome};
use crate::rpc::{JsonRpcPeer, MessageTransport};
use crate::runners::{CodexDaemonRun, LaunchSpec, RunControl, RunEvents};
use crate::transcript::RunJournal;

type Responder = dyn Fn(&str, &Value) -> Option<Result<Value, String>> + Send + Sync;
type OnMessage = Arc<dyn Fn(Vec<u8>) + Send + Sync>;
type OnClose = Arc<dyn Fn() + Send + Sync>;

/// Answers requests synchronously from `send`, like a peer whose replies are already waiting.
struct FakeTransport {
    responder: Box<Responder>,
    handlers: Mutex<Option<(OnMessage, OnClose)>>,
    methods: Mutex<Vec<String>>,
}

impl FakeTransport {
    fn new(
        responder: impl Fn(&str, &Value) -> Option<Result<Value, String>> + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::new(Self {
            responder: Box::new(responder),
            handlers: Mutex::new(None),
            methods: Mutex::new(Vec::new()),
        })
    }

    fn handlers(&self) -> (OnMessage, OnClose) {
        self.handlers.lock().unwrap().clone().expect("handlers")
    }

    fn notify(&self, method: &str, params: Value) {
        let bytes =
            serde_json::to_vec(&json!({"jsonrpc": "2.0", "method": method, "params": params})).unwrap();
        (self.handlers().0)(bytes);
    }

    fn hang_up(&self) {
        (self.handlers().1)();
    }

    fn saw(&self, method: &str) -> bool {
        self.methods.lock().unwrap().iter().any(|m| m == method)
    }
}

impl MessageTransport for FakeTransport {
    fn set_handlers(&self, on_message: OnMessage, on_close: OnClose) {
        *self.handlers.lock().unwrap() = Some((on_message, on_close));
    }

    fn send(&self, message: &[u8]) {
        let msg: Value = serde_json::from_slice(message).unwrap();
        let Some(method) = msg.get("method").and_then(Value::as_str) else {
            return;
        };
        self.methods.lock().unwrap().push(method.to_string());
        let (Some(id), Some(reply)) = (
            msg.get("id").cloned(),
            (self.responder)(method, msg.get("params").unwrap_or(&Value::Null)),
        ) else {
            return;
        };
        let body = match reply {
            Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
            Err(message) => json!({"jsonrpc": "2.0", "id": id, "error": {"code": -1, "message": message}}),
        };
        (self.handlers().0)(serde_json::to_vec(&body).unwrap());
    }

    fn close(&self) {}
}

struct Harness {
    run: Arc<CodexDaemonRun>,
    transport: Arc<FakeTransport>,
    questions: Arc<Mutex<Vec<AgentQuestion>>>,
    resolved: Arc<Mutex<Vec<String>>>,
    undelivered: Arc<Mutex<Vec<String>>>,
    reconciliations: Arc<Mutex<usize>>,
    finished: mpsc::Receiver<RunOutcome>,
    log: PathBuf,
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.log);
    }
}

impl Harness {
    /// Connects the run; the transport answers `initialize`, so the session starts at once.
    fn attach(&self, proxy: Option<std::process::Child>) {
        let peer = JsonRpcPeer::new(Arc::clone(&self.transport) as Arc<dyn MessageTransport>, false);
        self.run.attach(proxy, peer);
    }
}

fn harness(
    resume: Option<&str>,
    responder: impl Fn(&str, &Value) -> Option<Result<Value, String>> + Send + Sync + 'static,
) -> Harness {
    harness_with_recheck(resume, CodexDaemonRun::CANCEL_RECHECK, responder)
}

fn harness_with_recheck(
    resume: Option<&str>,
    cancel_recheck: Duration,
    responder: impl Fn(&str, &Value) -> Option<Result<Value, String>> + Send + Sync + 'static,
) -> Harness {
    let log = std::env::temp_dir().join(format!("rota-codex-test-{}.log", Uuid::new_v4()));
    let questions = Arc::new(Mutex::new(Vec::new()));
    let resolved = Arc::new(Mutex::new(Vec::new()));
    let (tx, finished) = mpsc::channel();
    let tx = Mutex::new(tx);
    let mut events = RunEvents::new(
        |_| {},
        move |outcome| {
            let _ = tx.lock().unwrap().send(outcome);
        },
    );
    let q = Arc::clone(&questions);
    events.question = Arc::new(move |question, _| q.lock().unwrap().push(question));
    let r = Arc::clone(&resolved);
    events.question_resolved = Arc::new(move |id| r.lock().unwrap().push(id));
    let undelivered = Arc::new(Mutex::new(Vec::new()));
    let u = Arc::clone(&undelivered);
    events.undelivered = Arc::new(move |message| u.lock().unwrap().push(message));
    let reconciliations = Arc::new(Mutex::new(0));
    let rc = Arc::clone(&reconciliations);
    events.reconciliation_required = Arc::new(move || *rc.lock().unwrap() += 1);
    let journal = RunJournal::new(File::create(&log).unwrap(), events, None, None);
    let spec = LaunchSpec {
        executable: "/usr/bin/false".into(),
        prompt: "Do the work".into(),
        arguments: Vec::new(),
        working_directory: std::env::temp_dir().to_string_lossy().into_owned(),
        environment: HashMap::new(),
        mode: LaunchMode::CodexDaemon,
        timeout_secs: None,
        log: log.clone(),
        resume: resume.map(ToOwned::to_owned),
        model: None,
        effort: None,
        notice: None,
        terminal_transcript: None,
        adopt: false,
    };
    let run = CodexDaemonRun::with_cancel_recheck(spec, journal, None, cancel_recheck);
    let transport = FakeTransport::new(move |method, params| match method {
        "initialize" => Some(Ok(json!({}))),
        _ => responder(method, params),
    });
    Harness {
        run,
        transport,
        questions,
        resolved,
        undelivered,
        reconciliations,
        finished,
        log,
    }
}

/// Runs `body` on its own thread so a self-deadlock fails the test instead of hanging it.
fn within(limit: Duration, body: impl FnOnce() + Send + 'static) {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        body();
        let _ = tx.send(());
    });
    rx.recv_timeout(limit)
        .expect("the scenario panicked, deadlocked or never finished");
}

fn eventually(limit: Duration, mut check: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < limit {
        if check() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    check()
}

fn fresh_thread(method: &str, _: &Value) -> Option<Result<Value, String>> {
    match method {
        "thread/start" => Some(Ok(json!({"thread": {"id": "t1", "status": {"type": "idle"}}}))),
        _ => None,
    }
}

fn resumed_thread(turns: Value) -> impl Fn(&str, &Value) -> Option<Result<Value, String>> + Send + Sync {
    move |method, _| match method {
        "turn/interrupt" => Some(Ok(json!({}))),
        "thread/resume" => Some(Ok(json!({"thread": {"id": "t1", "status": {"type": "idle"}}}))),
        "thread/turns/list" => Some(Ok(json!({"data": turns}))),
        _ => None,
    }
}

fn offer_question(h: &Harness) -> AgentQuestion {
    h.transport.notify(
        "item/completed",
        json!({"threadId": "t1", "item": {
            "type": "agentMessage", "id": "q1", "text": "Which one?",
            "questions": [{"title": "Pick", "options": ["a", "b"]}],
        }}),
    );
    let asked = h.questions.lock().unwrap().clone();
    assert_eq!(asked.len(), 1, "the agent's question is asked once");
    asked[0].clone()
}

fn answer(question: &AgentQuestion) -> String {
    let values = HashMap::from([("0".to_string(), vec!["a".to_string()])]);
    QuestionReceipt::message(question, &QuestionAnswer::new("accept", values))
}

#[test]
fn stopping_while_resuming_an_active_turn_interrupts_without_deadlock() {
    within(Duration::from_secs(5), || {
        let h = harness(
            Some("t1"),
            resumed_thread(json!([{"id": "u1", "status": "inProgress", "items": []}])),
        );
        h.run.stop();
        h.attach(None);
        assert!(
            h.transport.saw("turn/interrupt"),
            "the restored turn is interrupted"
        );
        h.transport.notify(
            "turn/completed",
            json!({"threadId": "t1", "turn": {"id": "u1", "status": "interrupted"}}),
        );
        assert_eq!(
            h.finished.recv_timeout(Duration::from_secs(1)),
            Ok(RunOutcome::Cancelled)
        );
    });
}

#[test]
fn restoring_an_archived_session_does_not_deadlock_on_a_synchronous_reply() {
    within(Duration::from_secs(5), || {
        let h = harness(Some("t1"), |method, _| match method {
            "thread/unarchive" => Some(Ok(json!({}))),
            "thread/resume" => Some(Err("session t1 is archived. Unarchive it first.".into())),
            _ => None,
        });
        h.attach(None);
        assert!(h.transport.saw("thread/unarchive"));
        assert_eq!(
            h.transport
                .methods
                .lock()
                .unwrap()
                .iter()
                .filter(|m| *m == "thread/resume")
                .count(),
            2,
            "the resume is retried once after the archive is restored"
        );
    });
}

#[test]
fn only_a_lost_connection_leaves_a_failed_resume_to_reconcile() {
    for (refused, reconciliations) in [(true, 0), (false, 1)] {
        let h = harness(Some("t1"), move |method, _| match method {
            "thread/resume" if refused => Some(Err("failed to load configuration".into())),
            _ => None,
        });
        h.attach(None);
        if !refused {
            h.transport.hang_up();
        }
        assert!(matches!(
            h.finished.recv_timeout(Duration::from_secs(1)),
            Ok(RunOutcome::LaunchFailed(_))
        ));
        assert_eq!(
            *h.reconciliations.lock().unwrap(),
            reconciliations,
            "refused: {refused}"
        );
    }
}

#[test]
fn stopping_while_history_loads_finishes_after_the_recheck() {
    let h = harness_with_recheck(Some("t1"), Duration::from_millis(20), resumed_thread(json!([])));
    h.run.stop();
    h.attach(None);
    assert!(
        !h.transport.saw("turn/start"),
        "a stopped session never starts a turn"
    );
    assert_eq!(
        h.finished.recv_timeout(Duration::from_secs(3)),
        Ok(RunOutcome::Cancelled)
    );
}

#[test]
fn a_lost_connection_holds_an_undelivered_answer_for_the_reconnect() {
    within(Duration::from_secs(5), || {
        let h = harness(None, fresh_thread);
        h.attach(None);
        let question = offer_question(&h);
        let reply = answer(&question);
        h.run.send(&reply);
        h.transport.hang_up();
        assert!(h.finished.recv_timeout(Duration::from_secs(1)).is_ok());
        assert_eq!(h.undelivered.lock().unwrap().clone(), vec![reply]);
        assert_eq!(
            h.questions.lock().unwrap().len(),
            1,
            "the answer goes to the reconnected session, so the question is not asked again"
        );
    });
}

fn active_turn(
    steer: Result<Value, String>,
) -> impl Fn(&str, &Value) -> Option<Result<Value, String>> + Send + Sync {
    move |method, params| match method {
        "turn/start" => Some(Ok(json!({"turn": {"id": "u1"}}))),
        "turn/steer" => Some(steer.clone()),
        _ => fresh_thread(method, params),
    }
}

#[test]
fn steering_an_answer_that_fails_reasks_the_question() {
    within(Duration::from_secs(5), || {
        let h = harness(None, active_turn(Err("no active turn".into())));
        h.attach(None);
        let question = offer_question(&h);
        h.run.send(&answer(&question));
        assert!(h.transport.saw("turn/steer"));
        let asked = h.questions.lock().unwrap().clone();
        assert_eq!(asked.len(), 2, "an undelivered answer reopens the question");
    });
}

#[test]
fn steering_an_answer_that_lands_resolves_the_question() {
    within(Duration::from_secs(5), || {
        let h = harness(None, active_turn(Ok(json!({}))));
        h.attach(None);
        let question = offer_question(&h);
        h.run.send(&answer(&question));
        assert_eq!(h.resolved.lock().unwrap().clone(), vec![question.id]);
    });
}

#[test]
fn a_message_steered_into_a_closed_connection_waits_for_the_reconnect() {
    within(Duration::from_secs(5), || {
        let h = harness(None, |method, params| match method {
            "turn/start" => Some(Ok(json!({"turn": {"id": "u1"}}))),
            // The steer never gets a reply: the connection closes while it waits.
            "turn/steer" => None,
            _ => fresh_thread(method, params),
        });
        h.attach(None);
        h.run.send("Why so long?");
        assert!(h.transport.saw("turn/steer"));
        h.transport.hang_up();
        assert!(h.finished.recv_timeout(Duration::from_secs(1)).is_ok());
        assert_eq!(
            h.undelivered.lock().unwrap().clone(),
            vec!["Why so long?".to_string()]
        );
    });
}

fn alive(pid: u32) -> bool {
    Command::new("/bin/kill")
        .args(["-0", &pid.to_string()])
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

#[test]
fn a_closed_connection_reaps_the_proxy() {
    let child = Command::new("/bin/sleep")
        .arg("30")
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let pid = child.id();
    let h = harness(None, active_turn(Ok(json!({}))));
    h.attach(Some(child));
    h.transport.hang_up();
    assert_eq!(
        h.finished.recv_timeout(Duration::from_secs(1)),
        Ok(RunOutcome::Interrupted)
    );
    let reaped = eventually(Duration::from_secs(3), || !alive(pid));
    if let Some(mut c) = h.run.state.lock().unwrap().proxy.take() {
        let _ = c.kill();
        let _ = c.wait();
    }
    assert!(reaped, "the proxy is killed and waited, not left a zombie");
}

#[test]
fn the_timeout_timer_ends_when_the_run_finishes() {
    let h = harness(None, |_, _| None);
    let journal = Arc::clone(&h.run.journal);
    let timer = std::thread::spawn(move || journal.wait_finished(Duration::from_secs(3600)));
    h.run.finish(RunOutcome::Succeeded, true);
    assert!(
        eventually(Duration::from_secs(2), || timer.is_finished()),
        "the timer thread wakes when the run finishes"
    );
    assert!(timer.join().unwrap(), "the wait reports the finished run");
}

#[test]
fn resuming_a_thread_passes_exclude_turns_including_after_unarchive() {
    within(Duration::from_secs(5), || {
        let seen = Arc::new(Mutex::new(Vec::<Value>::new()));
        let seen_c = Arc::clone(&seen);
        let h = harness(Some("t1"), move |method, params| match method {
            "thread/unarchive" => Some(Ok(json!({}))),
            "thread/resume" => {
                let mut g = seen_c.lock().unwrap();
                g.push(params.clone());
                if g.len() == 1 {
                    Some(Err("session t1 is archived. Unarchive it first.".into()))
                } else {
                    Some(Ok(
                        json!({"thread": {"id": "t1", "status": {"type": "idle"}, "turns": []}}),
                    ))
                }
            }
            "thread/turns/list" => Some(Ok(json!({"data": []}))),
            _ => None,
        });
        h.attach(None);
        let calls = seen.lock().unwrap();
        assert_eq!(calls.len(), 2, "resume is sent before and after unarchive");
        for call in calls.iter() {
            assert_eq!(call.get("excludeTurns"), Some(&json!(true)));
        }
        assert!(h.transport.saw("thread/turns/list"));
    });
}

#[test]
fn mcp_tool_call_error_is_preserved_in_codex_item_output() {
    use crate::runners::CodexItemOutput;
    use crate::transcript::TranscriptItemKind;

    let failed = CodexItemOutput::entries(&json!({
        "type": "mcpToolCall",
        "id": "m1",
        "result": null,
        "error": {"message": "Tool execution denied"}
    }));
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0].kind, TranscriptItemKind::Error);
    assert_eq!(failed[0].text, "Tool execution denied");
    assert_eq!(failed[0].suffix, "/error");

    let both = CodexItemOutput::entries(&json!({
        "type": "mcpToolCall",
        "id": "m2",
        "result": {"content": [{"type": "text", "text": "partial"}]},
        "error": {"code": 500}
    }));
    assert_eq!(both.len(), 2);
    assert_eq!(both[0].kind, TranscriptItemKind::Output);
    assert_eq!(both[1].kind, TranscriptItemKind::Error);
    assert!(both[1].text.contains("500"));
}
