//! Every harness's own compaction record becomes one status note, never a user message.

#[allow(dead_code)]
mod common;

use std::path::Path;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use common::{ChannelTransport, TempDir, journal, spec};
use rota_core::runners::{
    AntigravityQuestionArchive, ClaudeTranscript, CodexItemOutput, GrokAcpRun, NativeTranscript,
    NativeTranscriptEvent, StreamJsonFormatter,
};
use rota_core::{
    ClaudeInteractiveRun, Harness, JsonRpcPeer, LaunchMode, LaunchSpec, RunOutcome, TranscriptItem,
    TranscriptItemKind, TranscriptService,
};
use serde_json::{Value, json};

const SUMMARY: &str =
    "This session is being continued from a previous conversation that ran out of context. Synthetic.";

fn read_log(spec: &LaunchSpec) -> String {
    std::fs::read_to_string(&spec.log).unwrap_or_default()
}

fn native(harness: Harness, entry: &Value) -> Vec<NativeTranscriptEvent> {
    NativeTranscript::events(&serde_json::to_vec(entry).unwrap(), harness).unwrap()
}

fn assert_note(events: &[NativeTranscriptEvent], expected: &str) {
    assert_eq!(events.len(), 1);
    assert!(matches!(
        &events[0],
        NativeTranscriptEvent::Item(TranscriptItemKind::Status, text) if text == expected
    ));
}

fn boundary() -> Value {
    json!({"type": "system", "subtype": "compact_boundary", "content": "Conversation compacted",
           "compactMetadata": {"trigger": "auto"}})
}

fn summary() -> Value {
    json!({"type": "user", "isCompactSummary": true, "isVisibleInTranscriptOnly": true,
           "message": {"role": "user", "content": SUMMARY}})
}

#[test]
fn claude_native_records_give_one_note_and_no_user_message() {
    assert_eq!(ClaudeTranscript::read_entry(&summary()), ClaudeTranscript::Other);
    assert!(native(Harness::Claude, &summary()).is_empty());
    assert_note(
        &native(Harness::Claude, &boundary()),
        TranscriptService::COMPACTED,
    );
    let stream = json!({"type": "user", "message": {"role": "user", "content": SUMMARY}});
    assert!(StreamJsonFormatter::items(&serde_json::to_vec(&stream).unwrap()).is_empty());
}

#[test]
fn claude_summary_does_not_answer_a_waiting_prompt() {
    let dir = TempDir::new("rota-compaction-claude");
    let spec = spec(
        dir.path(),
        Path::new("/usr/bin/false"),
        LaunchMode::ClaudeInteractive,
    );
    let (journal, _done) = journal(&spec);
    let run = ClaudeInteractiveRun::new_for_test(
        spec.clone(),
        Arc::clone(&journal),
        "synthetic",
        dir.path(),
        Arc::new(|| 0.0),
    );
    for entry in [
        boundary(),
        summary(),
        json!({"type": "user", "message": {"role": "user", "content": "Work"}}),
    ] {
        run.handle_entry(&serde_json::to_vec(&entry).unwrap());
    }
    journal.finish(RunOutcome::Succeeded);
    let log = read_log(&spec);
    assert_eq!(log.matches(TranscriptService::COMPACTED).count(), 1);
    assert!(!log.contains("This session is being continued"));
    assert!(
        !log.contains("[you] Work"),
        "the summary used up the pending prompt"
    );
}

#[test]
fn codex_reports_the_compaction_item_live_and_from_its_rollout() {
    let live = CodexItemOutput::entries(&json!({"type": "contextCompaction", "id": "c1"}));
    assert_eq!(live.len(), 1);
    assert_eq!(live[0].kind, TranscriptItemKind::Status);
    assert_eq!(live[0].text, TranscriptService::COMPACTED);
    let rollout = json!({"type": "event_msg", "payload": {"type": "item_completed",
        "item": {"type": "ContextCompaction", "id": "c1"}}});
    assert_note(&native(Harness::Codex, &rollout), TranscriptService::COMPACTED);
    // A rollout also stores the replaced history; it must not add a second note.
    let stored = json!({"type": "compacted", "payload": {"message": "", "replacement_history": []}});
    assert!(native(Harness::Codex, &stored).is_empty());
}

fn grok_update(kind: &str, event: &str) -> Value {
    json!({"sessionId": "s1", "update": {"sessionUpdate": kind}, "_meta": {"eventId": event}})
}

#[test]
fn grok_notes_each_live_compaction_once() {
    let dir = TempDir::new("rota-compaction-grok");
    let spec = spec(dir.path(), Path::new("/usr/bin/false"), LaunchMode::GrokAcp);
    let (journal, done) = journal(&spec);
    let (client, server_side) = ChannelTransport::pair();
    let server = JsonRpcPeer::new(server_side, true);
    let (prompt_tx, prompt) = mpsc::channel();
    let prompt_tx = Mutex::new(prompt_tx);
    server.set_on_request_async(Arc::new(move |_, method, _, reply| match method.as_str() {
        "initialize" => reply(Some(json!({}))),
        "session/new" => reply(Some(json!({"sessionId": "s1"}))),
        "session/prompt" => {
            let _ = prompt_tx.lock().unwrap().send(reply);
        }
        _ => reply(None),
    }));
    let _run = GrokAcpRun::start(spec.clone(), journal, Some(client));
    let reply = prompt.recv_timeout(Duration::from_secs(5)).expect("prompt");
    for (kind, event) in [
        ("auto_compact_started", "e1"),
        ("compaction_checkpoint", "e2"),
        ("auto_compact_completed", "e3"),
        ("auto_compact_completed", "e3"),
        ("auto_compact_failed", "e4"),
    ] {
        server.notify("_x.ai/session/update", grok_update(kind, event));
    }
    let mut other = grok_update("auto_compact_completed", "e5");
    other["sessionId"] = json!("child");
    server.notify("_x.ai/session/update", other);
    reply(Some(json!({"stopReason": "end_turn"})));
    assert_eq!(
        done.recv_timeout(Duration::from_secs(5)).ok(),
        Some(RunOutcome::Succeeded)
    );
    let log = read_log(&spec);
    assert_eq!(log.matches(TranscriptService::COMPACTED).count(), 1);
    assert_eq!(log.matches(TranscriptService::COMPACTION_FAILED).count(), 1);
}

#[test]
fn grok_archive_shows_the_result_of_a_compaction() {
    let entry = |kind| json!({"method": "_x.ai/session/update", "params": grok_update(kind, "e1")});
    assert!(native(Harness::Grok, &entry("auto_compact_started")).is_empty());
    assert_note(
        &native(Harness::Grok, &entry("auto_compact_completed")),
        TranscriptService::COMPACTED,
    );
    assert_note(
        &native(Harness::Grok, &entry("auto_compact_failed")),
        TranscriptService::COMPACTION_FAILED,
    );
}

#[test]
fn antigravity_archive_checkpoint_is_a_compaction() {
    let row = json!({"step_index": 7, "source": "SYSTEM", "type": "CHECKPOINT", "status": "DONE",
                     "content": "# Resuming from a compaction\nSynthetic summary"});
    assert_note(&native(Harness::Antigravity, &row), TranscriptService::COMPACTED);

    let home = TempDir::new("rota-compaction-agy");
    let session = "00000000-0000-4000-8000-000000000001";
    let logs = home
        .path()
        .join(".gemini/antigravity-cli/brain")
        .join(session)
        .join(".system_generated/logs");
    std::fs::create_dir_all(&logs).unwrap();
    std::fs::write(logs.join("transcript.jsonl"), format!("{row}\n{row}\n")).unwrap();
    let mut archive = AntigravityQuestionArchive::open(session, home.path(), false).unwrap();
    archive.read(false).unwrap();
    assert!(archive.take_compactions(Some(6)).is_empty());
    let notes = archive.take_compactions(None);
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].1, TranscriptService::COMPACTED);
}

#[test]
fn a_summary_saved_by_an_older_version_is_shown_as_a_service_event() {
    let shown = TranscriptItem::new(0, TranscriptItemKind::User, SUMMARY).presented();
    assert_eq!(shown.kind, TranscriptItemKind::Status);
    let typed = TranscriptItem::new(0, TranscriptItemKind::User, "Please compact the context");
    assert_eq!(typed.presented().kind, TranscriptItemKind::User);
}

#[test]
fn pi_notes_live_compactions_and_its_session_summary() {
    use rota_core::runners::{PiEvent, PiStream};
    let mut stream = PiStream::default();
    let mut notes = |line: Value| -> Vec<String> {
        stream
            .events(line.to_string().as_bytes())
            .into_iter()
            .filter_map(|e| match e {
                PiEvent::Item {
                    kind: TranscriptItemKind::Status,
                    text,
                    ..
                } => Some(text),
                _ => None,
            })
            .collect()
    };
    assert!(notes(json!({"type": "compaction_start", "reason": "threshold"})).is_empty());
    assert_eq!(
        notes(json!({"type": "compaction_end", "result": {"summary": "s"}, "aborted": false})),
        [TranscriptService::COMPACTED]
    );
    assert_eq!(
        notes(json!({"type": "compaction_end", "aborted": false, "errorMessage": "x"})),
        [TranscriptService::COMPACTION_FAILED]
    );
    assert!(notes(json!({"type": "compaction_end", "aborted": true})).is_empty());
    let entry = json!({"type": "message", "message": {"role": "compactionSummary", "summary": "s", "tokensBefore": 9}});
    assert_note(&native(Harness::Pi, &entry), TranscriptService::COMPACTED);
}
