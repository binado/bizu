//! `ens run --vai` against a vai daemon served from this test process.

use nix::{
    sys::signal::{Signal, kill},
    unistd::Pid,
};
use std::{
    fs,
    num::NonZeroU32,
    os::unix::net::UnixStream,
    path::Path,
    process::{Child, Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;
use vai_api::{Client, JobState, Paths, Status};
use vai_daemon::Config;

/// A daemon with its own state directory, found by `ens` through `XDG_STATE_HOME`.
struct Daemon {
    // Short, so the socket path fits in `sun_path`.
    state: TempDir,
}

impl Daemon {
    fn start(cpus: u32) -> Self {
        let state = tempfile::Builder::new().tempdir_in("/tmp").unwrap();
        let paths = Paths::new(state.path().join("vai"));
        let config = Config::new(NonZeroU32::new(cpus).unwrap()).with_grace(Duration::from_secs(1));
        let socket = paths.socket();
        thread::spawn(move || vai_daemon::serve(paths, config));
        wait_until(|| UnixStream::connect(&socket).is_ok());
        Self { state }
    }

    fn ens(&self, dir: &Path, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_ens"));
        cmd.current_dir(dir)
            .env("XDG_STATE_HOME", self.state.path())
            .args(["run", "--vai"])
            .args(args);
        cmd
    }

    fn jobs(&self) -> Vec<(String, JobState)> {
        let client = Client::new(Paths::new(self.state.path().join("vai")));
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime
            .block_on(client.ps(Status::default()))
            .unwrap()
            .into_iter()
            .map(|job| (job.label().unwrap().to_owned(), job.state()))
            .collect()
    }
}

fn fixture(doc: &str) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("methods.md"), doc).unwrap();
    dir
}

fn wait_until(mut condition: impl FnMut() -> bool) {
    let start = Instant::now();
    while !condition() {
        assert!(start.elapsed() < Duration::from_secs(10), "timed out");
        thread::sleep(Duration::from_millis(10));
    }
}

fn text(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).unwrap()
}

const CHAIN: &str = r#"---
ensaio:
  params:
    GREETING: hello
---

# Data

```sh
echo "$GREETING" > data.txt
pwd
echo to stderr >&2
```

# Fit

Depends on:

- [Data](#data)

```bash
cat data.txt
```
"#;

#[test]
fn jobs_run_in_dependency_order_in_the_document_directory() {
    let daemon = Daemon::start(2);
    let dir = fixture(CHAIN);
    let output = daemon
        .ens(dir.path(), &["methods.md", "--set", "GREETING=hi"])
        .output()
        .unwrap();
    let stderr = text(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    let here = dir.path().canonicalize().unwrap();
    assert_eq!(text(&output.stdout), format!("{}\nhi\n", here.display()));
    assert!(stderr.contains("data: vai job 1\n"), "{stderr}");
    assert!(stderr.contains("to stderr\n"), "{stderr}");
    assert!(stderr.contains("fit: vai job 2\n"), "{stderr}");
    assert_eq!(
        daemon.jobs(),
        [
            ("data".to_owned(), JobState::Succeeded),
            ("fit".to_owned(), JobState::Succeeded)
        ]
    );
}

#[test]
fn a_failed_job_skips_its_dependents() {
    let daemon = Daemon::start(2);
    let dir = fixture(&CHAIN.replace("pwd", "exit 3"));
    let output = daemon.ens(dir.path(), &["methods.md"]).output().unwrap();
    let stderr = text(&output.stderr);
    assert!(!output.status.success());
    assert!(
        stderr.contains("job data: shell exited with exit status: 3"),
        "{stderr}"
    );
    assert!(stderr.contains("skipped fit"), "{stderr}");
    assert_eq!(daemon.jobs(), [("data".to_owned(), JobState::Failed)]);
}

#[test]
fn jobs_conflicts_with_vai() {
    let daemon = Daemon::start(1);
    let dir = fixture(CHAIN);
    let output = daemon
        .ens(dir.path(), &["methods.md", "--jobs", "2"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(daemon.jobs().is_empty());
}

/// Collect output without waiting for detached processes to close the pipes.
fn wait_within(mut child: Child, limit: Duration) -> Output {
    let start = Instant::now();
    while child.try_wait().unwrap().is_none() {
        if start.elapsed() > limit {
            child.kill().unwrap();
            panic!("ens did not exit within {limit:?}");
        }
        thread::sleep(Duration::from_millis(10));
    }
    child.wait_with_output().unwrap()
}

#[test]
fn a_termination_signal_cancels_the_job() {
    let daemon = Daemon::start(1);
    let dir = fixture("# Slow\n\n```sh\ntouch ready\nsleep 30\n```\n");
    let child = daemon
        .ens(dir.path(), &["methods.md"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    wait_until(|| dir.path().join("ready").exists());
    kill(Pid::from_raw(child.id() as i32), Signal::SIGINT).unwrap();
    let output = wait_within(child, Duration::from_secs(10));
    let stderr = text(&output.stderr);
    assert_eq!(output.status.code(), Some(130), "{stderr}");
    assert!(stderr.contains("interrupted slow"), "{stderr}");
    assert_eq!(daemon.jobs(), [("slow".to_owned(), JobState::Cancelled)]);
}
