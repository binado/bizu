use std::{
    fs,
    path::Path,
    process::{Command, Output},
};
use tempfile::{TempDir, tempdir};

const PAPER: &str = include_str!("fixtures/paper/methods.md");

fn fixture(doc: &str) -> TempDir {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("methods.md"), doc).unwrap();
    dir
}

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

fn run(dir: &TempDir, args: &[&str]) -> Output {
    command(dir.path(), &["run"]).args(args).output().unwrap()
}

fn ens(dir: &TempDir, args: &[&str]) -> String {
    success(command(dir.path(), args).output().unwrap())
}

#[test]
fn list_ends_each_row_with_the_first_sentence_of_the_description() {
    let dir = fixture(PAPER);
    let listing = ens(&dir, &["list", "methods.md"]);
    let rows: Vec<Vec<&str>> = listing.lines().map(|l| l.split('\t').collect()).collect();
    assert!(rows.iter().all(|row| row.len() == 4));
    let description = |id: &str| rows.iter().find(|row| row[0] == id).unwrap()[3];
    assert_eq!(
        description("#preparation"),
        "Prepares the observations that every later step uses."
    );
    assert_eq!(
        description("#fit-the-model"),
        "Fits one model per site using the cleaned data."
    );
    assert_eq!(
        description("#figure-2"),
        "Combines the fitted models into the second figure."
    );
    assert_eq!(description("#table-1"), "");
}

#[test]
fn help_shows_description_dependencies_and_outputs() {
    let dir = fixture(PAPER);
    assert_eq!(
        ens(&dir, &["help", "methods.md#fit-the-model"]),
        "Fit the model (#fit-the-model)\n\
         \n\
         Fits one model per site using the cleaned data. Results go under results/.\n\
         \n\
         Depends on:\n  #clean-observations\n\
         \n\
         Produces:\n  results/north/fit.csv\n  results/central/fit.csv\n  results/south/fit.csv\n"
    );
    assert_eq!(
        ens(&dir, &["help", "methods.md#table-1"]),
        "Table 1 (#table-1)\n\nDepends on:\n  #fit-the-model\n\nProduces:\n  table-1.csv\n"
    );
}

#[test]
fn help_without_a_fragment_lists_the_sections() {
    let dir = fixture(PAPER);
    assert_eq!(
        ens(&dir, &["help", "methods.md"]),
        ens(&dir, &["list", "methods.md"])
    );
}

#[test]
fn help_rejects_an_unknown_heading() {
    let dir = fixture(PAPER);
    let out = command(dir.path(), &["help", "methods.md#nope"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("unknown heading #nope"));
}

#[test]
fn execute_figure_then_whole_paper() {
    let dir = fixture(PAPER);
    success(run(
        &dir,
        &["methods.md#figure-2", "--set", "MIN_COVERAGE=0.90"],
    ));
    assert_eq!(
        fs::read_to_string(dir.path().join("figure-2.csv")).unwrap(),
        "0.90\n".repeat(3)
    );
    assert!(!dir.path().join("diagnostics.txt").exists());
    assert!(!dir.path().join("table-1.csv").exists());
    success(run(&dir, &["methods.md"]));
    assert!(dir.path().join("diagnostics.txt").exists());
    assert!(dir.path().join("table-1.csv").exists());
}

#[test]
fn partial_loop_restores_only_original_outputs() {
    let dir = fixture(&PAPER.replace("  cp data/", "  test \"$site\" != central\n  cp data/"));
    let old = dir.path().join("results/central/fit.csv");
    fs::create_dir_all(old.parent().unwrap()).unwrap();
    fs::write(&old, "old").unwrap();
    let out = run(&dir, &["methods.md#main-results"]);
    assert!(!out.status.success());
    assert_eq!(fs::read_to_string(old).unwrap(), "old");
    assert!(!dir.path().join("results/north/fit.csv").exists());
    assert!(String::from_utf8_lossy(&out.stderr).contains("skipped figure-2"));
}

#[test]
fn stale_file_cannot_satisfy_missing_output() {
    let dir = fixture("# A\nProduces:\n\n- `stale`\n- `partial`\n\n```sh\ntouch partial\n```");
    fs::write(dir.path().join("stale"), "original").unwrap();
    assert!(!run(&dir, &["methods.md"]).status.success());
    assert_eq!(
        fs::read_to_string(dir.path().join("stale")).unwrap(),
        "original"
    );
    assert!(!dir.path().join("partial").exists());
}

fn wait_for(path: &Path) {
    let start = std::time::Instant::now();
    while !path.exists() {
        assert!(
            start.elapsed().as_secs() < 10,
            "timed out waiting for {}",
            path.display()
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn interrupt_kills_descendant_before_restoring_output() {
    use nix::{
        sys::signal::{Signal, kill},
        unistd::Pid,
    };
    let dir = fixture(
        "# A\nProduces:\n\n- `result`\n\n```sh\necho partial > result\n(trap '' TERM; touch ready; while test ! -e release; do sleep 0.02; done; touch survived) &\nwait\n```",
    );
    fs::write(dir.path().join("result"), "original").unwrap();
    let mut child = command(dir.path(), &["run", "methods.md"]).spawn().unwrap();
    wait_for(&dir.path().join("ready"));
    kill(Pid::from_raw(child.id() as i32), Signal::SIGINT).unwrap();
    assert!(!child.wait().unwrap().success());
    assert_eq!(
        fs::read_to_string(dir.path().join("result")).unwrap(),
        "original"
    );
    fs::write(dir.path().join("release"), "").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert!(!dir.path().join("survived").exists());
}

use std::process::{Child, Stdio};

fn parallel(dir: &TempDir, target: &str) -> Child {
    command(dir.path(), &["run", target, "--jobs", "2"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

// Bound the gate so even a failed assertion cannot strand workers.
const GATE: &str = "i=0; while test ! -f release; do i=$((i+1)); test $i -lt 500; sleep 0.02; done";

#[test]
fn bounded_jobs_overlap_and_capture_both_streams() {
    let jobs = ["one","two","three","four"].map(|id| format!("# {id}\n```sh\nif mkdir slot1 2>/dev/null; then slot=slot1; else mkdir slot2; slot=slot2; fi\ntouch {id}\n{GATE}\necho {id}-out\necho {id}-err >&2\nrmdir \"$slot\"\n```\n"));
    let dir = fixture(&jobs.join("\n"));
    let child = parallel(&dir, "methods.md");
    for id in ["one", "two"] {
        wait_for(&dir.path().join(id));
    }
    for id in ["three", "four"] {
        assert!(!dir.path().join(id).exists());
    }
    fs::write(dir.path().join("release"), "").unwrap();
    let stdout = success(child.wait_with_output().unwrap());
    for id in ["one", "two", "three", "four"] {
        let log = fs::read_to_string(dir.path().join(format!(".ensaio/{id}.log"))).unwrap();
        assert_eq!(log, format!("{id}-out\n{id}-err\n"));
        for line in log.lines() {
            assert!(stdout.lines().any(|s| s == format!("[{id}] {line}")));
        }
    }
}

#[test]
fn ordinary_failure_drains_active_jobs_and_skips_pending() {
    let dir = fixture(&format!(
        "# Bad\n```sh\ni=0; while test ! -f active; do i=$((i+1)); test $i -lt 500; sleep 0.02; done\nexit 7\n```\n\n# Busy\n```sh\ntouch active\n{GATE}\ntouch finished\n```\n\n# Pending\n```sh\ntouch forbidden\n```"
    ));
    let stderr = dir.path().join("stderr");
    let mut child = command(dir.path(), &["run", "methods.md", "--jobs", "2"])
        .stderr(fs::File::create(&stderr).unwrap())
        .spawn()
        .unwrap();
    let start = std::time::Instant::now();
    while !fs::read_to_string(&stderr).unwrap().contains("job bad:") {
        assert!(start.elapsed().as_secs() < 8);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(child.try_wait().unwrap().is_none());
    fs::write(dir.path().join("release"), "").unwrap();
    assert!(!child.wait().unwrap().success());
    assert!(dir.path().join("finished").exists());
    assert!(!dir.path().join("forbidden").exists());
    assert!(
        fs::read_to_string(stderr)
            .unwrap()
            .contains("skipped pending")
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
        let dir = fixture(&doc);
        let child = parallel(&dir, "methods.md#main-results");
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
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(stderr.contains("skipped figure-2") && stderr.contains("skipped table-1"));
        }
    }
}

#[test]
fn output_path_cannot_traverse_external_symlink() {
    let dir =
        fixture("# A\nProduces:\n\n- `linked/output`\n\n```sh\necho changed > linked/output\n```");
    let external = tempdir().unwrap();
    fs::write(external.path().join("output"), "original").unwrap();
    std::os::unix::fs::symlink(external.path(), dir.path().join("linked")).unwrap();
    assert!(!run(&dir, &["methods.md"]).status.success());
    assert_eq!(
        fs::read_to_string(external.path().join("output")).unwrap(),
        "original"
    );
}

#[test]
fn interrupt_restores_both_active_jobs() {
    use nix::{
        sys::signal::{Signal, kill},
        unistd::Pid,
    };
    let jobs = ["one","two","three"].map(|id| format!("# {id}\nProduces:\n\n- `{id}`\n\n```sh\necho partial > {id}\ntouch {id}-started\n{GATE}\n```\n"));
    let dir = fixture(&jobs.join("\n"));
    for id in ["one", "two"] {
        fs::write(dir.path().join(id), "original").unwrap();
    }
    let child = parallel(&dir, "methods.md");
    for id in ["one", "two"] {
        wait_for(&dir.path().join(format!("{id}-started")));
    }
    kill(Pid::from_raw(child.id() as i32), Signal::SIGINT).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(!out.status.success());
    for id in ["one", "two"] {
        assert_eq!(fs::read_to_string(dir.path().join(id)).unwrap(), "original");
    }
    assert!(!dir.path().join("three-started").exists());
    assert!(String::from_utf8_lossy(&out.stderr).contains("skipped three"));
}
