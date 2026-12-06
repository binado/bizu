use crate::vai::Vai;
use anyhow::{Result, bail};
use ensaio_dag::{Job, Plan};
use ensaio_exec::{Finished, Output, Runner, Signal, Status, Stdin, Step};
use std::{
    fmt, fs,
    io::{self, ErrorKind, IsTerminal, Write},
    num::NonZeroUsize,
    path::{Path, PathBuf},
};

/// How a run ended without a job failure.
pub enum RunOutcome {
    Completed,
    Interrupted(Signal),
}

/// The `.ensaio` directory for logs and scratch files.
fn private_dir(dir: &Path) -> Result<PathBuf> {
    let path = dir.join(".ensaio");
    match fs::create_dir(&path) {
        Ok(()) => (),
        Err(e) if e.kind() == ErrorKind::AlreadyExists => (),
        Err(e) => return Err(e.into()),
    }
    if !fs::symlink_metadata(&path)?.is_dir() {
        bail!("expected a directory at {}", path.display());
    }
    Ok(path)
}

fn check(finished: Finished) -> Result<Finished> {
    match finished.status {
        Status::Exited(status) if !status.success() => bail!("shell exited with {status}"),
        Status::TimedOut => bail!("timed out"),
        Status::Exited(_) | Status::Interrupted => Ok(finished),
    }
}

// The terminal can be gone after a hangup, so a failed write must not panic.
pub fn report(message: impl fmt::Display) {
    let _ = writeln!(io::stderr(), "{message}");
}

/// Where jobs run.
pub enum Scheduler {
    /// Here, at most this many at once.
    Local(NonZeroUsize),
    /// As jobs of the vai daemon, every ready job submitted at once.
    Vai,
}

pub fn run(plan: &Plan, dir: &Path, scheduler: Scheduler) -> Result<RunOutcome> {
    let state = private_dir(dir)?;
    let all: Vec<&Job> = plan.jobs().map(|(_, job)| job).collect();
    let (steps, edges) = plan.steps(dir);
    match scheduler {
        Scheduler::Local(jobs) => {
            let runner = Runner::new().jobs(jobs).scratch(&state).forward_signals()?;
            let parallel = jobs.get() > 1;
            let steps: Vec<_> = steps
                .into_iter()
                .zip(&all)
                .map(|(step, job)| {
                    // Jobs have their own process groups. Reading from the terminal could stop them.
                    let step = if parallel || io::stdin().is_terminal() {
                        step.stdin(Stdin::Null)
                    } else {
                        step
                    };
                    if parallel {
                        step.output(Output::Log {
                            path: state.join(format!("{}.log", job.id)),
                            label: format!("[{}] ", job.id),
                        })
                    } else {
                        step
                    }
                })
                .collect();
            drive(&runner, &steps, &edges, &all, |_, launch| check(launch()?))
        }
        Scheduler::Vai => {
            let vai = Vai::from_env()?;
            // The daemon's CPU budget decides how many jobs run at once.
            let jobs = NonZeroUsize::new(steps.len()).unwrap_or(NonZeroUsize::MIN);
            let runner = Runner::new().jobs(jobs).forward_signals()?;
            drive(&runner, &steps, &edges, &all, |i, _| {
                check(vai.run(&steps[i], all[i].id.as_str(), &state, &runner)?)
            })
        }
    }
}

/// Run `steps` through `around`, report how each ended and fail if any job failed.
fn drive(
    runner: &Runner,
    steps: &[Step],
    edges: &[(usize, usize)],
    all: &[&Job],
    around: impl Fn(usize, &dyn Fn() -> io::Result<Finished>) -> Result<Finished> + Sync,
) -> Result<RunOutcome> {
    let results = runner.run(steps, edges, around, |i, result| match result {
        Ok(finished) if finished.status == Status::Interrupted => {
            report(format_args!("interrupted {}", all[i].id))
        }
        Ok(_) => (),
        Err(e) => report(format_args!("job {}: {e:#}", all[i].id)),
    });
    let mut failures = 0;
    for (job, result) in all.iter().zip(&results) {
        match result {
            None => report(format_args!("skipped {}", job.id)),
            Some(Err(_)) => failures += 1,
            Some(Ok(_)) => (),
        }
    }
    if failures > 0 {
        bail!("{failures} job(s) failed");
    }
    Ok(match runner.interrupted() {
        Some(signal) => RunOutcome::Interrupted(signal),
        None => RunOutcome::Completed,
    })
}
