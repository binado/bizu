use nix::{
    sys::signal::{Signal, kill},
    unistd::Pid,
};
use std::{
    fs,
    path::Path,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

mod common;
use common::{Daemon, fixture, text, wait_until, wait_within};

const JOB: &str = r#"# A

```sh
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

fn spawn(dir: &Path, mut cmd: Command) -> Child {
    cmd.current_dir(dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

// `pid_t` is `i32`; `Child::id` is that process id as `u32`.
#[allow(clippy::cast_possible_wrap)]
fn send(child: &Child, signal: Signal) {
    kill(Pid::from_raw(child.id() as i32), signal).unwrap();
}

#[test]
fn termination_signals_stop_the_job() {
    for signal in [Signal::SIGINT, Signal::SIGTERM, Signal::SIGHUP] {
        let daemon = Daemon::start(1);
        let dir = fixture(JOB);
        let child = spawn(dir.path(), daemon.run(dir.path(), &["methods.md"]));
        wait_until(|| dir.path().join("ready").exists());
        send(&child, signal);
        // A repeated signal must not cut the shutdown short.
        send(&child, signal);
        let out = wait_within(child, Duration::from_secs(3));
        assert_eq!(out.status.code(), Some(128 + signal as i32));
        assert_eq!(
            text(&out.stderr),
            format!("a: vai job 1\ninterrupted a\ninterrupted by {signal}\n")
        );
        fs::write(dir.path().join("release"), "").unwrap();
        thread::sleep(Duration::from_millis(100));
        assert!(!dir.path().join("survived").exists());
    }
}

#[test]
fn nohup_keeps_hangups_ignored() {
    let daemon = Daemon::start(1);
    let dir = fixture(JOB);
    let mut cmd = Command::new("sh");
    cmd.args(["-c", "trap '' HUP; exec \"$0\" \"$@\""])
        .arg(env!("CARGO_BIN_EXE_bizu"))
        .args(["run", "methods.md"]);
    let state = daemon.bizu(dir.path());
    cmd.envs(state.get_envs().filter_map(|(k, v)| Some((k, v?))));
    let child = spawn(dir.path(), cmd);
    wait_until(|| dir.path().join("ready").exists());
    send(&child, Signal::SIGHUP);
    thread::sleep(Duration::from_millis(100));
    fs::write(dir.path().join("release"), "").unwrap();
    let out = wait_within(child, Duration::from_secs(5));
    assert!(out.status.success(), "{:?}", out.stderr);
    assert!(dir.path().join("survived").exists());
}

#[test]
fn detached_process_cannot_hold_the_run() {
    let daemon = Daemon::start(1);
    let dir = fixture(
        "# A\n\n```sh\nperl -MPOSIX -e 'POSIX::setsid(); open my $f, \">\", \"detached\"; sleep 6' &\n\
         while test ! -e detached; do sleep 0.02; done\nseq 1 100000\n```\n",
    );
    let start = Instant::now();
    let out = daemon.run(dir.path(), &["methods.md"]).output().unwrap();
    assert!(out.status.success());
    assert!(start.elapsed() < Duration::from_secs(4));
    assert!(
        text(&out.stdout)
            .lines()
            .eq((1..=100_000).map(|n| n.to_string()))
    );
}

#[test]
fn interrupt_does_not_wait_for_blocked_stdout() {
    let daemon = Daemon::start(1);
    let dir = fixture("# A\n\n```sh\nseq 1 200000\ntouch done\n```\n");
    // Nothing reads the piped stdout, so writing the job's output blocks once the pipe fills.
    let child = spawn(dir.path(), daemon.run(dir.path(), &["methods.md"]));
    wait_until(|| dir.path().join("done").exists());
    thread::sleep(Duration::from_millis(500));
    send(&child, Signal::SIGINT);
    let out = wait_within(child, Duration::from_secs(4));
    assert_eq!(out.status.code(), Some(130));
    assert!(text(&out.stderr).contains("interrupted a\n"));
}
