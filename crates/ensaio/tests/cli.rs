use nix::pty::{Winsize, openpty};
use std::{
    fs,
    io::Read,
    path::Path,
    process::{Child, Command, Output, Stdio},
};
use tempfile::TempDir;

mod common;
use common::{Daemon, fixture, text, wait_for};
use vai_api::JobState;

const PAPER: &str = include_str!("fixtures/paper/methods.md");

fn command(dir: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_ens"));
    cmd.current_dir(dir).args(args);
    cmd
}

fn success(output: Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn list_wraps_at_terminal_width_and_repeats_guides() {
    let paper = PAPER.replace(
        "## Diagnostics",
        "## 性能レポートを確認するためのテスト {#diagnostics}",
    );
    let dir = fixture(&paper);
    let listing = list_in_pty(&dir, 32);
    assert!(
        listing
            .lines()
            .all(|line| textwrap::core::display_width(line) <= 32),
        "{listing}",
    );
    for lines in [
        "  │  └─ Clean observations\n  │     #clean-observations\n  │     methods.md:13",
        "  │  Fits one model per site\n  │  using the cleaned data.",
        "  │  Depends on\n  │  #clean-observations",
        "  ├─ 性能レポートを確認するため\n  │  のテスト  #diagnostics",
    ] {
        assert!(listing.contains(lines), "{listing}");
    }
}

#[test]
fn list_keeps_fragments_whole_when_wrapping() {
    let dir = fixture(PAPER);
    let listing = list_in_pty(&dir, 14);
    for token in ["#clean-observations", "methods.md:13"] {
        assert!(listing.contains(token), "{listing}");
    }
}

#[test]
fn list_exits_quietly_when_stdout_is_closed() {
    let dir = fixture(PAPER);
    let mut child = command(dir.path(), &["list", "methods.md"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
}

fn list_in_pty(dir: &TempDir, columns: u16) -> String {
    let size = Winsize {
        ws_row: 40,
        ws_col: columns,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    let pty = openpty(&size, None).unwrap();
    let child = command(dir.path(), &["list", "methods.md", "-v"])
        .env("NO_COLOR", "1")
        .stdout(pty.slave)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let mut listing = String::new();
    if let Err(error) = fs::File::from(pty.master).read_to_string(&mut listing) {
        assert_eq!(error.raw_os_error(), Some(nix::libc::EIO));
    }
    success(child.wait_with_output().unwrap());
    listing.replace("\r\n", "\n")
}

#[test]
fn execute_figure_then_whole_paper() {
    let daemon = Daemon::start(2);
    let dir = fixture(PAPER);
    success(
        daemon
            .run(
                dir.path(),
                &["methods.md#figure-2", "--set", "MIN_COVERAGE=0.90"],
            )
            .output()
            .unwrap(),
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("figure-2.csv")).unwrap(),
        "0.90\n".repeat(3)
    );
    assert!(!dir.path().join("diagnostics.txt").exists());
    assert!(!dir.path().join("table-1.csv").exists());
    success(daemon.run(dir.path(), &["methods.md"]).output().unwrap());
    assert!(dir.path().join("diagnostics.txt").exists());
    assert!(dir.path().join("table-1.csv").exists());
}

#[test]
fn failed_prerequisite_skips_consumers() {
    let daemon = Daemon::start(2);
    let dir = fixture(&PAPER.replace("  cp data/", "  test \"$site\" != central\n  cp data/"));
    let out = daemon
        .run(dir.path(), &["methods.md#main-results"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(!dir.path().join("figure-2.csv").exists());
    assert!(text(&out.stderr).contains("skipped figure-2"));
}

#[test]
fn run_prints_each_job_output() {
    let daemon = Daemon::start(1);
    let dir = fixture("# Figure\n\n```sh\necho 0.80\n```\n\n```sh\necho done\n```\n");
    let out = daemon.run(dir.path(), &["methods.md"]).output().unwrap();
    assert_eq!(success(out), "0.80\ndone\n");
}

#[test]
fn fences_run_in_order_in_fresh_shells() {
    // The `sh` fence exports a variable that the `bash` fence must not see. Bash runs with
    // `pipefail`, so its `false | true` fails the job.
    let daemon = Daemon::start(1);
    let dir = fixture(
        "# Script\n\n```sh\nexport ENSAIO_TEST_PRIVATE=1\necho first > order\nfalse | true\n```\n\n\
         ```bash\ntest -z \"${ENSAIO_TEST_PRIVATE:-}\"\ngrep first order\necho second >> order\n\
         false | true\necho unreachable\n```\n",
    );
    let out = daemon.run(dir.path(), &["methods.md"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(text(&out.stdout), "first\n");
    assert_eq!(
        text(&out.stderr),
        "script: vai job 1\n\
         fence at line 9 failed\n\
         job script: shell exited with exit status: 1\n\
         Error: 1 job(s) failed\n"
    );
}

#[test]
#[allow(clippy::cast_possible_wrap)] // `pid_t` is `i32`; `Child::id` is that process id as `u32`
fn interrupt_kills_descendants() {
    use nix::{
        sys::signal::{Signal, kill},
        unistd::Pid,
    };
    let daemon = Daemon::start(1);
    let dir = fixture(
        "# A\n```sh\n(trap '' TERM; touch ready; while test ! -e release; do sleep 0.02; done; touch survived) &\nwait\n```",
    );
    let mut child = daemon.run(dir.path(), &["methods.md"]).spawn().unwrap();
    wait_for(&dir.path().join("ready"));
    kill(Pid::from_raw(child.id() as i32), Signal::SIGINT).unwrap();
    assert!(!child.wait().unwrap().success());
    fs::write(dir.path().join("release"), "").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert!(!dir.path().join("survived").exists());
}

fn spawn(daemon: &Daemon, dir: &TempDir, target: &str) -> Child {
    daemon
        .run(dir.path(), &[target])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

// Bound the gate so even a failed assertion cannot strand workers.
const GATE: &str = "i=0; while test ! -f release; do i=$((i+1)); test $i -lt 500; sleep 0.02; done";

#[test]
fn the_daemon_budget_bounds_jobs_and_output_stays_whole() {
    // Each job registers itself, then records how many jobs are registered,
    // itself included. Registering before counting means a bound violation
    // is always seen by at least one job.
    let jobs = ["one", "two", "three", "four"].map(|id| {
        format!(
            "# {id}\n```sh\ntouch running-{id}\nset -- running-*\necho $# > seen-{id}\ntouch {id}\n{GATE}\necho {id}-out\necho {id}-err >&2\necho {id}-more\nrm running-{id}\n```\n"
        )
    });
    let daemon = Daemon::start(2);
    let dir = fixture(&jobs.join("\n"));
    let child = spawn(&daemon, &dir, "methods.md");
    let started = || {
        ["one", "two", "three", "four"]
            .iter()
            .filter(|id| dir.path().join(id).exists())
            .count()
    };
    common::wait_until(|| started() == 2);
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert_eq!(started(), 2);
    fs::write(dir.path().join("release"), "").unwrap();
    let out = child.wait_with_output().unwrap();
    let stderr = text(&out.stderr).to_owned();
    let stdout = success(out);
    for id in ["one", "two", "three", "four"] {
        let seen = fs::read_to_string(dir.path().join(format!("seen-{id}"))).unwrap();
        assert!(
            seen.trim().parse::<usize>().unwrap() <= 2,
            "{id} saw {seen}"
        );
        assert!(
            stdout.contains(&format!("{id}-out\n{id}-more\n")),
            "{stdout}"
        );
        assert!(stderr.contains(&format!("{id}-err\n")), "{stderr}");
    }
}

#[test]
fn a_failure_lets_submitted_jobs_finish_and_skips_dependents() {
    let daemon = Daemon::start(2);
    let dir = fixture(&format!(
        "# Bad\n```sh\ni=0; while test ! -f active; do i=$((i+1)); test $i -lt 500; sleep 0.02; done\nexit 7\n```\n\n# Busy\n```sh\ntouch active\n{GATE}\ntouch finished\n```\n\n# After\n\nDepends on:\n\n- [Bad](#bad)\n\n```sh\ntouch forbidden\n```"
    ));
    let stderr = dir.path().join("stderr");
    let mut child = daemon
        .run(dir.path(), &["methods.md"])
        .stderr(fs::File::create(&stderr).unwrap())
        .spawn()
        .unwrap();
    common::wait_until(|| fs::read_to_string(&stderr).unwrap().contains("job bad:"));
    assert!(child.try_wait().unwrap().is_none());
    fs::write(dir.path().join("release"), "").unwrap();
    assert!(!child.wait().unwrap().success());
    assert!(dir.path().join("finished").exists());
    assert!(!dir.path().join("forbidden").exists());
    assert!(
        fs::read_to_string(stderr)
            .unwrap()
            .contains("skipped after")
    );
}

#[test]
fn shared_fit_releases_both_consumers_only_after_success() {
    for fail in [false, true] {
        let script = format!(
            "echo started >> starts\ntouch ready\n{GATE}\n{}\nfor site",
            if fail { "exit 8" } else { "true" }
        );
        let doc = PAPER
            .replace("for site", &script)
            .replace("cat results/", "touch figure-start\ncat results/")
            .replace("wc -l results/", "touch table-start\nwc -l results/");
        let daemon = Daemon::start(2);
        let dir = fixture(&doc);
        let child = spawn(&daemon, &dir, "methods.md#main-results");
        wait_for(&dir.path().join("ready"));
        for name in ["figure-start", "table-start"] {
            assert!(!dir.path().join(name).exists());
        }
        fs::write(dir.path().join("release"), "").unwrap();
        let out = child.wait_with_output().unwrap();
        assert_eq!(out.status.success(), !fail);
        assert_eq!(
            fs::read_to_string(dir.path().join("starts")).unwrap(),
            "started\n"
        );
        for name in ["figure-start", "table-start"] {
            assert_eq!(dir.path().join(name).exists(), !fail);
        }
        if fail {
            let stderr = text(&out.stderr);
            assert!(stderr.contains("skipped figure-2") && stderr.contains("skipped table-1"));
        }
    }
}

#[test]
#[allow(clippy::cast_possible_wrap)] // `pid_t` is `i32`; `Child::id` is that process id as `u32`
fn interrupt_stops_active_jobs_and_cancels_queued_ones() {
    use nix::{
        sys::signal::{Signal, kill},
        unistd::Pid,
    };
    let jobs = ["one", "two", "three"]
        .map(|id| format!("# {id}\n```sh\ntouch {id}-started\n{GATE}\n```\n"));
    let daemon = Daemon::start(2);
    let dir = fixture(&jobs.join("\n"));
    let child = spawn(&daemon, &dir, "methods.md");
    let started = || {
        ["one", "two", "three"]
            .iter()
            .filter(|id| dir.path().join(format!("{id}-started")).exists())
            .count()
    };
    common::wait_until(|| started() == 2);
    kill(Pid::from_raw(child.id() as i32), Signal::SIGINT).unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(130));
    assert_eq!(started(), 2);
    let stderr = text(&out.stderr);
    for id in ["one", "two", "three"] {
        assert!(stderr.contains(&format!("interrupted {id}\n")), "{stderr}");
    }
    assert_eq!(
        daemon
            .jobs()
            .iter()
            .map(|(_, state)| *state)
            .collect::<Vec<_>>(),
        [JobState::Cancelled; 3]
    );
}
