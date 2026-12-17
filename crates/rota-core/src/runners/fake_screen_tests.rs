//! A fake `/usr/bin/screen` for runner tests: it logs each call with its time, lists a chosen
//! session for `-ls`, and takes a set delay over every other command, like a wedged screen.

use std::collections::HashMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use uuid::Uuid;

use crate::model::LaunchMode;
use crate::runners::screen::TEST_EXECUTABLE;
use crate::runners::{LaunchSpec, RunEvents};
use crate::transcript::RunJournal;

/// The fake is process-wide, so tests that use it run one at a time.
static SERIAL: Mutex<()> = Mutex::new(());

pub(super) struct FakeScreen {
    pub(super) dir: PathBuf,
    log: PathBuf,
    listing: PathBuf,
    children: Vec<Child>,
    _serial: MutexGuard<'static, ()>,
}

impl FakeScreen {
    pub(super) fn new(delay_secs: f64) -> Self {
        let serial = SERIAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let dir = std::env::temp_dir().join(format!("rota-fake-screen-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("calls.log");
        let listing = dir.join("listing.txt");
        let script = dir.join("screen");
        std::fs::write(
            &script,
            format!(
                "#!/bin/zsh -f\nzmodload zsh/datetime\n\
print -r -- \"$EPOCHREALTIME ${{(j:|:)@}}\" >> '{}'\n\
if [[ $1 == -ls ]]; then cat '{}' 2>/dev/null; exit 0; fi\n\
sleep {delay_secs}\n",
                log.display(),
                listing.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        // macOS can hold the first launch of a new executable for over a second, which would log
        // the first call late. `commands` leaves this one out.
        assert!(Command::new(&script).arg("-ls").status().unwrap().success());
        *TEST_EXECUTABLE.lock().unwrap() = Some(script.to_string_lossy().into_owned());
        Self {
            dir,
            log,
            listing,
            children: Vec::new(),
            _serial: serial,
        }
    }

    /// A live process to stand for a screen session's root.
    pub(super) fn process(&mut self) -> i32 {
        let child = Command::new("/bin/sleep").arg("30").spawn().unwrap();
        let pid = child.id() as i32;
        self.children.push(child);
        pid
    }

    pub(super) fn list(&self, pid: i32, name: &str) {
        std::fs::write(&self.listing, format!("\t{pid}.{name}\t(Detached)\n")).unwrap();
    }

    /// Every call but `-ls`, as (seconds since the epoch, arguments joined by `|`).
    pub(super) fn commands(&self) -> Vec<(f64, String)> {
        std::fs::read_to_string(&self.log)
            .unwrap_or_default()
            // Not `lines()`: it would drop a typed `\r`.
            .split('\n')
            .filter_map(|line| {
                let (time, args) = line.split_once(' ')?;
                if args.starts_with("-ls") {
                    return None;
                }
                Some((time.parse().ok()?, args.to_string()))
            })
            .collect()
    }

    pub(super) fn wait_for(
        &self,
        timeout: Duration,
        done: impl Fn(&[(f64, String)]) -> bool,
    ) -> Vec<(f64, String)> {
        let deadline = Instant::now() + timeout;
        loop {
            let calls = self.commands();
            if done(&calls) || Instant::now() > deadline {
                return calls;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

impl Drop for FakeScreen {
    fn drop(&mut self) {
        *TEST_EXECUTABLE.lock().unwrap() = None;
        for child in &mut self.children {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

pub(super) fn spec(folder: &Path) -> LaunchSpec {
    let log = folder.join("session.log");
    std::fs::write(&log, b"").unwrap();
    LaunchSpec {
        executable: "/bin/false".into(),
        prompt: "Work".into(),
        arguments: Vec::new(),
        working_directory: folder.to_string_lossy().into_owned(),
        environment: HashMap::new(),
        mode: LaunchMode::ClaudeInteractive,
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

pub(super) fn journal(folder: &Path, events: RunEvents) -> Arc<RunJournal> {
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(folder.join("journal.log"))
        .unwrap();
    RunJournal::new(file, events, None, None)
}

pub(super) fn journal_text(folder: &Path) -> String {
    std::fs::read_to_string(folder.join("journal.log")).unwrap_or_default()
}
