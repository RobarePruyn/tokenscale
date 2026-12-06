//! cwd resolution helper, shared between server and ingest paths.
//!
//! `tokenscale-server::cwd_resolver` uses this at startup to build the
//! bidirectional raw-to-resolved map for the dashboard project filter
//! (v0.1.15). `tokenscale-store::commit_data` calls it at ingest time
//! to populate `session_commits.project_resolved` (v0.1.18 / Phase 2).
//!
//! Both call sites want the same shellout semantic, so the function
//! lives here in `tokenscale-core` where both can depend on it without
//! creating a cycle.

use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use tracing::{debug, warn};

/// How long one `git rev-parse` probe may run before it is killed.
///
/// A healthy probe returns in a few milliseconds. The limit exists for
/// the probes that never return on their own: on macOS, a probe of a
/// privacy-protected location (Documents, Desktop, Downloads, iCloud
/// Drive, a File Provider folder, a removable volume) blocks inside the
/// kernel until someone answers a consent dialog. A background service
/// has nobody watching the screen (Issue #16: `serve` stayed blocked for
/// over two hours).
pub const GIT_PROBE_TIMEOUT: Duration = Duration::from_secs(3);

/// How often a running probe is checked for completion.
const PROBE_POLL_INTERVAL: Duration = Duration::from_millis(5);

/// How one probe ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitProbe {
    /// The directory is inside a git work tree; this is its toplevel.
    Toplevel(String),
    /// git answered, and the answer was not a toplevel: not a
    /// repository, no such directory, or empty output.
    NotARepository,
    /// git did not answer within the limit and was killed.
    TimedOut,
    /// git could not be started at all.
    SpawnFailed(String),
}

/// Probe `raw_cwd` with `git -C <cwd> rev-parse --show-toplevel`,
/// giving up after `timeout`.
///
/// Blocking. Call it from a blocking context (`spawn_blocking`), and
/// never while holding a database write transaction: a probe can take
/// the full `timeout`.
#[must_use]
pub fn probe_git_toplevel(raw_cwd: &str, timeout: Duration) -> GitProbe {
    probe_with(
        Command::new("git")
            .arg("-C")
            .arg(raw_cwd)
            .arg("rev-parse")
            .arg("--show-toplevel"),
        timeout,
    )
}

/// Run a prepared probe command under a time limit. Split from
/// [`probe_git_toplevel`] so the timeout can be tested with a command
/// that is certain to hang.
fn probe_with(command: &mut Command, timeout: Duration) -> GitProbe {
    let spawned = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(error) => return GitProbe::SpawnFailed(error.to_string()),
    };

    // `rev-parse --show-toplevel` writes one short line, far below the
    // pipe buffer, so the child never blocks on a full pipe while this
    // loop waits for it to exit.
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() >= deadline => {
                // Kill and reap. A child stuck in the kernel still dies
                // on SIGKILL; `wait` then returns promptly.
                let _ = child.kill();
                let _ = child.wait();
                return GitProbe::TimedOut;
            }
            Ok(None) => std::thread::sleep(PROBE_POLL_INTERVAL),
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return GitProbe::SpawnFailed(error.to_string());
            }
        }
    };

    if !status.success() {
        return GitProbe::NotARepository;
    }
    let mut bytes = Vec::new();
    if let Some(mut pipe) = child.stdout.take() {
        // A read error leaves `bytes` empty, which is reported as "no
        // toplevel" below.
        let _ = pipe.read_to_end(&mut bytes);
    }
    let stdout = String::from_utf8_lossy(&bytes).trim().to_owned();
    if stdout.is_empty() {
        GitProbe::NotARepository
    } else {
        GitProbe::Toplevel(stdout)
    }
}

/// Resolve a raw cwd string to its git toplevel by shelling out
/// `git -C <cwd> rev-parse --show-toplevel`. Returns the toplevel on
/// success, the raw cwd unchanged on any failure.
///
/// Failure modes that fall through to raw:
/// - cwd no longer exists on disk
/// - cwd is not in a git repository
/// - git binary is not on PATH
/// - empty stdout (treated same as failure)
/// - git did not answer within [`GIT_PROBE_TIMEOUT`] (logged at WARN,
///   naming the directory)
///
/// Blocking, for up to [`GIT_PROBE_TIMEOUT`]; see
/// [`probe_git_toplevel`] for where it may be called.
#[must_use]
pub fn resolve_to_git_toplevel(raw_cwd: &str) -> String {
    match probe_git_toplevel(raw_cwd, GIT_PROBE_TIMEOUT) {
        GitProbe::Toplevel(toplevel) => toplevel,
        GitProbe::NotARepository => {
            // Typically "not a git repository" or "no such file or
            // directory". Common enough to log at debug, not warn.
            debug!(cwd = raw_cwd, "git rev-parse found no toplevel; falling back to raw");
            raw_cwd.to_owned()
        }
        GitProbe::TimedOut => {
            warn!(
                cwd = raw_cwd,
                timeout_seconds = GIT_PROBE_TIMEOUT.as_secs(),
                "git rev-parse did not answer and was stopped; using the raw path. \
                 On macOS this usually means a privacy prompt for this location is \
                 waiting on screen (System Settings, Privacy & Security, Files and Folders)."
            );
            raw_cwd.to_owned()
        }
        GitProbe::SpawnFailed(error) => {
            // git binary not on PATH, permission denied on the exec,
            // or some other system-level error. Less common; warn
            // because it points at a broken environment.
            warn!(cwd = raw_cwd, error = %error, "git rev-parse failed to execute; falling back to raw");
            raw_cwd.to_owned()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_probe_that_never_answers_is_stopped_at_the_limit() {
        let started = Instant::now();
        let outcome = probe_with(Command::new("sleep").arg("30"), Duration::from_millis(150));
        assert_eq!(outcome, GitProbe::TimedOut);
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "the probe must return near its limit, not when the child would have exited"
        );
    }

    #[test]
    fn a_missing_directory_is_not_a_repository() {
        let outcome = probe_git_toplevel(
            "/nonexistent/path/that/definitely/does/not/exist",
            GIT_PROBE_TIMEOUT,
        );
        assert_eq!(outcome, GitProbe::NotARepository);
        assert_eq!(
            resolve_to_git_toplevel("/nonexistent/path/that/definitely/does/not/exist"),
            "/nonexistent/path/that/definitely/does/not/exist"
        );
    }

    #[test]
    fn a_missing_binary_is_a_spawn_failure() {
        let outcome = probe_with(
            &mut Command::new("tokenscale-no-such-binary-for-test"),
            Duration::from_secs(1),
        );
        assert!(matches!(outcome, GitProbe::SpawnFailed(_)));
    }
}
