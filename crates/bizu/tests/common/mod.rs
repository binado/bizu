//! A vai daemon served from the test process, which `bizu run` finds through `XDG_STATE_HOME`.
#![allow(dead_code)]

use std::{
    fs,
    num::NonZeroU32,
    os::unix::net::UnixStream,
    path::Path,
    process::{Child, Command, Output},
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;
use vai_api::{Client, JobRecord, JobState, Paths, Status};
use vai_daemon::Config;

pub struct Daemon {
    // Short, so the socket path fits in `sun_path`.
    state: TempDir,
}

impl Daemon {
    /// A daemon with a budget of `cpus` and its own state directory.
    pub fn start(cpus: u32) -> Self {
        let state = tempfile::Builder::new().tempdir_in("/tmp").unwrap();
        let paths = Paths::new(state.path().join("vai"));
        let config =
            Config::new(NonZeroU32::new(cpus).unwrap()).with_grace(Duration::from_millis(500));
        let socket = paths.socket();
        thread::spawn(move || vai_daemon::serve(paths, config));
        wait_until(|| UnixStream::connect(&socket).is_ok());
        Self { state }
    }

    /// `bizu` in `dir`, talking to this daemon.
    pub fn bizu(&self, dir: &Path) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_bizu"));
        cmd.current_dir(dir)
            .env("XDG_STATE_HOME", self.state.path())
            .env_remove("RUST_BACKTRACE")
            .env_remove("RUST_LIB_BACKTRACE");
        cmd
    }

    /// `bizu run` with `args` in `dir`.
    pub fn run(&self, dir: &Path, args: &[&str]) -> Command {
        let mut cmd = self.bizu(dir);
        cmd.arg("run").args(args);
        cmd
    }

    /// Every job the daemon knows, by id.
    pub fn records(&self) -> Vec<JobRecord> {
        let client = Client::new(Paths::new(self.state.path().join("vai")));
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(client.ps(Status::default())).unwrap()
    }

    /// The label and state of every job the daemon knows, by id.
    pub fn jobs(&self) -> Vec<(String, JobState)> {
        self.records()
            .into_iter()
            .map(|job| (job.label().unwrap().to_owned(), job.state()))
            .collect()
    }
}

pub fn fixture(doc: &str) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("methods.md"), doc).unwrap();
    dir
}

pub fn wait_until(mut condition: impl FnMut() -> bool) {
    let start = Instant::now();
    while !condition() {
        assert!(start.elapsed() < Duration::from_secs(10), "timed out");
        thread::sleep(Duration::from_millis(10));
    }
}

pub fn wait_for(path: &Path) {
    wait_until(|| path.exists());
}

/// Collect output without waiting for detached processes to close the pipes.
pub fn wait_within(mut child: Child, limit: Duration) -> Output {
    let start = Instant::now();
    while child.try_wait().unwrap().is_none() {
        if start.elapsed() > limit {
            child.kill().unwrap();
            panic!("bizu did not exit within {limit:?}");
        }
        thread::sleep(Duration::from_millis(10));
    }
    child.wait_with_output().unwrap()
}

pub fn text(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).unwrap()
}
