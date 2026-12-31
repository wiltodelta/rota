use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use jiff::Timestamp;
use uuid::Uuid;

use super::Harnessed;
use crate::model::{Harness, RunOutcome, RunRecord};
use crate::runners::RunEvents;
use crate::scheduler::Scheduler;
use crate::transcript::{RunJournal, TranscriptItemKind, TranscriptJournal, TranscriptReader};

/// A finished session on `harness` whose native history is a synthetic file.
struct Finished {
    h: Harnessed,
    native: PathBuf,
    lookups: Arc<AtomicUsize>,
    id: Uuid,
}

impl Finished {
    fn new(harness: Harness) -> Self {
        let h = Harnessed::new();
        h.routine("agent", "0 9 * * *", harness);
        let native = h.tmp.0.join("native.jsonl");
        let (found, lookups) = (native.clone(), Arc::new(AtomicUsize::new(0)));
        let counted = Arc::clone(&lookups);
        h.sched.set_terminal_transcript(Arc::new(move |_, _| {
            counted.fetch_add(1, Ordering::Relaxed);
            found.exists().then(|| found.clone())
        }));
        let id = h.sched.run_now("agent").unwrap().id;
        let finished = Self {
            h,
            native,
            lookups,
            id,
        };
        finished.converse(0, "First question", "First answer", "2026-10-09T09:05:00Z");
        finished
    }

    /// Plays one run Rota itself drives, ending at `end`.
    fn converse(&self, launch: usize, question: &str, answer: &str, end: &str) {
        let log = PathBuf::from(self.record().log_path.unwrap());
        std::fs::create_dir_all(log.parent().unwrap()).unwrap();
        let output = OpenOptions::new().create(true).append(true).open(&log).unwrap();
        let transcript = TranscriptJournal::open(&log, launch > 0, 0).unwrap();
        let journal = RunJournal::new(output, RunEvents::new(|_| {}, |_| {}), Some(transcript), None);
        journal.record(TranscriptItemKind::User, question);
        journal.record(TranscriptItemKind::Agent, answer);
        self.h.set_clock(end);
        let events = self.h.launcher.events(launch);
        (events.session)("native-1".to_string());
        (events.finished)(RunOutcome::Succeeded);
    }

    fn record(&self) -> RunRecord {
        self.h.sched.current_record(self.id).unwrap()
    }

    fn write(&self, rows: &[&str]) {
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.native)
            .unwrap();
        for row in rows {
            writeln!(file, "{row}").unwrap();
        }
    }

    fn sync(&self) -> bool {
        self.h.sched.sync_native(self.id)
    }

    fn chat(&self) -> Vec<(TranscriptItemKind, String)> {
        let log = PathBuf::from(self.record().log_path.unwrap());
        TranscriptReader::default()
            .read(&log, false, true)
            .items
            .iter()
            .map(|i| (i.kind, i.text.clone()))
            .collect()
    }

    fn chat_with(&self, outside: &[(TranscriptItemKind, &str)]) -> Vec<(TranscriptItemKind, String)> {
        use TranscriptItemKind::{Agent, Status, User};
        [
            (User, "First question"),
            (Agent, "First answer"),
            (Status, Scheduler::CONTINUED_OUTSIDE),
        ]
        .iter()
        .chain(outside)
        .map(|(kind, text)| (*kind, (*text).to_string()))
        .collect()
    }
}

fn at(iso: &str) -> Option<Timestamp> {
    Some(iso.parse().unwrap())
}

const CLAUDE_OWN: [&str; 3] = [
    r#"{"type":"user","timestamp":"2026-10-09T09:00:01Z","message":{"role":"user","content":"First question"}}"#,
    r#"{"type":"assistant","timestamp":"2026-10-09T09:04:00Z","message":{"role":"assistant","model":"claude-opus-5","content":[{"type":"text","text":"First answer"}],"stop_reason":"end_turn"}}"#,
    r#"{"type":"assistant","timestamp":"2026-10-09T09:05:01Z","message":{"role":"assistant","model":"claude-opus-5","content":[{"type":"text","text":"Trailing row"}],"stop_reason":"end_turn"}}"#,
];
const CLAUDE_ASKED: &str = r#"{"type":"user","timestamp":"2026-10-09T10:00:00Z","message":{"role":"user","content":"Asked in a terminal"}}"#;
const CLAUDE_ANSWERED: &str = r#"{"type":"assistant","timestamp":"2026-10-09T10:01:00Z","message":{"role":"assistant","model":"claude-sonnet-5","content":[{"type":"text","text":"Answered in a terminal"}],"stop_reason":"end_turn"}}"#;

#[test]
fn a_session_continued_outside_rota_gains_its_messages_once() {
    let f = Finished::new(Harness::Claude);
    f.write(&CLAUDE_OWN);
    assert!(!f.sync(), "the run's own rows are already in the chat");
    assert_eq!(f.record().native_offset, None);
    let ended_at = f.record().ended_at;
    f.h.sched.mark_read(f.id).unwrap();

    f.write(&[CLAUDE_ASKED]);
    assert!(f.sync());
    assert!(!f.sync());
    f.write(&[CLAUDE_ANSWERED]);
    assert!(f.sync());

    use TranscriptItemKind::{Agent, User};
    assert_eq!(
        f.chat(),
        f.chat_with(&[(User, "Asked in a terminal"), (Agent, "Answered in a terminal")])
    );
    let record = f.record();
    assert_eq!(record.updated_at, at("2026-10-09T10:01:00Z"));
    assert_eq!(record.ended_at, ended_at);
    assert!(!record.is_unread(), "the user has seen what they were part of");
    assert_eq!(record.reported_model.as_deref(), Some("claude-sonnet-5"));
    assert_eq!(
        record.native_offset,
        Some(std::fs::metadata(&f.native).unwrap().len())
    );
}

#[test]
fn a_half_written_row_waits_for_its_end() {
    let f = Finished::new(Harness::Claude);
    f.write(&CLAUDE_OWN);
    f.write(&[CLAUDE_ASKED]);
    let (head, tail) = CLAUDE_ANSWERED.split_at(60);
    let mut file = OpenOptions::new().append(true).open(&f.native).unwrap();
    file.write_all(head.as_bytes()).unwrap();
    assert!(f.sync());
    assert_eq!(f.chat().len(), 4);
    writeln!(file, "{tail}").unwrap();
    assert!(f.sync());
    assert_eq!(f.chat().last().unwrap().1, "Answered in a terminal");
}

#[test]
fn every_agent_history_is_followed() {
    use TranscriptItemKind::{Agent, User};
    let cases: [(Harness, [&str; 4]); 4] = [
        (
            Harness::Codex,
            [
                r#"{"timestamp":"2026-10-09T09:04:59.900Z","type":"event_msg","payload":{"type":"item_completed","item":{"type":"UserMessage","content":[{"type":"text","text":"First question"}]}}}"#,
                r#"{"timestamp":"2026-10-09T10:00:00.100Z","type":"turn_context","payload":{"model":"gpt-6","effort":"high"}}"#,
                r#"{"timestamp":"2026-10-09T10:00:00.200Z","type":"event_msg","payload":{"type":"item_completed","item":{"type":"UserMessage","content":[{"type":"text","text":"Outside"}]}}}"#,
                r#"{"timestamp":"2026-10-09T10:01:00Z","type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Reply"}]}}"#,
            ],
        ),
        (
            Harness::Grok,
            [
                r#"{"timestamp":1791536699,"timestamp_us":1791536699900000,"method":"session/update","params":{"sessionId":"native-1","update":{"sessionUpdate":"user_message_chunk","content":{"type":"text","text":"First question"}}}}"#,
                r#"{"timestamp":1791540000,"timestamp_us":1791540000100000,"method":"session/update","params":{"sessionId":"native-1","update":{"sessionUpdate":"user_message_chunk","content":{"type":"text","text":"Outside"}}}}"#,
                r#"{"timestamp":1791540060,"timestamp_us":1791540060000000,"method":"session/update","params":{"sessionId":"native-1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Reply"}}}}"#,
                r#"{"timestamp":1791540060,"timestamp_us":1791540060000000,"method":"_x.ai/session/update","params":{"sessionId":"native-1","update":{"sessionUpdate":"turn_completed"}}}"#,
            ],
        ),
        (
            Harness::Antigravity,
            [
                r#"{"step_index":0,"type":"USER_INPUT","status":"DONE","created_at":"2026-10-09T09:04:59Z","content":"First question"}"#,
                r#"{"step_index":1,"type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-10-09T09:05:00Z","content":"First answer"}"#,
                r#"{"step_index":2,"type":"USER_INPUT","status":"DONE","created_at":"2026-10-09T10:00:00Z","content":"Outside"}"#,
                r#"{"step_index":3,"type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-10-09T10:01:00Z","content":"Reply"}"#,
            ],
        ),
        (
            Harness::Pi,
            [
                r#"{"type":"message","timestamp":"2026-10-09T09:04:59.900Z","message":{"role":"user","content":[{"type":"text","text":"First question"}]}}"#,
                r#"{"type":"model_change","timestamp":"2026-10-09T10:00:00Z","provider":"p","modelId":"m"}"#,
                r#"{"type":"message","timestamp":"2026-10-09T10:00:00Z","message":{"role":"user","content":[{"type":"text","text":"Outside"}]}}"#,
                r#"{"type":"message","timestamp":"2026-10-09T10:01:00Z","message":{"role":"assistant","content":[{"type":"text","text":"Reply"}],"stopReason":"stop"}}"#,
            ],
        ),
    ];
    for (harness, rows) in cases {
        let f = Finished::new(harness);
        f.write(&rows);
        assert!(f.sync(), "{harness:?}");
        assert_eq!(
            f.chat(),
            f.chat_with(&[(User, "Outside"), (Agent, "Reply")]),
            "{harness:?}"
        );
        assert_eq!(f.record().updated_at, at("2026-10-09T10:01:00Z"), "{harness:?}");
        if harness == Harness::Codex {
            assert_eq!(f.record().reported_model.as_deref(), Some("gpt-6"));
        }
    }
}

#[test]
fn a_reply_from_rota_keeps_what_was_said_outside_before_it() {
    let f = Finished::new(Harness::Claude);
    f.write(&CLAUDE_OWN);
    f.write(&[CLAUDE_ASKED, CLAUDE_ANSWERED]);
    f.h.set_clock("2026-10-09T11:00:00Z");
    f.h.sched.message_encoded(f.id, "Back in Rota").unwrap();
    let before = f.chat();
    assert_eq!(before.last().unwrap().1, "Answered in a terminal");
    assert_eq!(f.record().native_offset, None, "the new run ends somewhere else");

    f.write(&[
        r#"{"type":"user","timestamp":"2026-10-09T11:00:01Z","message":{"role":"user","content":"Back in Rota"}}"#,
    ]);
    assert!(!f.sync(), "a running session is read by its own runner");
    f.converse(1, "Back in Rota", "Welcome", "2026-10-09T11:05:00Z");
    assert!(!f.sync());
    assert_eq!(f.chat().len(), before.len() + 2);
}

#[test]
fn the_background_check_reads_only_what_changed() {
    let f = Finished::new(Harness::Claude);
    f.h.sched.sync_all_native();
    f.h.sched.sync_all_native();
    assert_eq!(
        f.lookups.load(Ordering::Relaxed),
        1,
        "a missing file is not looked for on every check"
    );

    let f = Finished::new(Harness::Claude);
    f.write(&CLAUDE_OWN);
    f.h.sched.sync_all_native();
    let revision = f.h.sched.revision();
    f.h.sched.sync_all_native();
    assert_eq!(f.h.sched.revision(), revision);
    f.write(&[CLAUDE_ASKED, CLAUDE_ANSWERED]);
    f.h.sched.sync_all_native();
    assert_eq!(f.chat().len(), 5);
    assert_eq!(f.lookups.load(Ordering::Relaxed), 1);
}

#[test]
fn only_the_latest_record_of_a_conversation_follows_it() {
    let f = Finished::new(Harness::Claude);
    let mut later = f.record();
    later.id = Uuid::new_v4();
    later.started_at = "2026-10-09T09:30:00Z".parse().unwrap();
    later.updated_at = at("2026-10-09T10:30:00Z");
    later.ended_at = later.updated_at;
    f.h.sched.save_record(&later);
    f.write(&CLAUDE_OWN);
    f.write(&[CLAUDE_ASKED, CLAUDE_ANSWERED]);
    assert!(!f.sync(), "the later record said it");
    f.h.sched.sync_all_native();
    assert_eq!(f.chat().len(), 2);
}

/// Processor time of this thread: unlike the clock, other work on a loaded Mac does not add to it.
fn thread_cpu_seconds() -> i64 {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `time` is a valid timespec to write into.
    unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &raw mut time) };
    time.tv_sec
}

#[test]
fn a_long_chat_opens_in_linear_time() {
    let f = Finished::new(Harness::Claude);
    let log = PathBuf::from(f.record().log_path.unwrap());
    let size = std::fs::metadata(&log).unwrap().len();
    let line = |id: usize| {
        format!(
            r#"{{"version":1,"type":"item","id":{id},"kind":"output","text":"{}","logSize":{size}}}"#,
            "x".repeat(200)
        )
    };
    let body: String = (2..60_002).map(|id| line(id) + "\n").collect();
    let mut file = OpenOptions::new()
        .append(true)
        .open(TranscriptReader::journal_path(&log))
        .unwrap();
    file.write_all(body.as_bytes()).unwrap();
    let started = thread_cpu_seconds();
    let journal = TranscriptJournal::open(&log, true, 0).unwrap();
    let spent = thread_cpu_seconds() - started;
    assert_eq!(journal.next_id, 60_002);
    assert!(spent < 10, "opening took {spent} s of processor time");
}
