//! What the vai daemon records of the jobs `ens run` submits.

use nix::{
    sys::signal::{Signal, kill},
    unistd::Pid,
};
use std::{process::Stdio, time::Duration};
use vai_api::JobState;

mod common;
use common::{Daemon, fixture, text, wait_until, wait_within};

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
        .run(dir.path(), &["methods.md", "--set", "GREETING=hi"])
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
    let output = daemon.run(dir.path(), &["methods.md"]).output().unwrap();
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
#[allow(clippy::cast_possible_wrap)] // `pid_t` is `i32`; `Child::id` is that process id as `u32`
fn a_termination_signal_cancels_the_job() {
    let daemon = Daemon::start(1);
    let dir = fixture("# Slow\n\n```sh\ntouch ready\nsleep 30\n```\n");
    let child = daemon
        .run(dir.path(), &["methods.md"])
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

#[test]
fn ens_starts_the_daemon_from_its_own_executable() {
    // Short, so the socket path fits in `sun_path`.
    let state = tempfile::Builder::new().tempdir_in("/tmp").unwrap();
    let dir = fixture("# A\n\n```sh\necho \"${VAI_DAEMON_MODE:-unset}\"\n```\n");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_ens"))
        .current_dir(dir.path())
        .env("XDG_STATE_HOME", state.path())
        // Nothing to find on PATH: the daemon must come from `ens` itself.
        .env("PATH", "/usr/bin:/bin")
        .args(["run", "methods.md"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), "unset\n");
    let client = vai_api::Client::new(vai_api::Paths::new(state.path().join("vai")));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    assert!(
        runtime
            .block_on(client.stop_daemon(true, Duration::from_secs(10)))
            .unwrap()
    );
}

#[test]
fn frontmatter_interpreters_and_cpus_reach_the_job() {
    let daemon = Daemon::start(4);
    let dir = fixture(
        r#"---
ensaio:
  interpreters:
    awk: [awk, -f]
  cpus: 2
---

# Count

```awk
BEGIN { print "from awk" }
```

# Wide

Depends on:

- [Count](#count)

```sh cpus=3
echo "$OMP_NUM_THREADS"
```
"#,
    );
    let output = daemon.run(dir.path(), &["methods.md"]).output().unwrap();
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), "from awk\n3\n");
    let cpus: Vec<_> = daemon
        .records()
        .iter()
        .map(|job| (job.label().unwrap().to_owned(), job.cpus().get()))
        .collect();
    assert_eq!(cpus, [("count".to_owned(), 2), ("wide".to_owned(), 3)]);
}

#[test]
fn a_missing_required_command_submits_nothing() {
    let daemon = Daemon::start(1);
    let dir = fixture(
        "---\nensaio:\n  requires: [sh, ensaio-no-such-tool, ./bin/tool, tool]\n---\n\n# A\n\n```sh\ntrue\n```\n",
    );
    let output = daemon.run(dir.path(), &["methods.md"]).output().unwrap();
    let stderr = text(&output.stderr);
    assert!(!output.status.success());
    assert!(
        stderr.contains("missing required commands: ensaio-no-such-tool, ./bin/tool, tool\n"),
        "{stderr}"
    );
    assert_eq!(daemon.jobs(), [] as [(String, JobState); 0]);

    // A relative PATH entry is taken from the document directory, where jobs run, even when
    // `ens` runs elsewhere.
    std::fs::create_dir(dir.path().join("bin")).unwrap();
    let tool = dir.path().join("bin/tool");
    std::fs::write(&tool, "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&tool, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let document = dir.path().join("methods.md");
    let output = daemon
        .run(elsewhere.path(), &[document.to_str().unwrap()])
        .env("PATH", "bin:/usr/bin:/bin")
        .output()
        .unwrap();
    let stderr = text(&output.stderr);
    assert!(
        stderr.contains("missing required commands: ensaio-no-such-tool\n"),
        "{stderr}"
    );
}

#[test]
fn consecutive_fences_of_a_declared_language_share_one_process() {
    let daemon = Daemon::start(1);
    let dir = fixture(
        r#"---
ensaio:
  interpreters:
    shell: [sh, -eu]
---

# Fit

```shell
fit=done
```

The value carries over to the next fence.

```shell
echo "$fit"
```

```sh
echo "${fit:-unset}"
```
"#,
    );
    let output = daemon.run(dir.path(), &["methods.md"]).output().unwrap();
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), "done\nunset\n");
}
