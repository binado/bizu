use nix::{
    sys::signal::{Signal, kill},
    unistd::Pid,
};
use std::{
    fs,
    path::Path,
    process::{Child, Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};
use tempfile::{TempDir, tempdir};

const JOB: &str = r#"# A
Produces:

- `result`

```sh run
echo partial > result
touch ready
i=0
while test ! -e release; do
    i=$((i+1))
    test "$i" -lt 500
    sleep 0.02
done
touch survived
```
"#;

fn fixture(doc: &str) -> TempDir {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("methods.md"), doc).unwrap();
    fs::write(dir.path().join("result"), "original").unwrap();
    dir
}

fn spawn(dir: &Path, mut cmd: Command, jobs: &str) -> Child {
    cmd.args(["run", "methods.md", "--jobs", jobs])
        .current_dir(dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

fn roda() -> Command {
    Command::new(env!("CARGO_BIN_EXE_roda"))
}

fn wait_until(mut condition: impl FnMut() -> bool) {
    let start = Instant::now();
    while !condition() {
        assert!(start.elapsed() < Duration::from_secs(10), "timed out");
        thread::sleep(Duration::from_millis(10));
    }
}

fn send(child: &Child, signal: Signal) {
    kill(Pid::from_raw(child.id() as i32), signal).unwrap();
}

/// Collect output without waiting for detached processes to close the pipes.
fn wait_within(mut child: Child, limit: Duration) -> Output {
    let start = Instant::now();
    while child.try_wait().unwrap().is_none() {
        if start.elapsed() > limit {
            child.kill().unwrap();
            panic!("roda did not exit within {limit:?}");
        }
        thread::sleep(Duration::from_millis(10));
    }
    child.wait_with_output().unwrap()
}

#[test]
fn termination_signals_stop_the_job_and_restore_outputs() {
    for signal in [Signal::SIGINT, Signal::SIGTERM, Signal::SIGHUP] {
        for jobs in ["1", "2"] {
            let dir = fixture(JOB);
            let child = spawn(dir.path(), roda(), jobs);
            wait_until(|| dir.path().join("ready").exists());
            send(&child, signal);
            // A repeated signal must not skip the restore.
            send(&child, signal);
            // An unreaped shell would hold the group for the full two-second grace period.
            let out = wait_within(child, Duration::from_millis(1500));
            assert_eq!(out.status.code(), Some(128 + signal as i32));
            let stderr = String::from_utf8(out.stderr).unwrap();
            assert_eq!(stderr, format!("interrupted a\ninterrupted by {signal}\n"));
            let result = fs::read_to_string(dir.path().join("result")).unwrap();
            assert_eq!(result, "original");
            fs::write(dir.path().join("release"), "").unwrap();
            thread::sleep(Duration::from_millis(100));
            assert!(!dir.path().join("survived").exists());
        }
    }
}

#[test]
fn nohup_keeps_hangups_ignored() {
    let dir = fixture(JOB);
    let mut cmd = Command::new("sh");
    cmd.args(["-c", "trap '' HUP; exec \"$0\" \"$@\""])
        .arg(env!("CARGO_BIN_EXE_roda"));
    let child = spawn(dir.path(), cmd, "1");
    wait_until(|| dir.path().join("ready").exists());
    send(&child, Signal::SIGHUP);
    thread::sleep(Duration::from_millis(100));
    fs::write(dir.path().join("release"), "").unwrap();
    let out = wait_within(child, Duration::from_secs(5));
    assert!(out.status.success(), "{:?}", out.stderr);
    assert!(dir.path().join("survived").exists());
}

// `seq` output larger than a pipe shows that the bounded drain keeps the job's own output.
const DETACHED: &str = r#"# A

```sh run
perl -MPOSIX -e 'POSIX::setsid(); open my $f, ">", "detached"; sleep 6' &
while test ! -e detached; do sleep 0.02; done
seq 1 100000
```
"#;

#[test]
fn detached_process_cannot_hold_a_parallel_run() {
    let dir = fixture(DETACHED);
    let start = Instant::now();
    let status = roda()
        .args(["run", "methods.md", "--jobs", "2"])
        .current_dir(dir.path())
        .stdout(fs::File::create(dir.path().join("stdout")).unwrap())
        .status()
        .unwrap();
    assert!(status.success());
    assert!(start.elapsed() < Duration::from_secs(4));
    let log = fs::read_to_string(dir.path().join(".roda/a.log")).unwrap();
    assert!(log.lines().eq((1..=100_000).map(|n| n.to_string())));
    let stdout = fs::read_to_string(dir.path().join("stdout")).unwrap();
    assert!(stdout.lines().eq((1..=100_000).map(|n| format!("[a] {n}"))));
}

#[test]
fn interrupt_does_not_wait_for_blocked_stdout() {
    let dir = fixture(
        "# A\nProduces:\n\n- `result`\n\n```sh run\ntouch ready\nseq 1 200000\necho new > result\n```\n",
    );
    // Nothing reads the piped stdout, so the copy blocks once the pipe fills.
    let child = spawn(dir.path(), roda(), "2");
    wait_until(|| dir.path().join("ready").exists());
    thread::sleep(Duration::from_millis(300));
    send(&child, Signal::SIGINT);
    let out = wait_within(child, Duration::from_secs(4));
    assert_eq!(out.status.code(), Some(130));
    let result = fs::read_to_string(dir.path().join("result")).unwrap();
    assert_eq!(result, "original");
}
