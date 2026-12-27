//! Copies into a finished session what was said in it outside Rota: the user continued the same
//! conversation in the harness's own terminal or app, and only its native history has it.

use std::collections::{HashMap, HashSet};
use std::fs::{File, OpenOptions};
use std::io::{Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use jiff::Timestamp;
use rota_platform::home_dir;
use serde_json::Value;
use uuid::Uuid;

use crate::model::serde_ext::uppercase_uuid;
use crate::model::{RunRecord, SessionConfiguration};
use crate::runners::{NativeTranscript, NativeTranscriptEvent, RunEvents};
use crate::scheduler::Scheduler;
use crate::scheduler::persistence::EditScope;
use crate::storage::SessionImageStore;
use crate::transcript::{ReverseLines, RunJournal, TranscriptItemKind, TranscriptJournal};

/// A finished session's native history file, as Rota last saw it.
pub(crate) struct NativeSource {
    path: Option<PathBuf>,
    located_at: Instant,
    /// The file's length when it was last read; nothing is new until it changes.
    size: Option<u64>,
}

#[derive(Default)]
pub(crate) struct NativeSync {
    /// Held while a conversation continued outside Rota is copied in and while a session enters
    /// `active`, so a launch never opens a journal being written; taken before every other lock.
    pub sources: Mutex<HashMap<Uuid, NativeSource>>,
    checking: AtomicBool,
}

/// What one read of a native history added to the chat.
struct Imported {
    offset: u64,
    last_at: Option<Timestamp>,
    configuration: Option<SessionConfiguration>,
    user_spoke: bool,
}

impl Scheduler {
    pub const CONTINUED_OUTSIDE: &'static str = "Continued outside Rota";

    /// Checks every finished session on a thread of its own, unless a check is still running.
    pub fn sync_native_in_background(&self) {
        if self.native.checking.swap(true, Ordering::AcqRel) {
            return;
        }
        let weak = self.self_weak.clone();
        std::thread::spawn(move || {
            if let Some(scheduler) = weak.upgrade() {
                scheduler.sync_all_native();
                scheduler.native.checking.store(false, Ordering::Release);
            }
        });
    }

    pub(crate) fn sync_all_native(&self) {
        let sessions = self.all_sessions();
        let ids: HashSet<Uuid> = sessions.iter().map(|r| r.id).collect();
        self.native
            .sources
            .lock()
            .unwrap()
            .retain(|id, _| ids.contains(id));
        let mut seen = HashSet::new();
        let mut located = 0;
        for record in &sessions {
            // Several records can share one native conversation; the latest of them follows it.
            if record.session_id.is_none() || !seen.insert((record.harness, record.session_id.clone())) {
                continue;
            }
            let mut sources = self.native.sources.lock().unwrap();
            if Self::needs_locating(sources.get(&record.id)) && self.follows_native(record) {
                // Finding a file walks the harness's whole store, so one check looks for a few.
                if located == 20 {
                    continue;
                }
                located += 1;
            }
            self.sync_record(record, &mut sources);
        }
    }

    /// Brings one finished session up to date; true when its chat gained anything.
    pub fn sync_native(&self, id: Uuid) -> bool {
        let mut sources = self.native.sources.lock().unwrap();
        let source = sources.get(&id);
        let missing = source.is_some_and(|s| s.path.is_none()) && !Self::needs_locating(source);
        if missing || Self::unchanged(source) {
            return false;
        }
        let sessions = self.all_sessions();
        let Some(record) = sessions.iter().find(|r| r.id == id) else {
            return false;
        };
        let latest = sessions
            .iter()
            .find(|r| r.harness == record.harness && r.session_id == record.session_id);
        latest.is_some_and(|r| r.id == id) && self.sync_record(record, &mut sources)
    }

    fn unchanged(source: Option<&NativeSource>) -> bool {
        source.is_some_and(|s| {
            s.path.as_ref().is_some_and(|path| {
                s.size.is_some() && std::fs::metadata(path).ok().map(|m| m.len()) == s.size
            })
        })
    }

    fn needs_locating(source: Option<&NativeSource>) -> bool {
        source.is_none_or(|s| match &s.path {
            Some(path) => !path.exists(),
            None => s.located_at.elapsed() >= Duration::from_secs(300),
        })
    }

    /// Whether only the native history can still add to this session.
    fn follows_native(&self, record: &RunRecord) -> bool {
        record.is_finished_session()
            && record.harness.is_agent()
            && record.session_id.is_some()
            && record.needs_reconciliation != Some(true)
            && !self.is_session_active(record.id)
            && !self.is_surviving_session(record.id)
            && !self.has_native_conflict(record)
    }

    fn sync_record(&self, record: &RunRecord, sources: &mut HashMap<Uuid, NativeSource>) -> bool {
        if Self::unchanged(sources.get(&record.id)) || !self.follows_native(record) {
            return false;
        }
        let Some(session) = record.session_id.as_deref() else {
            return false;
        };
        if Self::needs_locating(sources.get(&record.id)) {
            sources.insert(
                record.id,
                NativeSource {
                    path: self
                        .lookup_terminal_transcript(record.harness, session)
                        .filter(|p| p.exists()),
                    located_at: Instant::now(),
                    size: None,
                },
            );
        }
        let Some(source) = sources.get_mut(&record.id) else {
            return false;
        };
        // Codex compresses only conversations nobody continues, and expands one to continue it.
        let Some(path) = source
            .path
            .clone()
            .filter(|p| p.extension().is_some_and(|e| e != "zst"))
        else {
            source.path = None;
            return false;
        };
        source.size = std::fs::metadata(&path).ok().map(|m| m.len());
        // The caller's copy may be older than a run that has just ended.
        let Some(record) = self
            .current_record_in(record.id, Some(&record.routine_id))
            .filter(|r| self.follows_native(r))
        else {
            source.size = None;
            return false;
        };
        let start = match record.native_offset {
            Some(offset) => offset,
            None => match Self::first_outside_row(&path, &record) {
                Some(offset) => offset,
                None => return false,
            },
        };
        let Some(imported) = self.import_native(&path, start, &record) else {
            return false;
        };
        // The file grew by a row still being written.
        if record.native_offset == Some(imported.offset) {
            return false;
        }
        self.edit_record(record.id, Some(&record.routine_id), EditScope::Any, |r| {
            r.native_offset = Some(imported.offset);
            r.updated_at = r.updated_at.max(imported.last_at);
            if let Some(configuration) = imported.configuration {
                r.apply_configuration(configuration);
            }
            if imported.user_spoke {
                r.note_user_interaction();
            }
            true
        });
        Self::LOG.info(&format!(
            "Read what was said outside Rota in {} up to byte {}",
            uppercase_uuid(record.id),
            imported.offset
        ));
        true
    }

    /// Where the rows written after the run ended start, once the user has said something in them:
    /// the harness also writes a few trailing rows of the run itself. Reads from the end, because
    /// a native history can hold far more than one run.
    fn first_outside_row(path: &Path, record: &RunRecord) -> Option<u64> {
        let ended_at = record.ended_at?;
        let file = File::open(path).ok()?;
        let end = file.metadata().ok()?.len();
        let mut lines = ReverseLines::new(file, end);
        let mut start = lines.previous().ok()??.0;
        let mut user_spoke = false;
        while let Ok(Some((offset, line))) = lines.previous() {
            let row = serde_json::from_slice::<Value>(&line).unwrap_or(Value::Null);
            if NativeTranscript::row_time(&row).is_some_and(|at| at <= ended_at) {
                break;
            }
            start = offset;
            user_spoke = user_spoke
                || NativeTranscript::events(&line, record.harness)
                    .is_ok_and(|events| events.iter().any(NativeTranscriptEvent::is_user));
        }
        user_spoke.then_some(start)
    }

    fn import_native(&self, path: &Path, start: u64, record: &RunRecord) -> Option<Imported> {
        let log = PathBuf::from(record.log_path.as_deref()?);
        let mut output = OpenOptions::new().write(true).open(&log).ok()?;
        let log_size = output.seek(SeekFrom::End(0)).ok()?;
        // A session without a chat journal shows only its log, which nothing can be merged into.
        let transcript = TranscriptJournal::open(&log, true, log_size).ok()?;
        let folder = self
            .routine(&record.routine_id)
            .map(|r| PathBuf::from(r.working_directory));
        let configuration = Arc::new(Mutex::new(None));
        let mut events = RunEvents::new(|_| {}, |_| {});
        let reported = Arc::clone(&configuration);
        events.configuration = Arc::new(move |next| *reported.lock().unwrap() = Some(next));
        let journal = RunJournal::new(
            output,
            events,
            Some(transcript),
            Some(SessionImageStore::new(&log, folder)),
        );
        let mut native =
            NativeTranscript::open(path.to_path_buf(), record.harness, Some(start), None, home_dir()).ok()?;
        // Until the user speaks, the rows still belong to the run, except the model they name.
        let mut outside = record.native_offset.is_some();
        let mut user_spoke = false;
        let read = native.read_with(|events, source| {
            for event in events {
                user_spoke |= event.is_user();
                if !outside && event.is_user() {
                    outside = true;
                    journal.with_source(&format!("{source}/outside"), || {
                        journal.record(TranscriptItemKind::Status, Self::CONTINUED_OUTSIDE);
                    });
                }
                if outside || matches!(event, NativeTranscriptEvent::Configuration(_)) {
                    journal.with_source(&source, || journal.native_event(event));
                }
            }
        });
        if let Err(err) = read {
            Self::LOG.warning(&format!(
                "Couldn't read a row of {}'s native history: {err}",
                uppercase_uuid(record.id)
            ));
        }
        let offset = native.checkpoint();
        let configuration = configuration.lock().unwrap().take();
        Some(Imported {
            offset,
            last_at: last_row_time(path, offset),
            configuration,
            user_spoke,
        })
    }
}

fn last_row_time(path: &Path, end: u64) -> Option<Timestamp> {
    let mut lines = ReverseLines::new(File::open(path).ok()?, end);
    while let Ok(Some((_, line))) = lines.previous() {
        if let Some(at) = serde_json::from_slice(&line)
            .ok()
            .as_ref()
            .and_then(NativeTranscript::row_time)
        {
            return Some(at);
        }
    }
    None
}
