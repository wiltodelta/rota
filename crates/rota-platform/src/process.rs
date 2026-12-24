use serde::{Deserialize, Serialize};

/// A PID paired with its kernel birth timestamp so signals never hit a recycled PID.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnedProcess {
    pub pid: i32,
    pub parent: u32,
    pub seconds: u64,
    pub microseconds: u64,
}

#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn proc_pidinfo(
        pid: libc::c_int,
        flavor: libc::c_int,
        arg: u64,
        buffer: *mut libc::c_void,
        buffersize: libc::c_int,
    ) -> libc::c_int;

    fn proc_listchildpids(
        ppid: libc::pid_t,
        buffer: *mut libc::c_void,
        buffersize: libc::c_int,
    ) -> libc::c_int;
}

#[cfg(target_os = "macos")]
const PROC_PIDTBSDINFO_FLAVOR: libc::c_int = 3;

#[cfg(target_os = "macos")]
#[repr(C)]
#[derive(Clone, Copy)]
struct ProcBsdInfo {
    pbi_flags: u32,
    pbi_status: u32,
    pbi_xstatus: u32,
    pbi_pid: u32,
    pbi_ppid: u32,
    pbi_uid: libc::uid_t,
    pbi_gid: libc::gid_t,
    pbi_ruid: libc::uid_t,
    pbi_rgid: libc::gid_t,
    pbi_svuid: libc::uid_t,
    pbi_svgid: libc::gid_t,
    rfu_1: u32,
    pbi_comm: [libc::c_char; 16],
    pbi_name: [libc::c_char; 32],
    pbi_nfiles: u32,
    pbi_pgid: u32,
    pbi_pjobc: u32,
    e_tdev: u32,
    e_tpgid: u32,
    pbi_nice: i32,
    pbi_start_tvsec: u64,
    pbi_start_tvusec: u64,
}

impl OwnedProcess {
    pub fn capture(pid: i32) -> Option<Self> {
        if pid <= 0 {
            return None;
        }
        #[cfg(target_os = "macos")]
        {
            // SAFETY: ProcBsdInfo matches Darwin's `struct proc_bsdinfo` in `<sys/proc_info.h>`.
            unsafe {
                let mut info: ProcBsdInfo = std::mem::zeroed();
                let size = std::mem::size_of::<ProcBsdInfo>() as libc::c_int;
                let got = proc_pidinfo(
                    pid,
                    PROC_PIDTBSDINFO_FLAVOR,
                    0,
                    (&raw mut info).cast::<libc::c_void>(),
                    size,
                );
                if got <= 0 {
                    return None;
                }
                Some(Self {
                    pid,
                    parent: info.pbi_ppid,
                    seconds: info.pbi_start_tvsec,
                    microseconds: info.pbi_start_tvusec,
                })
            }
        }
        #[cfg(target_os = "linux")]
        {
            let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
            let close = stat.rfind(')')?;
            let fields: Vec<&str> = stat[close + 2..].split_whitespace().collect();
            let ppid: u32 = fields.get(1)?.parse().ok()?;
            let start_ticks: u64 = fields.get(19)?.parse().ok()?;
            Some(Self {
                pid,
                parent: ppid,
                seconds: start_ticks,
                microseconds: 0,
            })
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        {
            Some(Self {
                pid,
                parent: 0,
                seconds: 0,
                microseconds: 0,
            })
        }
    }

    pub fn exists(&self) -> bool {
        let Some(current) = Self::capture(self.pid) else {
            return false;
        };
        current.seconds == self.seconds && current.microseconds == self.microseconds
    }

    pub fn signal(&self, sig: i32) {
        if self.exists() {
            // SAFETY: Sending a POSIX signal to a verified owned PID.
            unsafe {
                let _ = libc::kill(self.pid, sig);
            }
        }
    }

    /// Captures descendants deepest-first before terminating their parent.
    pub fn descendants(&self) -> Vec<Self> {
        if !self.exists() {
            return Vec::new();
        }
        Self::descendants_of(self.pid)
    }

    /// Walks through a child it may not read, such as the setuid-root `login` that `screen` starts
    /// above the shell, to the processes under it; only readable processes are returned.
    fn descendants_of(pid: i32) -> Vec<Self> {
        let mut out = Vec::new();
        for child_pid in Self::direct_child_pids(pid) {
            if child_pid <= 0 {
                continue;
            }
            let Some(child) = Self::capture(child_pid) else {
                out.extend(Self::descendants_of(child_pid));
                continue;
            };
            if child.parent == pid as u32 {
                out.extend(Self::descendants_of(child_pid));
                out.push(child);
            }
        }
        out
    }

    fn direct_child_pids(pid: i32) -> Vec<i32> {
        #[cfg(target_os = "macos")]
        {
            let mut pids = vec![0i32; 4096];
            let byte_len = (pids.len() * std::mem::size_of::<i32>()) as libc::c_int;
            // SAFETY: Buffer is valid writable memory of `byte_len` bytes; `proc_listchildpids`
            // takes the buffer's size in bytes and returns a count of PIDs.
            let count =
                unsafe { proc_listchildpids(pid, pids.as_mut_ptr().cast::<libc::c_void>(), byte_len) };
            if count <= 0 {
                return Vec::new();
            }
            pids.truncate((count as usize).min(pids.len()));
            pids
        }
        #[cfg(target_os = "linux")]
        {
            std::fs::read_to_string(format!("/proc/{pid}/task/{pid}/children"))
                .ok()
                .map(|s| {
                    s.split_whitespace()
                        .filter_map(|t| t.parse::<i32>().ok())
                        .collect()
                })
                .unwrap_or_default()
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        {
            let _ = pid;
            Vec::new()
        }
    }
}

/// Process group ID when `pid` is its own process-group leader and not Rota itself.
pub fn owned_process_group(pid: i32) -> Option<i32> {
    if pid <= 0 {
        return None;
    }
    // SAFETY: Standard POSIX process-group inspection.
    unsafe {
        let pgid = libc::getpgid(pid);
        let self_pgrp = libc::getpgrp();
        if pgid == pid && pid != self_pgrp {
            Some(pid)
        } else {
            None
        }
    }
}

pub fn signal_pid_or_group(pid: i32, group: Option<i32>, sig: i32) {
    let target = group.map_or(pid, |g| -g);
    // SAFETY: Standard POSIX kill to process or process group.
    unsafe {
        let _ = libc::kill(target, sig);
    }
}

/// Lets the current thread take every signal until dropped. Dispatch queues block signals on their
/// threads, and a process or thread started there inherits that, so an agent would ignore SIGTERM.
pub struct UnblockedSignals {
    previous: libc::sigset_t,
}

impl UnblockedSignals {
    pub fn begin() -> Self {
        // SAFETY: Both sets are initialized before use and belong to this frame.
        unsafe {
            let mut none: libc::sigset_t = std::mem::zeroed();
            let mut previous: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&raw mut none);
            libc::pthread_sigmask(libc::SIG_SETMASK, &raw const none, &raw mut previous);
            Self { previous }
        }
    }
}

impl Drop for UnblockedSignals {
    fn drop(&mut self) {
        // SAFETY: `previous` is the mask this thread had in `begin`.
        unsafe {
            libc::pthread_sigmask(libc::SIG_SETMASK, &raw const self.previous, std::ptr::null_mut());
        }
    }
}

/// Ends a child the way `Process.terminate()` did, then reaps it: SIGTERM to its process group
/// when it leads one (to the process alone otherwise), SIGKILL once `grace` passes, then `wait`.
/// A child that already exited is only reaped, so a recycled PID is never signalled.
pub fn terminate_child(child: &mut std::process::Child, grace: std::time::Duration) {
    if !matches!(child.try_wait(), Ok(None)) {
        let _ = child.wait();
        return;
    }
    let pid = child.id() as i32;
    let group = owned_process_group(pid);
    signal_pid_or_group(pid, group, libc::SIGTERM);
    let deadline = std::time::Instant::now() + grace;
    while std::time::Instant::now() < deadline {
        if !matches!(child.try_wait(), Ok(None)) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    signal_pid_or_group(pid, group, libc::SIGKILL);
    let _ = child.wait();
}

/// Ends `child` like `terminate_child` on a background thread, so the caller returns at once.
pub fn terminate_child_detached(mut child: std::process::Child, grace: std::time::Duration) {
    std::thread::spawn(move || terminate_child(&mut child, grace));
}

/// Sends SIGTERM to every process in `list` now and, on a background thread once `grace` passes,
/// SIGKILL to those still running. Each signal checks the birth time, so a recycled PID is spared.
pub fn terminate_processes(list: Vec<OwnedProcess>, grace: std::time::Duration) {
    for p in &list {
        p.signal(libc::SIGTERM);
    }
    std::thread::spawn(move || {
        std::thread::sleep(grace);
        for p in list {
            p.signal(libc::SIGKILL);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_marker(tag: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "rota-term-{tag}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ))
    }

    /// Probe and runner children were sent SIGKILL, so a CLI never ran its TERM cleanup.
    #[test]
    fn terminate_child_sends_term_to_the_group_and_reaps() {
        use std::os::unix::process::CommandExt;
        let marker = temp_marker("trap");
        let _ = std::fs::remove_file(&marker);
        let script = format!(
            "trap 'echo term > \"{}\"; exit 0' TERM; echo ready; while :; do sleep 0.05; done",
            marker.display()
        );
        let mut child = std::process::Command::new("/bin/sh")
            .args(["-c", &script])
            .stdout(std::process::Stdio::piped())
            .process_group(0)
            .spawn()
            .expect("spawn trap script");
        let mut ready = [0u8; 6];
        let _ = std::io::Read::read_exact(child.stdout.as_mut().unwrap(), &mut ready);
        let pid = child.id() as i32;
        terminate_child(&mut child, std::time::Duration::from_secs(3));
        let text = std::fs::read_to_string(&marker).unwrap_or_default();
        let _ = std::fs::remove_file(&marker);
        assert_eq!(
            text.trim(),
            "term",
            "the child must receive SIGTERM before SIGKILL"
        );
        // SAFETY: probing a reaped PID; ECHILD proves it is no longer our zombie.
        let reaped = unsafe { libc::waitpid(pid, std::ptr::null_mut(), libc::WNOHANG) };
        assert_eq!(reaped, -1);
    }

    #[test]
    fn current_process_is_captured_and_exists() {
        let pid = std::process::id() as i32;
        let me = OwnedProcess::capture(pid).expect("capture self");
        assert_eq!(me.pid, pid);
        assert!(me.exists());

        let mut forged = me;
        forged.seconds = forged.seconds.wrapping_add(100);
        assert!(!forged.exists());
    }

    /// `proc_listchildpids` returns a count of PIDs, not bytes: read as bytes, a process with
    /// fewer than four children had none, and Stop left a session's agent running (2026-11-26).
    #[test]
    fn descendants_reach_every_level() {
        let mut proc = std::process::Command::new("/bin/sh")
            .args(["-c", "/bin/sh -c 'sleep 30 & wait' & wait"])
            .spawn()
            .expect("spawn nested sh");
        let root = OwnedProcess::capture(proc.id() as i32).expect("capture root sh");
        let mut found = Vec::new();
        for _ in 0..50 {
            if found.len() >= 2 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
            found = root.descendants();
        }
        let _ = proc.kill();
        let _ = proc.wait();
        for child in &found {
            child.signal(libc::SIGKILL);
        }
        assert_eq!(
            found.len(),
            2,
            "expected inner shell and its sleep, got {found:?}"
        );
    }
}
