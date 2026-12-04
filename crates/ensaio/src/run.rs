use anyhow::{Result, bail};
use ensaio_dag::{Job, Plan};
use ensaio_exec::{Finished, Output, Runner, Signal, Status, Stdin};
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

fn run_job(launch: &dyn Fn() -> io::Result<Finished>) -> Result<Finished> {
    let finished = launch()?;
    match finished.status {
        Status::Exited(status) if !status.success() => bail!("shell exited with {status}"),
        Status::TimedOut => bail!("timed out"),
        Status::Exited(_) | Status::Interrupted => Ok(finished),
    }
}

// The terminal can be gone after a hangup, so a failed write must not panic.
fn report(message: impl fmt::Display) {
    let _ = writeln!(io::stderr(), "{message}");
}

pub fn run(plan: &Plan, dir: &Path, jobs: NonZeroUsize) -> Result<RunOutcome> {
    let state = private_dir(dir)?;
    let runner = Runner::new().jobs(jobs).scratch(&state).forward_signals()?;
    let parallel = jobs.get() > 1;
    let all: Vec<&Job> = plan.jobs().map(|(_, job)| job).collect();
    let (steps, edges) = plan.steps(dir);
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
    let results = runner.run(
        &steps,
        &edges,
        |_, launch| run_job(launch),
        |i, result| match result {
            Ok(finished) if finished.status == Status::Interrupted => {
                report(format_args!("interrupted {}", all[i].id))
            }
            Ok(_) => (),
            Err(e) => report(format_args!("job {}: {e:#}", all[i].id)),
        },
    );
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
