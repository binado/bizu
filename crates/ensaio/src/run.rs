use crate::vai::Vai;
use anyhow::{Result, bail};
use ensaio_dag::{Job, Plan};
use ensaio_exec::{Finished, Runner, Signal, Status};
use std::{
    fmt, fs,
    io::{self, ErrorKind, Write},
    num::NonZeroUsize,
    path::{Path, PathBuf},
};

/// How a run ended without a job failure.
pub enum RunOutcome {
    Completed,
    Interrupted(Signal),
}

/// The `.ensaio` directory for scratch files.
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

/// Run every job of `plan` through the vai daemon. Each job is submitted once its prerequisites
/// have succeeded, and the daemon's CPU budget decides how many run at once. After a failure no
/// further job is submitted.
pub fn run(plan: &Plan, dir: &Path) -> Result<RunOutcome> {
    let state = private_dir(dir)?;
    let all: Vec<&Job> = plan.jobs().map(|(_, job)| job).collect();
    let (steps, edges) = plan.steps(dir);
    let vai = Vai::from_env()?;
    let jobs = NonZeroUsize::new(steps.len()).unwrap_or(NonZeroUsize::MIN);
    let runner = Runner::new().jobs(jobs).forward_signals()?;
    let results = runner.run(
        &steps,
        &edges,
        |i, _| check(vai.run(&steps[i], all[i].id.as_str(), &state, &runner)?),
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
    // A signal decides the exit status, even when cancelling a job failed.
    if let Some(signal) = runner.interrupted() {
        return Ok(RunOutcome::Interrupted(signal));
    }
    if failures > 0 {
        bail!("{failures} job(s) failed");
    }
    Ok(RunOutcome::Completed)
}
