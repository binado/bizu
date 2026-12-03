use crate::{
    capture::Capture,
    interrupt::Interrupt,
    outputs::{Outputs, private_dir},
};
use anyhow::{Context, Result, bail};
use ensaio_core::{Job, Params, Plan, Shell};
use nix::{
    errno::Errno,
    sys::signal::{Signal, killpg},
    unistd::Pid,
};
use std::{
    collections::BTreeSet,
    fmt, fs,
    io::{self, IsTerminal, Write},
    os::unix::process::CommandExt,
    path::Path,
    process::{Child, Command, ExitStatus, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

pub const POLL: Duration = Duration::from_millis(20);
const TERM_GRACE: Duration = Duration::from_secs(2);

/// How a run ended without a job failure.
pub enum RunOutcome {
    Completed,
    Interrupted(Signal),
}

enum JobOutcome {
    Succeeded,
    Interrupted,
}

enum ShellOutcome {
    Exited(ExitStatus),
    Interrupted,
}

struct JobProcessGroup {
    child: Child,
}

impl JobProcessGroup {
    // Dropping the command closes our copies of the log pipe, so its reader can see end of file.
    fn spawn(mut cmd: Command) -> Result<Self> {
        let child = cmd.process_group(0).spawn()?;
        Ok(Self { child })
    }

    fn finish(mut self, interrupt: &Interrupt) -> Result<ShellOutcome> {
        let outcome = self.wait_for_shell(interrupt);
        // Background descendants can still have the log pipe or declared outputs open.
        self.terminate().context("stopping job processes")?;
        outcome
    }

    fn terminate(&mut self) -> Result<()> {
        if !self.signal(Signal::SIGTERM)? {
            return Ok(());
        }
        let deadline = Instant::now() + TERM_GRACE;
        while Instant::now() < deadline {
            if !self.signal(None)? {
                return Ok(());
            }
            thread::sleep(POLL);
        }
        match killpg(self.group(), Signal::SIGKILL) {
            Ok(()) | Err(Errno::ESRCH) => (),
            Err(e) => return Err(e.into()),
        }
        self.child.wait()?;
        Ok(())
    }

    /// Signal the group and report whether any process remains in it.
    fn signal(&mut self, signal: impl Into<Option<Signal>>) -> Result<bool> {
        // An unreaped shell would keep the group alive.
        self.child.try_wait()?;
        match killpg(self.group(), signal) {
            // macOS reports EPERM while the group holds only zombies that await reaping.
            Ok(()) | Err(Errno::EPERM) => Ok(true),
            Err(Errno::ESRCH) => Ok(false),
            Err(e) => Err(e.into()),
        }
    }

    fn group(&self) -> Pid {
        Pid::from_raw(self.child.id() as i32)
    }

    fn wait_for_shell(&mut self, interrupt: &Interrupt) -> Result<ShellOutcome> {
        loop {
            if interrupt.is_set() {
                return Ok(ShellOutcome::Interrupted);
            }
            if let Some(status) = self.child.try_wait()? {
                return Ok(ShellOutcome::Exited(status));
            }
            thread::sleep(POLL);
        }
    }
}

fn execute(
    job: &Job,
    params: &Params,
    dir: &Path,
    work: &Path,
    interrupt: &Interrupt,
    parallel: bool,
) -> Result<JobOutcome> {
    // A foreground supervisor keeps the same group alive across fresh fence shells.
    // Pass paths as shell arguments so no document text is interpolated into the driver.
    let mut driver = String::new();
    let mut files = vec![];
    for (i, block) in job.blocks.iter().enumerate() {
        let file = work.join(format!("fence-{i}"));
        fs::write(&file, &block.script)?;
        files.push(file);
        let shell = match block.shell {
            Shell::Sh => "sh -eu",
            Shell::Bash => "bash -euo pipefail",
        };
        let line = block.line;
        driver.push_str(&format!(
            "{shell} \"$1\" || {{ rc=$?; echo 'fence at {line} failed' >&2; exit \"$rc\"; }}\nshift\n"
        ));
    }
    let mut cmd = Command::new("/bin/sh");
    cmd.arg("-c")
        .arg(driver)
        .arg("ens")
        .args(files)
        .envs(params)
        .current_dir(dir);
    // Jobs have their own process groups. Reading from the terminal could stop them.
    if parallel || io::stdin().is_terminal() {
        cmd.stdin(Stdio::null());
    }
    if interrupt.is_set() {
        return Ok(JobOutcome::Interrupted);
    }
    let capture = if parallel {
        let state = work.parent().unwrap();
        Some(Capture::start(&mut cmd, job.id.as_str(), state)?)
    } else {
        None
    };
    let outcome = JobProcessGroup::spawn(cmd)?.finish(interrupt)?;
    let log = capture.map(|capture| capture.finish(interrupt));
    match outcome {
        ShellOutcome::Interrupted => return Ok(JobOutcome::Interrupted),
        ShellOutcome::Exited(status) if !status.success() => bail!("shell exited with {status}"),
        ShellOutcome::Exited(_) => (),
    }
    if interrupt.is_set() {
        return Ok(JobOutcome::Interrupted);
    }
    log.transpose()?;
    Ok(JobOutcome::Succeeded)
}

fn run_job(
    job: &Job,
    params: &Params,
    dir: &Path,
    state: &Path,
    interrupt: &Interrupt,
    parallel: bool,
) -> Result<JobOutcome> {
    let mut outputs = Outputs::new(dir, state)?;
    let result = outputs
        .stage(&job.outputs)
        .and_then(|()| execute(job, params, dir, outputs.work.path(), interrupt, parallel))
        .and_then(|outcome| {
            if let JobOutcome::Succeeded = outcome {
                outputs.verify()?;
                if interrupt.is_set() {
                    return Ok(JobOutcome::Interrupted);
                }
            }
            Ok(outcome)
        });
    match &result {
        Ok(JobOutcome::Succeeded) => (),
        Ok(JobOutcome::Interrupted) => outputs.restore().context("job interrupted")?,
        Err(e) => outputs
            .restore()
            .with_context(|| format!("job failed: {e:#}"))?,
    }
    result
}

// The terminal can be gone after a hangup, so a failed write must not panic.
fn report(message: impl fmt::Display) {
    let _ = writeln!(io::stderr(), "{message}");
}

pub fn run(plan: &Plan, dir: &Path, limit: usize) -> Result<RunOutcome> {
    let state = private_dir(dir)?;
    let interrupt = Interrupt::register()?;
    let stopped = AtomicBool::new(false);
    let mut started = BTreeSet::new();
    let mut done = BTreeSet::new();
    let mut failures = 0;
    thread::scope(|scope| -> Result<()> {
        let (tx, rx) = mpsc::channel();
        let mut active = 0;
        loop {
            while active < limit && !stopped.load(Ordering::SeqCst) && !interrupt.is_set() {
                let ready = plan.jobs().find(|(index, job)| {
                    !started.contains(index)
                        && job.dependencies.iter().all(|dep| done.contains(dep))
                });
                let Some((index, job)) = ready else { break };
                started.insert(index);
                active += 1;
                let tx = tx.clone();
                let (state, interrupt, stopped) = (&state, &interrupt, &stopped);
                scope.spawn(move || {
                    let result = run_job(job, plan.params(), dir, state, interrupt, limit > 1);
                    if result.is_err() {
                        stopped.store(true, Ordering::SeqCst);
                    }
                    tx.send((index, result)).expect("scheduler disconnected");
                });
            }
            if active == 0 {
                break;
            }
            let (index, result) = rx.recv()?;
            active -= 1;
            let id = &plan.job(index).id;
            match result {
                Ok(JobOutcome::Succeeded) => {
                    done.insert(index);
                }
                Ok(JobOutcome::Interrupted) => report(format_args!("interrupted {id}")),
                Err(e) => {
                    report(format_args!("job {id}: {e:#}"));
                    failures += 1;
                }
            }
        }
        Ok(())
    })?;
    for (index, job) in plan.jobs() {
        if !started.contains(&index) {
            report(format_args!("skipped {}", job.id));
        }
    }
    if failures > 0 {
        bail!("{failures} job(s) failed");
    }
    Ok(match interrupt.received() {
        Some(signal) => RunOutcome::Interrupted(signal),
        None => RunOutcome::Completed,
    })
}
