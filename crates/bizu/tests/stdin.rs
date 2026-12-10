use nix::pty::openpty;
use std::{
    io::{self, Write},
    process::Output,
};

mod common;
use common::{Daemon, fixture, text};

const READ: &str = "# Read input\n```sh\ntest ! -t 0\ntest -z \"$(cat)\"\n```\n";

fn assert_success(out: &Output) {
    assert!(out.status.success(), "{}", text(&out.stderr));
}

#[test]
fn fences_receive_eof_when_ens_stdin_is_a_terminal() {
    let daemon = Daemon::start(1);
    let dir = fixture(READ);
    let pty = openpty(None, None).unwrap();
    let mut cmd = daemon.run(dir.path(), &["methods.md"]);
    assert_success(&cmd.stdin(pty.slave).output().unwrap());
}

#[test]
fn fences_receive_eof_when_ens_stdin_is_piped() {
    let daemon = Daemon::start(1);
    let dir = fixture(READ);
    let (input, mut writer) = io::pipe().unwrap();
    writer.write_all(b"piped input\n").unwrap();
    drop(writer);
    let mut cmd = daemon.run(dir.path(), &["methods.md"]);
    assert_success(&cmd.stdin(input).output().unwrap());
}
