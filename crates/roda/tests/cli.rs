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
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_roda"));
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
fn figure_plan_launches_no_shell() {
    let dir = fixture(PAPER);
    let stdout = success(
        command(dir.path(), &["plan", "methods.md#figure-2"])
            .output()
            .unwrap(),
    );
    let jobs: Vec<_> = stdout
        .lines()
        .filter_map(|s| s.strip_prefix("job "))
        .map(|s| s.split('\t').next().unwrap())
        .collect();
    assert_eq!(jobs, ["clean-observations", "fit-the-model", "figure-2"]);
    let edges: Vec<_> = stdout.lines().filter(|s| s.contains('→')).collect();
    assert_eq!(
        edges,
        [
            "clean-observations → fit-the-model",
            "fit-the-model → figure-2"
        ]
    );
    assert!(stdout.contains("param MIN_COVERAGE=0.80"));
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

fn run(dir: &TempDir, args: &[&str]) -> Output {
    command(dir.path(), &["run"]).args(args).output().unwrap()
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
fn fences_run_in_order_in_fresh_shells() {
    let dir = fixture(
        "# Script\n```sh run\nexport RODA_TEST_PRIVATE=1\necho first > order\nfalse | true\n```\n\n```bash run\ntest -z \"${RODA_TEST_PRIVATE:-}\"\ngrep first order\necho second >> order\nfalse | true\necho unreachable\n```",
    );
    let out = run(&dir, &["methods.md"]);
    assert!(!out.status.success());
    assert_eq!(out.stdout, b"first\n");
    assert_eq!(
        fs::read_to_string(dir.path().join("order")).unwrap(),
        "first\nsecond\n"
    );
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
    let dir = fixture("# A\nProduces:\n\n- `stale`\n- `partial`\n\n```sh run\ntouch partial\n```");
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
        "# A\nProduces:\n\n- `result`\n\n```sh run\necho partial > result\n(trap '' TERM; touch ready; while test ! -e release; do sleep 0.02; done; touch survived) &\nwait\n```",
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
