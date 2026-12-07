#[allow(dead_code)]
mod common;

use std::collections::HashMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use common::{TempDir, spec};
use rota_core::runners::{PiCatalog, PiRpcRun, PiSession, PiStream};
use rota_core::{
    ChatAttachment, ChatMessage, LaunchMode, QuestionAnswer, QuestionFieldKind, QuestionRequest, RunControl,
    RunEvents, RunJournal, RunOutcome, TranscriptItemKind,
};
use serde_json::{Value, json};

/// A scripted stand-in for `pi --mode rpc`: it logs every command it reads to `commands.jsonl`
/// and plays the scenario named by `PI_SCENARIO`.
const FAKE_PI: &str = r#"
import json, os, sys
here = os.path.dirname(os.path.abspath(sys.argv[0]))
scenario = open(os.path.join(here, "scenario")).read().strip()
log = open(os.path.join(here, "commands.jsonl"), "a")
def send(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()
def turn(text, stop="stop", ts=1000):
    send({"type": "agent_start"})
    send({"type": "message_start", "message": {"role": "assistant", "content": [], "timestamp": ts}})
    send({"type": "message_update", "assistantMessageEvent": {"type": "thinking_delta", "contentIndex": 0, "delta": "Plan"}})
    send({"type": "message_update", "assistantMessageEvent": {"type": "thinking_end", "contentIndex": 0, "content": "Plan"}})
    send({"type": "message_update", "assistantMessageEvent": {"type": "text_delta", "contentIndex": 1, "delta": text[:2]}})
    send({"type": "message_update", "assistantMessageEvent": {"type": "text_end", "contentIndex": 1, "content": text}})
    msg = {"role": "assistant", "provider": "acme", "model": "m1", "thinkingLevel": "high",
           "content": [{"type": "thinking", "thinking": "Plan"}, {"type": "text", "text": text}],
           "stopReason": stop, "timestamp": ts}
    if stop == "error":
        msg["errorMessage"] = "429 rate limited"
    send({"type": "message_end", "message": msg})
    send({"type": "agent_end", "messages": []})
    send({"type": "agent_settled", "aborted": False})
pending = []
for line in sys.stdin:
    cmd = json.loads(line)
    log.write(line); log.flush()
    kind = cmd.get("type")
    if kind == "get_state":
        send({"id": cmd["id"], "type": "response", "command": "get_state", "success": True,
              "data": {"sessionId": "sess-1", "thinkingLevel": "high",
                       "model": {"provider": "acme", "id": "m1", "name": "Model One"}}})
    elif kind == "prompt":
        send({"id": cmd["id"], "type": "response", "command": "prompt", "success": True,
              "data": {"disposition": "started"}})
        if scenario == "ok":
            turn("Hello world")
        elif scenario == "error":
            turn("Partial", stop="error")
        elif scenario == "question":
            send({"type": "agent_start"})
            send({"type": "extension_ui_request", "id": "q1", "method": "select",
                  "title": "Pick one", "options": ["Red", "Blue"]})
        elif scenario == "hang":
            send({"type": "agent_start"})
        elif scenario == "crash":
            sys.stderr.write("provider exploded\n"); sys.stderr.flush()
            sys.exit(3)
    elif kind == "extension_ui_response":
        turn("Chose " + cmd.get("value", "?"))
    elif kind == "abort":
        send({"type": "agent_settled", "aborted": True})
        send({"id": cmd["id"], "type": "response", "command": "abort", "success": True})
sys.exit(0)
"#;

fn fake_pi(dir: &Path, scenario: &str) -> PathBuf {
    std::fs::write(dir.join("scenario"), scenario).unwrap();
    std::fs::write(dir.join("pi.py"), FAKE_PI).unwrap();
    let path = dir.join("pi");
    std::fs::write(
        &path,
        format!(
            "#!/bin/sh\nexec /usr/bin/python3 '{}' \"$@\"\n",
            dir.join("pi.py").display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn commands(dir: &Path) -> Vec<Value> {
    std::fs::read_to_string(dir.join("commands.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

struct Run {
    run: Arc<PiRpcRun>,
    finished: mpsc::Receiver<RunOutcome>,
    sessions: Arc<Mutex<Vec<String>>>,
    log: PathBuf,
}

fn start(dir: &Path, scenario: &str, answer: Option<QuestionAnswer>) -> Run {
    let exe = fake_pi(dir, scenario);
    let spec = spec(dir, &exe, LaunchMode::PiRpc);
    let (tx, rx) = mpsc::channel();
    let tx = Mutex::new(tx);
    let sessions: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = Arc::clone(&sessions);
    let mut events = RunEvents::new(
        move |s| seen.lock().unwrap().push(s),
        move |o| {
            let _ = tx.lock().unwrap().send(o);
        },
    );
    if let Some(answer) = answer {
        events.question = Arc::new(move |_, reply| reply(answer.clone()));
    }
    let file = std::fs::OpenOptions::new().write(true).open(&spec.log).unwrap();
    let log = spec.log.clone();
    let journal = RunJournal::new(file, events, None, None);
    Run {
        run: PiRpcRun::start(spec, journal),
        finished: rx,
        sessions,
        log,
    }
}

fn wait(run: &Run) -> Option<RunOutcome> {
    run.finished.recv_timeout(Duration::from_secs(20)).ok()
}

#[test]
fn pi_run_streams_the_turn_and_succeeds_once_settled() {
    let dir = TempDir::new("rota-pi-ok");
    let run = start(dir.path(), "ok", None);
    assert_eq!(wait(&run), Some(RunOutcome::Succeeded));
    assert_eq!(run.sessions.lock().unwrap().as_slice(), ["sess-1"]);
    let log = std::fs::read_to_string(&run.log).unwrap();
    assert!(log.contains("Hello world"), "{log}");
    assert!(log.contains("[session started, acme/m1]"), "{log}");
    let sent = commands(dir.path());
    assert_eq!(sent[0]["type"], "get_state");
    assert_eq!(sent[1]["type"], "prompt");
    assert_eq!(sent[1]["message"], "Work");
    assert_eq!(sent[1]["streamingBehavior"], "steer");
}

#[test]
fn pi_error_stop_reason_fails_the_run_with_its_message() {
    let dir = TempDir::new("rota-pi-error");
    let run = start(dir.path(), "error", None);
    assert_eq!(wait(&run), Some(RunOutcome::Failed { exit_code: 1 }));
    let log = std::fs::read_to_string(&run.log).unwrap();
    assert!(log.contains("429 rate limited"), "{log}");
}

#[test]
fn pi_extension_dialog_becomes_a_question_and_carries_the_answer_back() {
    let dir = TempDir::new("rota-pi-question");
    let answer = QuestionAnswer::new("accept", HashMap::from([("value".into(), vec!["Blue".into()])]));
    let run = start(dir.path(), "question", Some(answer));
    assert_eq!(wait(&run), Some(RunOutcome::Succeeded));
    let reply = commands(dir.path())
        .into_iter()
        .find(|c| c["type"] == "extension_ui_response")
        .expect("dialog response");
    assert_eq!(
        reply,
        json!({"type": "extension_ui_response", "id": "q1", "value": "Blue"})
    );
    assert!(std::fs::read_to_string(&run.log).unwrap().contains("Chose Blue"));
}

#[test]
fn pi_stop_aborts_the_turn_and_cancels_the_run() {
    let dir = TempDir::new("rota-pi-stop");
    let run = start(dir.path(), "hang", None);
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !commands(dir.path()).iter().any(|c| c["type"] == "prompt") {
        assert!(std::time::Instant::now() < deadline, "no prompt reached pi");
        std::thread::sleep(Duration::from_millis(20));
    }
    run.run.send("Also this");
    run.run.stop();
    assert_eq!(wait(&run), Some(RunOutcome::Cancelled));
    let sent = commands(dir.path());
    assert!(sent.iter().any(|c| c["type"] == "abort"));
    assert!(
        sent.iter()
            .any(|c| c["message"] == "Also this" && c["streamingBehavior"] == "steer")
    );
}

#[test]
fn pi_exit_without_a_result_reports_stderr() {
    let dir = TempDir::new("rota-pi-crash");
    let run = start(dir.path(), "crash", None);
    assert_eq!(wait(&run), Some(RunOutcome::Failed { exit_code: 3 }));
    assert!(
        std::fs::read_to_string(&run.log)
            .unwrap()
            .contains("provider exploded")
    );
}

#[test]
fn pi_prompt_carries_image_attachments_as_blocks() {
    let dir = TempDir::new("rota-pi-image");
    // A 1x1 PNG.
    let png = png_bytes();
    let image = dir.path().join("dot.png");
    std::fs::write(&image, &png).unwrap();
    let message = ChatMessage::new(
        "Look",
        vec![ChatAttachment::new("dot.png", image.to_string_lossy())],
    )
    .encoded()
    .unwrap();
    let bytes = PiRpcRun::prompt_bytes(&message, "rota-prompt-1");
    let command: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(command["message"], json!(message));
    assert_eq!(command["streamingBehavior"], "steer");
    assert_eq!(command["images"][0]["type"], "image");
    assert_eq!(command["images"][0]["mimeType"], "image/png");
    assert!(
        command["images"][0]["data"]
            .as_str()
            .is_some_and(|d| !d.is_empty())
    );

    let plain: Value = serde_json::from_slice(&PiRpcRun::prompt_bytes("Hi", "x")).unwrap();
    assert!(plain.get("images").is_none());
}

fn png_bytes() -> Vec<u8> {
    let hex = "89504e470d0a1a0a0000000d4948445200000001000000010806000000\
1f15c4890000000d49444154789c6360000002000001e221bc330000000049454e44ae426082";
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}

#[test]
fn pi_arguments_select_model_thinking_and_session() {
    let dir = TempDir::new("rota-pi-args");
    let mut spec = spec(dir.path(), Path::new("/usr/bin/false"), LaunchMode::PiRpc);
    spec.model = Some("acme/m1".into());
    spec.effort = Some("high".into());
    spec.resume = Some("sess-1".into());
    assert_eq!(
        PiRpcRun::arguments(&spec),
        [
            "--mode",
            "rpc",
            "--model",
            "acme/m1",
            "--thinking",
            "high",
            "--session",
            "sess-1"
        ]
    );
}

#[test]
fn pi_catalog_follows_supported_thinking_levels() {
    let models = json!({"models": [
        {"provider": "acme", "id": "m1", "name": "One", "reasoning": true,
         "thinkingLevelMap": {"off": null, "minimal": null, "low": "low", "medium": null, "high": "high", "xhigh": null, "max": "max"}},
        {"provider": "acme", "id": "m2", "name": "Two", "reasoning": true},
        {"provider": "other", "id": "m2", "name": "Two", "reasoning": false}
    ]});
    let state = json!({"model": {"provider": "acme", "id": "m2"}});
    let options = PiCatalog::parse(&models, Some(&state));
    let summary: Vec<(String, String, Vec<String>, bool)> = options
        .into_iter()
        .map(|o| (o.id, o.title, o.efforts, o.is_default))
        .collect();
    let levels = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(
        summary,
        vec![
            (
                "acme/m1".into(),
                "One".into(),
                levels(&["low", "high", "max"]),
                false
            ),
            (
                "acme/m2".into(),
                "Two (acme)".into(),
                levels(&["off", "minimal", "low", "medium", "high"]),
                true
            ),
            ("other/m2".into(), "Two (other)".into(), Vec::new(), false),
        ]
    );
}

#[test]
fn pi_dialogs_map_to_questions_and_responses() {
    let select =
        QuestionRequest::pi(&json!({"id": "a", "method": "select", "title": "Pick", "options": ["X", "Y"]}))
            .expect("select");
    assert_eq!(select.question.id, "a");
    assert_eq!(select.question.fields[0].kind, QuestionFieldKind::Choice);
    assert!((select.response)(&QuestionAnswer::cancel())["cancelled"] == json!(true));

    let confirm =
        QuestionRequest::pi(&json!({"id": "b", "method": "confirm", "title": "Sure?", "message": "Really"}))
            .expect("confirm");
    assert_eq!(confirm.question.detail, "Really");
    assert_eq!(
        (confirm.response)(&QuestionAnswer::new("decline", HashMap::new())),
        json!({"type": "extension_ui_response", "id": "b", "confirmed": false})
    );
    assert_eq!(
        (confirm.response)(&QuestionAnswer::default()),
        json!({"type": "extension_ui_response", "id": "b", "confirmed": true})
    );
    assert!(QuestionRequest::pi(&json!({"id": "c", "method": "setStatus"})).is_none());
}

#[test]
fn pi_session_file_locates_resumes_in_its_folder_and_settles_lost_runs() {
    let home = TempDir::new("rota-pi-home");
    let folder = home.path().join(".pi/agent/sessions/--work--");
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("2026-12-07T10-00-00-000Z_sess-9.jsonl");
    let lines = [
        json!({"type": "session", "version": 3, "id": "sess-9", "cwd": "/work"}),
        json!({"type": "message", "message": {"role": "user", "content": "Go"}}),
        json!({"type": "message", "message": {"role": "assistant", "content": [{"type": "text", "text": "Done"}], "stopReason": "stop"}}),
    ];
    let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    std::fs::write(&file, &text).unwrap();
    assert_eq!(PiSession::locate_in("sess-9", home.path()), Some(file.clone()));
    assert_eq!(PiSession::locate_in("sess", home.path()), None);
    assert_eq!(PiSession::directory(&file).as_deref(), Some("/work"));
    assert_eq!(PiSession::outcome(&file), Some(RunOutcome::Succeeded));

    std::fs::write(
        &file,
        format!(
            "{text}{}\n",
            json!({"type": "message", "message": {"role": "user", "content": "More"}})
        ),
    )
    .unwrap();
    assert_eq!(PiSession::outcome(&file), Some(RunOutcome::Interrupted));
}

#[test]
fn pi_stream_reconciles_blocks_and_records_tools() {
    let mut stream = PiStream::default();
    let lines = [
        json!({"type": "message_start", "message": {"role": "assistant", "timestamp": 7}}),
        json!({"type": "message_update", "assistantMessageEvent": {"type": "text_delta", "contentIndex": 0, "delta": "Hi"}}),
        json!({"type": "message_end", "message": {"role": "assistant", "provider": "p", "model": "m", "stopReason": "toolUse",
            "content": [{"type": "toolCall", "id": "t1", "name": "bash", "arguments": {"command": "ls"}}]}}),
        json!({"type": "tool_execution_end", "toolCallId": "t1", "isError": true,
            "result": {"content": [{"type": "text", "text": "boom"}]}}),
    ];
    let events: Vec<_> = lines
        .iter()
        .flat_map(|l| stream.events(l.to_string().as_bytes()))
        .collect();
    use rota_core::runners::PiEvent;
    assert!(events.contains(&PiEvent::Delta {
        kind: TranscriptItemKind::Agent,
        native_id: "pi/7/0".into(),
        text: "Hi".into()
    }));
    assert!(events.contains(&PiEvent::Item {
        kind: TranscriptItemKind::Tool,
        text: "bash ls".into(),
        native_id: Some("pi/tool/t1".into())
    }));
    assert!(events.contains(&PiEvent::Item {
        kind: TranscriptItemKind::Error,
        text: "boom".into(),
        native_id: Some("pi/tool/t1/output".into())
    }));
    assert!(events.contains(&PiEvent::AssistantEnded("toolUse".into())));
}

#[test]
fn pi_agent_access_uses_its_mcp_commands_and_tolerates_other_failed_servers() {
    use rota_core::{AgentAccess, Harness};
    assert_eq!(
        AgentAccess::add_arguments(Harness::Pi, "/bin/rota"),
        ["mcp", "add", "rota", "--", "/bin/rota", "mcp"]
    );
    assert_eq!(
        AgentAccess::remove_arguments(Harness::Pi),
        ["mcp", "remove", "rota"]
    );
    let dir = TempDir::new("rota-pi-mcp");
    let listing = json!({"servers": [
        {"name": "rota", "enabled": true, "state": "connected"},
        {"name": "other", "enabled": true, "state": "failed"}
    ], "errors": []});
    let fake = dir.path().join("pi");
    std::fs::write(&fake, format!("#!/bin/sh\necho '{listing}'\nexit 1\n")).unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(AgentAccess::is_added(Harness::Pi, &fake.to_string_lossy()));
}

#[test]
fn pi_tool_image_results_become_previews() {
    use rota_core::ToolOutput;
    use rota_core::runners::PiEvent;
    let mut stream = PiStream::default();
    let line = json!({"type": "tool_execution_end", "toolCallId": "t2", "isError": false, "result": {"content": [
        {"type": "text", "text": "Screenshot"},
        {"type": "image", "data": "AAAA", "mimeType": "image/png"}
    ]}});
    let events = stream.events(line.to_string().as_bytes());
    let Some(PiEvent::Item {
        kind: TranscriptItemKind::Output,
        text,
        ..
    }) = events.first()
    else {
        panic!("no output: {events:?}");
    };
    let output = ToolOutput::decode(text).expect("structured tool output");
    assert_eq!(output.parts.len(), 2);
    assert!(output.readable().contains("Screenshot"));
    assert!(text.contains("data:image/png;base64,AAAA"), "{text}");
}

#[test]
fn pi_launch_mode_and_harness_round_trip_in_the_shared_encoding() {
    use rota_core::Harness;
    assert_eq!(
        serde_json::to_value(LaunchMode::PiRpc).unwrap(),
        json!({"piRPC": {}})
    );
    assert_eq!(
        serde_json::from_value::<LaunchMode>(json!({"piRPC": {}})).unwrap(),
        LaunchMode::PiRpc
    );
    assert_eq!(
        serde_json::from_value::<LaunchMode>(json!("piRPC")).unwrap(),
        LaunchMode::PiRpc
    );
    assert_eq!(Harness::parse("pi"), Some(Harness::Pi));
    assert_eq!(Harness::Pi.launch_mode(), LaunchMode::PiRpc);
    assert_eq!(
        Harness::Pi.terminal("s1", false),
        Some((None, vec!["--session".to_string(), "s1".to_string()]))
    );
    assert!(Harness::AGENTS.contains(&Harness::Pi));
}

#[test]
fn pi_message_sent_during_startup_follows_the_routine_prompt() {
    let dir = TempDir::new("rota-pi-early");
    let run = start(dir.path(), "ok", None);
    run.run.send("Early");
    assert_eq!(wait(&run), Some(RunOutcome::Succeeded));
    let prompts: Vec<String> = commands(dir.path())
        .into_iter()
        .filter(|c| c["type"] == "prompt")
        .filter_map(|c| c["message"].as_str().map(ToOwned::to_owned))
        .collect();
    assert_eq!(prompts, ["Work", "Early"]);
}
