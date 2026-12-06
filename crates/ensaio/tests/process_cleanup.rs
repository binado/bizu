use std::{fs, thread, time::Duration};

mod common;
use common::{Daemon, fixture, text};

#[test]
fn failed_job_stops_background_writer() {
    let daemon = Daemon::start(1);
    let dir = fixture(
        r#"# A

```sh
(
    trap '' TERM
    touch ready
    i=0
    while test ! -e release; do
        i=$((i+1))
        test "$i" -lt 300 || exit 0
        sleep 0.02
    done
    echo overwritten > result
) </dev/null >/dev/null 2>&1 &
while test ! -e ready; do sleep 0.02; done
exit 3
```
"#,
    );
    let result = dir.path().join("result");
    fs::write(&result, "original").unwrap();
    let output = daemon.run(dir.path(), &["methods.md"]).output().unwrap();
    assert!(!output.status.success());
    assert!(text(&output.stderr).contains("shell exited with exit status: 3"));
    fs::write(dir.path().join("release"), "").unwrap();
    thread::sleep(Duration::from_millis(100));
    assert_eq!(fs::read_to_string(&result).unwrap(), "original");
}

#[test]
fn successful_job_stops_background_process() {
    let daemon = Daemon::start(1);
    let dir = fixture(
        r#"# A

```sh
echo foreground > result
echo finished
(
    trap 'exit 0' TERM
    touch ready
    sleep 1
    echo overwritten > result
) &
while test ! -e ready; do sleep 0.02; done
```
"#,
    );
    let output = daemon.run(dir.path(), &["methods.md"]).output().unwrap();
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), "finished\n");
    thread::sleep(Duration::from_millis(1500));
    assert_eq!(
        fs::read_to_string(dir.path().join("result")).unwrap(),
        "foreground\n"
    );
}
