use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use rota_platform::{OwnedProcess, home_dir};
use uuid::Uuid;

use crate::model::RunOutcome;
use crate::runners::{LaunchError, LaunchSpec, ProcessLauncher, RunControl, SerialWorker};
use crate::storage::atomic_write_bytes;
use crate::transcript::{RunJournal, TranscriptItemKind, shell_quote};

pub struct ScreenRun {
    journal: Arc<RunJournal>,
    name: String,
    exit_file: PathBuf,
    script: PathBuf,
    child_file: PathBuf,
    state: Mutex<ScreenState>,
    worker: SerialWorker,
    me: Weak<Self>,
}

/// Tests point Rota's own `screen` commands at a fake; attach commands keep `SCREEN`.
#[cfg(test)]
pub(crate) static TEST_EXECUTABLE: Mutex<Option<String>> = Mutex::new(None);

#[derive(Default)]
struct ScreenState {
    children: Vec<OwnedProcess>,
    stop_reason: Option<RunOutcome>,
}

impl ScreenRun {
    pub const SCREEN: &'static str = "/usr/bin/screen";
    pub const COMMAND_TIMEOUT: Duration = Duration::from_secs(5);

    fn executable() -> String {
        #[cfg(test)]
        if let Some(path) = TEST_EXECUTABLE.lock().unwrap().clone() {
            return path;
        }
        Self::SCREEN.to_string()
    }

    pub fn caches_folder() -> PathBuf {
        home_dir().join("Library/Caches/Rota/screen")
    }

    pub fn command(name: &str, arguments: &[&str]) -> i32 {
        let mut args = vec!["-S".to_string(), name.to_string()];
        args.extend(arguments.iter().map(|s| (*s).to_string()));
        ProcessLauncher::capture(
            &Self::executable(),
            &args,
            &std::env::temp_dir(),
            Some(Self::COMMAND_TIMEOUT),
            true,
            false,
            &HashMap::new(),
        )
        .0
    }

    pub fn list(name: &str) -> String {
        Self::checked_list(name).unwrap_or_default()
    }

    /// The `screen -ls` listing, or `None` when screen could not run or timed out, for example
    /// while Rota is out of file descriptors. Such a failure says nothing about the session.
    pub fn checked_list(name: &str) -> Option<String> {
        let args = vec!["-ls".to_string(), name.to_string()];
        let (code, text) = ProcessLauncher::capture(
            &Self::executable(),
            &args,
            &std::env::temp_dir(),
            Some(Self::COMMAND_TIMEOUT),
            true,
            false,
            &HashMap::new(),
        );
        (code != -1).then_some(text)
    }

    pub fn pid_in_list(name: &str, list: &str) -> Option<i32> {
        Self::pids_in_list(name, list).into_iter().next()
    }

    /// Every session named exactly `name` in a `screen -ls` listing.
    pub fn pids_in_list(name: &str, list: &str) -> Vec<i32> {
        list.split_whitespace()
            .filter_map(|token| {
                let (pid_str, session_name) = token.split_once('.')?;
                (session_name == name).then(|| pid_str.parse::<i32>().ok())?
            })
            .collect()
    }

    /// Ends every session named exactly `name` with all its processes, and returns how many there were.
    /// Two sessions under one name refuse each `screen -S name` command ("several suitable screens").
    pub fn terminate(name: &str) -> usize {
        let roots: Vec<OwnedProcess> = Self::pids_in_list(name, &Self::list(name))
            .into_iter()
            .filter_map(OwnedProcess::capture)
            .collect();
        if roots.is_empty() {
            return 0;
        }
        Self::end_sessions(name, &roots);
        roots.len()
    }

    /// Ends the sessions rooted at `roots` with all their processes, then wipes their dead sockets.
    fn end_sessions(name: &str, roots: &[OwnedProcess]) {
        let mut owned: Vec<OwnedProcess> = Vec::new();
        for r in roots {
            owned.extend(r.descendants());
            owned.push(*r);
        }
        for p in &owned {
            p.signal(libc::SIGTERM);
        }
        for _ in 0..50 {
            if !owned.iter().any(OwnedProcess::exists) {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        for p in &owned {
            p.signal(libc::SIGKILL);
        }
        // A killed screen leaves its socket listed as dead, which would still read as alive.
        let wipe_args = vec!["-wipe".to_string(), name.to_string()];
        let _ = ProcessLauncher::capture(
            &Self::executable(),
            &wipe_args,
            &std::env::temp_dir(),
            Some(Self::COMMAND_TIMEOUT),
            true,
            false,
            &HashMap::new(),
        );
    }

    pub fn pid(name: &str) -> Option<i32> {
        Self::pid_in_list(name, &Self::list(name))
    }

    pub fn attached(name: &str, list: &str) -> bool {
        list.lines()
            .any(|line| Self::pid_in_list(name, line).is_some() && line.contains("(Attached)"))
    }

    /// False only when a `screen -ls` that ran lists no session named `name`. A listing that
    /// could not run proves nothing, so the session counts as alive and callers check again later.
    pub fn alive(name: &str) -> bool {
        Self::checked_list(name).is_none_or(|list| Self::pid_in_list(name, &list).is_some())
    }

    pub fn launch_detached(
        name: &str,
        script: &Path,
        directory: &str,
        environment: &HashMap<String, String>,
        login_shell: bool,
    ) -> Result<(), LaunchError> {
        let mut args = vec!["-U".into(), "-dmS".into(), name.into(), "/bin/zsh".into()];
        if login_shell {
            args.push("-l".into());
        }
        args.push(script.to_string_lossy().into_owned());
        let listed = |list: &str| Self::pids_in_list(name, list).len();
        let before = Self::checked_list(name).map_or(0, |list| listed(&list));
        let mut cmd = ProcessLauncher::login_shell_command(
            &Self::executable(),
            &args,
            Path::new(directory),
            environment,
        );
        let status = cmd.status().map_err(|e| LaunchError::Message(e.to_string()))?;
        let code = status.code().unwrap_or(-1);
        if code != 0 {
            return Err(LaunchError::ScreenFailed(code));
        }
        // `screen -dmS` returns once it has forked, before the new session's socket exists, so a
        // poll right after launch could read a starting session as ended. Wait until it is listed;
        // a command that ends at once is never listed and only costs the wait.
        let deadline = Instant::now() + Self::COMMAND_TIMEOUT;
        while Instant::now() < deadline
            && Self::checked_list(name).is_some_and(|list| listed(&list) <= before)
        {
            std::thread::sleep(Duration::from_millis(50));
        }
        Ok(())
    }

    pub fn hardcopy(name: &str, file: &Path) -> Option<Vec<u8>> {
        let _ = std::fs::remove_file(file);
        let path_str = file.to_string_lossy();
        Self::command(name, &["-p", "0", "-X", "hardcopy", &path_str]);
        for _ in 0..10 {
            if file.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let data = std::fs::read(file).ok();
        let _ = std::fs::remove_file(file);
        data
    }

    /// macOS screen drops a `stuff` argument over about 1,016 bytes and still exits 0, so longer
    /// text is typed in pieces.
    pub fn type_keys(name: &str, text: &str) {
        let mut rest = text;
        while !rest.is_empty() {
            let (piece, tail) = rest.split_at(rest.floor_char_boundary(700));
            // A dead or wedged screen takes none of the rest either, and Stop waits behind this.
            if Self::command(name, &["-p", "0", "-X", "stuff", piece]) != 0 {
                return;
            }
            rest = tail;
        }
    }

    /// Quits session `name`; a wedged screen that ignores its own commands, or one of two sharing
    /// the name, is ended with its processes.
    pub fn quit(name: &str) {
        if Self::command(name, &["-X", "quit"]) != 0 {
            let _ = Self::terminate(name);
        }
    }

    /// Quits the one session rooted at `root`. `pid.name` names it alone, so a later session that
    /// reuses the name survives; one that ignores the command is ended with its processes.
    pub fn quit_session(name: &str, root: &OwnedProcess) {
        if !root.exists() {
            return;
        }
        if Self::command(&format!("{}.{name}", root.pid), &["-X", "quit"]) != 0 {
            Self::end_sessions(name, std::slice::from_ref(root));
        }
    }

    pub fn script_text(command: &str, directory: &str, log: &Path, exit_file: &Path) -> String {
        let mut pid_path = exit_file.as_os_str().to_os_string();
        pid_path.push(".pid");
        let pid_str = PathBuf::from(pid_path).to_string_lossy().into_owned();
        let exit_str = exit_file.to_string_lossy();
        let log_str = log.to_string_lossy();
        format!(
            "cd {} || {{ print -r -- 1 > {}; exit 1 }}\n\
{{ zmodload zsh/system\n\
print -r -- \"$sysparams[pid] $sysparams[ppid]\" > {}\n\
{command}\n\
}} 2>&1 | tee -a {}\n\
print -r -- ${{pipestatus[1]}} > {}",
            shell_quote(directory),
            shell_quote(&exit_str),
            shell_quote(&pid_str),
            shell_quote(&log_str),
            shell_quote(&exit_str),
        )
    }

    pub fn start(spec: LaunchSpec, journal: Arc<RunJournal>) -> Result<Arc<dyn RunControl>, LaunchError> {
        let name = if spec.adopt {
            spec.resume.clone().unwrap_or_default()
        } else {
            let short = &Uuid::new_v4().simple().to_string()[..8];
            format!("rota-{short}")
        };
        if !name.starts_with("rota-") || name.contains('/') || name.contains("..") {
            return Err(LaunchError::Message("Invalid screen session name".into()));
        }
        let folder = Self::caches_folder();
        std::fs::create_dir_all(&folder).map_err(|e| LaunchError::Message(e.to_string()))?;
        let script = folder.join(format!("{name}.zsh"));
        let exit_file = folder.join(format!("{name}.exit"));
        let mut pid_os = exit_file.as_os_str().to_os_string();
        pid_os.push(".pid");
        let child_file = PathBuf::from(pid_os);

        let run = Arc::new_cyclic(|me| Self {
            journal: Arc::clone(&journal),
            name: name.clone(),
            exit_file: exit_file.clone(),
            script: script.clone(),
            child_file,
            state: Mutex::new(ScreenState::default()),
            worker: SerialWorker::default(),
            me: me.clone(),
        });

        if !spec.adopt {
            let text = Self::script_text(&spec.prompt, &spec.working_directory, &spec.log, &exit_file);
            atomic_write_bytes(&script, text.as_bytes()).map_err(LaunchError::Message)?;
            Self::launch_detached(&name, &script, &spec.working_directory, &spec.environment, true)?;
        } else {
            journal.record(
                TranscriptItemKind::Status,
                "Following the shell command that kept running while Rota was closed",
            );
        }
        journal.session(&name);

        if let Some(secs) = spec.timeout_secs {
            super::spawn_run_timer(&run, &run.journal, super::timeout_limit(secs), |r| {
                r.end(RunOutcome::TimedOut);
            });
        }

        let poll_run = Arc::clone(&run);
        std::thread::spawn(move || poll_run.poll_loop());
        Ok(run)
    }

    fn poll_loop(self: Arc<Self>) {
        loop {
            if self.journal.is_finished() {
                return;
            }
            self.capture_children();
            {
                let g = self.state.lock().unwrap();
                if g.stop_reason.is_some() && g.children.iter().any(OwnedProcess::exists) {
                    drop(g);
                    std::thread::sleep(Duration::from_millis(100));
                    continue;
                }
            }
            let mut status = self.exit_status();
            if status.is_none() && !Self::alive(&self.name) {
                status = self.exit_status();
                if status.is_none() {
                    let reason = self
                        .state
                        .lock()
                        .unwrap()
                        .stop_reason
                        .clone()
                        .unwrap_or(RunOutcome::Interrupted);
                    self.finish(reason);
                    return;
                }
            }
            if let Some(code) = status {
                let reason = self
                    .state
                    .lock()
                    .unwrap()
                    .stop_reason
                    .clone()
                    .unwrap_or(if code == 0 {
                        RunOutcome::Succeeded
                    } else {
                        RunOutcome::Failed { exit_code: code }
                    });
                self.finish(reason);
                return;
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    }

    fn exit_status(&self) -> Option<i32> {
        std::fs::read_to_string(&self.exit_file).ok()?.trim().parse().ok()
    }

    fn capture_children(&self) {
        let Ok(text) = std::fs::read_to_string(&self.child_file) else {
            return;
        };
        let ids: Vec<i32> = text.split_whitespace().filter_map(|t| t.parse().ok()).collect();
        if ids.len() == 2
            && let Some(child) = OwnedProcess::capture(ids[0])
            && child.parent == ids[1] as u32
        {
            let mut list = child.descendants();
            list.push(child);
            self.state.lock().unwrap().children = list;
        }
    }

    fn end(&self, reason: RunOutcome) {
        if self.journal.is_finished() {
            return;
        }
        {
            let mut g = self.state.lock().unwrap();
            if g.stop_reason.is_some() {
                return;
            }
            g.stop_reason = Some(reason);
        }
        if let Some(run) = self.me.upgrade() {
            self.worker.run(move || run.end_on_worker());
        }
    }

    /// Runs on the worker: `screen -ls` and `quit` can block, and never under the state lock.
    fn end_on_worker(&self) {
        self.capture_children();
        let screen = Self::pid(&self.name).and_then(OwnedProcess::capture);
        let owned = {
            let mut g = self.state.lock().unwrap();
            if let Some(screen_proc) = screen {
                let mut desc = screen_proc.descendants();
                desc.extend(g.children.iter().copied());
                g.children = desc;
            }
            g.children.clone()
        };
        rota_platform::terminate_processes(owned, Duration::from_secs(2));
        match screen {
            Some(root) => Self::quit_session(&self.name, &root),
            None => Self::quit(&self.name),
        }
    }

    #[cfg(test)]
    pub(crate) fn new_for_test(name: &str, folder: &Path, journal: Arc<RunJournal>) -> Arc<Self> {
        Arc::new_cyclic(|me| Self {
            journal,
            name: name.to_string(),
            exit_file: folder.join(format!("{name}.exit")),
            script: folder.join(format!("{name}.zsh")),
            child_file: folder.join(format!("{name}.exit.pid")),
            state: Mutex::new(ScreenState::default()),
            worker: SerialWorker::default(),
            me: me.clone(),
        })
    }

    fn finish(&self, outcome: RunOutcome) {
        self.journal.finish(outcome);
        let _ = std::fs::remove_file(&self.exit_file);
        let _ = std::fs::remove_file(&self.script);
        let _ = std::fs::remove_file(&self.child_file);
    }
}

impl RunControl for ScreenRun {
    fn stop(&self) {
        self.end(RunOutcome::Cancelled);
    }

    fn attach_command(&self) -> Option<Vec<String>> {
        Some(vec![Self::SCREEN.into(), "-r".into(), self.name.clone()])
    }
}
