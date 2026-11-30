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
