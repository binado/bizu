use nix::pty::openpty;
use std::{
    fs, io,
    io::Write,
    process::{Command, Output},
};
use tempfile::{TempDir, tempdir};

fn run(script: &str) -> (TempDir, Command) {
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("methods.md"),
        format!("# Read input\n```sh run\n{script}\n```\n"),
    )
    .unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_roda"));
    cmd.current_dir(dir.path()).args(["run", "methods.md"]);
    (dir, cmd)
}

fn assert_success(out: Output) {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn fences_receive_eof_when_roda_stdin_is_a_terminal() {
    let (_dir, mut cmd) = run("test ! -t 0\ntest -z \"$(cat)\"");
    let pty = openpty(None, None).unwrap();
    assert_success(cmd.stdin(pty.slave).output().unwrap());
}

#[test]
fn serial_fences_can_read_piped_stdin() {
    let (_dir, mut cmd) = run("test \"$(cat)\" = 'piped input'");
    let (input, mut writer) = io::pipe().unwrap();
    writer.write_all(b"piped input\n").unwrap();
    drop(writer);
    assert_success(cmd.stdin(input).output().unwrap());
}

#[test]
fn parallel_fences_receive_eof_even_when_roda_stdin_is_piped() {
    let (_dir, mut cmd) = run("test -z \"$(cat)\"");
    let (input, mut writer) = io::pipe().unwrap();
    writer.write_all(b"piped input\n").unwrap();
    drop(writer);
    assert_success(cmd.args(["--jobs", "2"]).stdin(input).output().unwrap());
}
