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
