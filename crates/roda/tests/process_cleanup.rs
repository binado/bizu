use std::{fs, process::Command, thread, time::Duration};

#[test]
fn missing_output_stops_background_writer_before_restoring() {
    for jobs in ["1", "2"] {
        let dir = tempfile::tempdir().unwrap();
        let result = dir.path().join("result");
        fs::write(&result, "original").unwrap();
        fs::write(
            dir.path().join("methods.md"),
            r#"# A
Produces:

- `result`
- `missing`

```sh run
echo partial > result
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
```
"#,
        )
        .unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_roda"))
            .args(["run", "methods.md", "--jobs", jobs])
            .current_dir(dir.path())
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(
            String::from_utf8_lossy(&output.stderr)
                .contains("missing declared output file missing")
        );
        fs::write(dir.path().join("release"), "").unwrap();
        thread::sleep(Duration::from_millis(100));
        assert_eq!(fs::read_to_string(&result).unwrap(), "original");
    }
}

#[test]
fn successful_job_stops_background_process_holding_log_pipe() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("methods.md"),
        r#"# A
Produces:

- `result`

```sh run
echo foreground > result
echo finished
(
    trap 'exit 0' TERM
    touch ready
    sleep 4
    echo overwritten > result
) &
while test ! -e ready; do sleep 0.02; done
```
"#,
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_roda"))
        .args(["run", "methods.md", "--jobs", "2"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    assert!(output.stdout.starts_with(b"[a] finished\n"));
    assert_eq!(
        fs::read_to_string(dir.path().join("result")).unwrap(),
        "foreground\n"
    );
}
