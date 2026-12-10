//! Run steps: sequences of commands that share one process group, with output capture,
//! timeouts and signal forwarding. Unix only.
mod capture;
mod group;
mod interrupt;
mod step;

pub use nix::sys::signal::Signal;
pub use step::{Cmd, Env, Interpreter, Output, Stdin, Step};

use capture::Reader;
use dagr::Dag;
use group::{Ended, ProcessGroup};
use interrupt::Interrupt;
use std::{
    collections::BTreeSet,
    ffi::OsString,
    fmt::Write as _,
    fs, io,
    num::NonZeroUsize,
    path::{Path, PathBuf},
    process::{Command, ExitStatus},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

const POLL: Duration = Duration::from_millis(20);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Exited(ExitStatus),
    /// A termination signal arrived, or had arrived before the step started.
    Interrupted,
    TimedOut,
}

/// How a step ended. The streams are empty unless the step's output is [`Output::Capture`].
#[derive(Clone, Debug)]
pub struct Finished {
    pub status: Status,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl Finished {
    fn new(status: Status) -> Self {
        Self {
            status,
            stdout: vec![],
            stderr: vec![],
        }
    }

    pub fn succeeded(&self) -> bool {
        matches!(self.status, Status::Exited(status) if status.success())
    }
}

/// Runs steps, at most [`jobs`](Self::jobs) at a time.
pub struct Runner {
    jobs: NonZeroUsize,
    interrupt: Interrupt,
    scratch: Option<PathBuf>,
}

impl Default for Runner {
    fn default() -> Self {
        Self {
            jobs: NonZeroUsize::MIN,
            interrupt: Interrupt::default(),
            scratch: None,
        }
    }
}

// Each command runs from the driver's positional parameters, so no step text enters the driver.
fn driver(commands: &[Vec<OsString>], names: &[&str]) -> (String, Vec<OsString>) {
    let mut script = String::new();
    let mut args = vec![];
    for (words, name) in commands.iter().zip(names) {
        args.push(OsString::from(*name));
        let name = args.len();
        let words: Vec<_> = words
            .iter()
            .map(|word| {
                args.push(word.clone());
                format!("\"${{{}}}\"", args.len())
            })
            .collect();
        let _ = writeln!(
            script,
            "{} || {{ rc=$?; printf '%s failed\\n' \"${{{name}}}\" >&2; exit \"$rc\"; }}",
            words.join(" ")
        );
    }
    (script, args)
}

impl Step {
    /// The program and arguments that run every command in order, with scripts written to
    /// files below `scripts`. The files must outlive the command.
    pub fn argv(&self, scripts: &Path) -> io::Result<(OsString, Vec<OsString>)> {
        if let [Cmd::Argv(argv)] = self.commands.as_slice() {
            let (program, args) = argv
                .split_first()
                .ok_or_else(|| io::Error::other("empty argv"))?;
            return Ok((program.clone(), args.to_vec()));
        }
        let mut lines = vec![];
        let mut names = vec![];
        for (i, command) in self.commands.iter().enumerate() {
            match command {
                Cmd::Argv(argv) => {
                    lines.push(argv.clone());
                    names.push(format!("command {}", i + 1));
                }
                Cmd::Script {
                    interpreter,
                    body,
                    name,
                } => {
                    let mut file = scripts.join(format!("script-{i}"));
                    if let Some(extension) = interpreter.file_extension() {
                        file.set_extension(extension);
                    }
                    fs::write(&file, body)?;
                    let mut words = interpreter.argv().to_vec();
                    words.push(file.into_os_string());
                    lines.push(words);
                    names.push(name.clone());
                }
            }
        }
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let (script, positional) = driver(&lines, &names);
        let mut argv: Vec<OsString> = vec!["-c".into(), script.into(), "ensaio".into()];
        argv.extend(positional);
        Ok(("/bin/sh".into(), argv))
    }
}

impl Runner {
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn jobs(mut self, jobs: NonZeroUsize) -> Self {
        self.jobs = jobs;
        self
    }

    /// Write script files below this directory instead of the system temporary directory.
    #[must_use]
    pub fn scratch(mut self, dir: impl Into<PathBuf>) -> Self {
        self.scratch = Some(dir.into());
        self
    }

    /// Stop steps on `SIGINT`, `SIGTERM` or `SIGHUP`. This installs process-wide handlers, so
    /// only a program's `main` should ask for it. Hangups stay ignored under `nohup`.
    pub fn forward_signals(mut self) -> io::Result<Self> {
        self.interrupt = Interrupt::register()?;
        Ok(self)
    }

    /// The termination signal that stopped the run, if any.
    pub fn interrupted(&self) -> Option<Signal> {
        self.interrupt.received()
    }

    /// Run one step to the end.
    pub fn execute(&self, step: &Step) -> io::Result<Finished> {
        let scripts = match &self.scratch {
            Some(dir) => tempfile::Builder::new().prefix("step-").tempdir_in(dir)?,
            None => tempfile::Builder::new().prefix("ensaio-").tempdir()?,
        };
        let (program, args) = step.argv(scripts.path())?;
        let mut cmd = Command::new(program);
        cmd.args(args);
        cmd.current_dir(&step.cwd);
        match &step.env {
            Env::Inherit(vars) => {
                cmd.envs(vars.iter().map(|(k, v)| (k, v)));
            }
            Env::Clear(vars) => {
                cmd.env_clear().envs(vars.iter().map(|(k, v)| (k, v)));
            }
        }
        if step.stdin == Stdin::Null {
            cmd.stdin(std::process::Stdio::null());
        }
        if self.interrupt.is_set() {
            return Ok(Finished::new(Status::Interrupted));
        }
        let readers = match &step.output {
            Output::Inherit => vec![],
            Output::Log { path, label } => {
                let (reader, write) = Reader::log(path, label)?;
                cmd.stdout(write.try_clone()?).stderr(write);
                vec![reader]
            }
            Output::Capture => {
                let (stdout, out) = Reader::buffer()?;
                let (stderr, err) = Reader::buffer()?;
                cmd.stdout(out).stderr(err);
                vec![stdout, stderr]
            }
        };
        let deadline = step.timeout.map(|t| Instant::now() + t);
        let ended = ProcessGroup::spawn(cmd)?.finish(&self.interrupt, deadline)?;
        let streams: Vec<io::Result<Vec<u8>>> = readers
            .into_iter()
            .map(|reader| reader.finish(&self.interrupt))
            .collect();
        let status = match ended {
            Ended::Interrupted => return Ok(Finished::new(Status::Interrupted)),
            Ended::TimedOut => return Ok(Finished::new(Status::TimedOut)),
            Ended::Exited(status) if !status.success() => Status::Exited(status),
            Ended::Exited(_) if self.interrupt.is_set() => {
                return Ok(Finished::new(Status::Interrupted));
            }
            Ended::Exited(status) => status_with_streams(status, &streams)?,
        };
        let mut streams = streams.into_iter().map(Result::unwrap_or_default);
        Ok(Finished {
            status,
            stdout: streams.next().unwrap_or_default(),
            stderr: streams.next().unwrap_or_default(),
        })
    }

    /// Run steps whose parents in `dag`, where node `i` is `steps[i]`, have succeeded.
    /// `around` runs on the step's thread and wraps the launch it is handed, so a caller can
    /// prepare and check each step. `finished` runs on the calling thread as each step ends.
    /// After a step fails, no further step starts. The result holds `None` for steps that
    /// never started.
    // The `expect`s are scheduler failures, not part of the caller's contract.
    #[allow(clippy::missing_panics_doc)]
    pub fn run<E: Send>(
        &self,
        steps: &[Step],
        dag: &Dag,
        around: impl Fn(usize, &dyn Fn() -> io::Result<Finished>) -> Result<Finished, E> + Sync,
        mut finished: impl FnMut(usize, &Result<Finished, E>),
    ) -> Vec<Option<Result<Finished, E>>> {
        let stopped = AtomicBool::new(false);
        let mut started = BTreeSet::new();
        let mut done = BTreeSet::new();
        let mut results: Vec<Option<Result<Finished, E>>> = steps.iter().map(|_| None).collect();
        thread::scope(|scope| {
            let (tx, rx) = mpsc::channel();
            let mut active = 0;
            loop {
                while active < self.jobs.get()
                    && !stopped.load(Ordering::SeqCst)
                    && !self.interrupt.is_set()
                {
                    let ready = dag.ready(&done).find(|node| !started.contains(node));
                    let Some(node) = ready else { break };
                    started.insert(node);
                    active += 1;
                    let (tx, around, stopped) = (tx.clone(), &around, &stopped);
                    scope.spawn(move || {
                        let index = node.index();
                        let result = around(index, &|| self.execute(&steps[index]));
                        if !result
                            .as_ref()
                            .is_ok_and(|f| f.succeeded() || f.status == Status::Interrupted)
                        {
                            stopped.store(true, Ordering::SeqCst);
                        }
                        tx.send((node, result)).expect("scheduler disconnected");
                    });
                }
                if active == 0 {
                    break;
                }
                let (node, result) = rx.recv().expect("a step thread is still running");
                active -= 1;
                if result.as_ref().is_ok_and(Finished::succeeded) {
                    done.insert(node);
                }
                finished(node.index(), &result);
                results[node.index()] = Some(result);
            }
        });
        results
    }
}

// Output that could not be collected fails an otherwise successful step.
fn status_with_streams(status: ExitStatus, streams: &[io::Result<Vec<u8>>]) -> io::Result<Status> {
    match streams.iter().find_map(|s| s.as_ref().err()) {
        Some(e) => Err(io::Error::new(e.kind(), e.to_string())),
        None => Ok(Status::Exited(status)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dagr::Node;

    fn sh(body: &str) -> Cmd {
        Cmd::Script {
            interpreter: Interpreter::new(["sh", "-eu"]),
            body: body.to_owned(),
            name: "script".to_owned(),
        }
    }

    fn dag(count: usize, edges: &[(usize, usize)]) -> Dag {
        Dag::from_edges(
            count,
            edges.iter().map(|&(a, b)| (Node::new(a), Node::new(b))),
        )
        .unwrap()
    }

    #[test]
    fn scripts_run_in_order_until_the_first_failure() {
        let dir = tempfile::tempdir().unwrap();
        let step = Step::new(dir.path())
            .command(sh("echo one; echo err >&2"))
            .command(Cmd::Argv(vec!["sh".into(), "-c".into(), "exit 3".into()]))
            .command(sh("echo unreachable"))
            .output(Output::Capture);
        let finished = Runner::new().execute(&step).unwrap();
        assert_eq!(finished.stdout, b"one\n");
        assert_eq!(finished.stderr, b"err\ncommand 2 failed\n");
        let Status::Exited(status) = finished.status else {
            panic!()
        };
        assert_eq!(status.code(), Some(3));
    }

    #[test]
    fn argv_runs_directly_with_a_cleared_environment() {
        let dir = tempfile::tempdir().unwrap();
        let step = Step::new(dir.path())
            .command(Cmd::Argv(vec!["/usr/bin/env".into()]))
            .env(Env::Clear(vec![("ONLY".into(), "this".into())]))
            .output(Output::Capture);
        let finished = Runner::new().execute(&step).unwrap();
        assert!(finished.succeeded());
        assert_eq!(finished.stdout, b"ONLY=this\n");
    }

    #[test]
    fn timeouts_stop_the_whole_group() {
        let dir = tempfile::tempdir().unwrap();
        let step = Step::new(dir.path())
            .command(sh("sleep 5 & sleep 5"))
            .output(Output::Capture)
            .timeout(Duration::from_millis(100));
        let start = Instant::now();
        let finished = Runner::new().execute(&step).unwrap();
        assert_eq!(finished.status, Status::TimedOut);
        assert!(start.elapsed() < Duration::from_secs(4));
    }

    #[test]
    fn dependents_wait_and_failures_stop_new_steps() {
        let dir = tempfile::tempdir().unwrap();
        let step = |body: &str| Step::new(dir.path()).command(sh(body));
        let steps = [step("false"), step("true"), step("true")];
        let results = Runner::new().jobs(NonZeroUsize::new(2).unwrap()).run(
            &steps,
            &dag(3, &[(0, 2)]),
            |_, launch| launch(),
            |_, _| {},
        );
        let ran: Vec<_> = results
            .iter()
            .map(|r| r.as_ref().map(|r| r.as_ref().unwrap().succeeded()))
            .collect();
        assert_eq!(ran, [Some(false), Some(true), None]);
    }

    #[test]
    fn a_diamond_joins_after_both_branches() {
        let dir = tempfile::tempdir().unwrap();
        let steps: Vec<_> = (0..4)
            .map(|_| Step::new(dir.path()).command(sh("sleep 0.05")))
            .collect();
        let events = std::sync::Mutex::new(vec![]);
        let results = Runner::new().jobs(NonZeroUsize::new(4).unwrap()).run(
            &steps,
            &dag(4, &[(0, 1), (0, 2), (1, 3), (2, 3)]),
            |i, launch| {
                events.lock().unwrap().push(("start", i));
                let result = launch();
                events.lock().unwrap().push(("end", i));
                result
            },
            |_, _| {},
        );
        assert!(
            results
                .iter()
                .all(|r| r.as_ref().unwrap().as_ref().unwrap().succeeded())
        );
        let events = events.into_inner().unwrap();
        let at = |event| events.iter().position(|e| *e == event).unwrap();
        assert_eq!(events[0], ("start", 0));
        for branch in [1, 2] {
            assert!(at(("end", 0)) < at(("start", branch)));
            assert!(at(("end", branch)) < at(("start", 3)));
        }
    }

    #[test]
    fn a_wide_fan_out_respects_the_job_limit() {
        use std::sync::atomic::AtomicUsize;
        let dir = tempfile::tempdir().unwrap();
        let steps: Vec<_> = (0..9)
            .map(|_| Step::new(dir.path()).command(sh("sleep 0.2")))
            .collect();
        let edges: Vec<_> = (1..9).map(|i| (0, i)).collect();
        let (active, most) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let results = Runner::new().jobs(NonZeroUsize::new(3).unwrap()).run(
            &steps,
            &dag(9, &edges),
            |_, launch| {
                most.fetch_max(active.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                let result = launch();
                active.fetch_sub(1, Ordering::SeqCst);
                result
            },
            |_, _| {},
        );
        assert!(
            results
                .iter()
                .all(|r| r.as_ref().unwrap().as_ref().unwrap().succeeded())
        );
        assert_eq!(most.into_inner(), 3);
    }

    #[test]
    fn a_failed_prerequisite_skips_its_dependents() {
        let dir = tempfile::tempdir().unwrap();
        let step = |body: &str| Step::new(dir.path()).command(sh(body));
        let steps = [step("true"), step("sleep 0.2"), step("false"), step("true")];
        let results = Runner::new().jobs(NonZeroUsize::new(4).unwrap()).run(
            &steps,
            &dag(4, &[(0, 1), (0, 2), (1, 3), (2, 3)]),
            |_, launch| launch(),
            |_, _| {},
        );
        let ran: Vec<_> = results
            .iter()
            .map(|r| r.as_ref().map(|r| r.as_ref().unwrap().succeeded()))
            .collect();
        assert_eq!(ran, [Some(true), Some(true), Some(false), None]);
    }
}
