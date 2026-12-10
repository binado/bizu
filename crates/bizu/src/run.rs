use crate::vai::Vai;
use anyhow::{Result, bail};
use bizu_dag::{CONFIG_DIR, Job, Override, Plan};
use bizu_exec::{Finished, Runner, Signal, Status};
use std::{
    env,
    ffi::OsString,
    fmt, fs,
    io::{self, ErrorKind, Write},
    num::NonZeroUsize,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

/// How a run ended without a job failure.
pub enum RunOutcome {
    Completed,
    Interrupted(Signal),
}

/// The `.bizu` directory for scratch files.
fn private_dir(dir: &Path) -> Result<PathBuf> {
    let path = dir.join(".bizu");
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

fn is_executable(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// The commands of `plan` that jobs could not find. A name with a slash is a path from `dir`;
/// any other is looked up on the `PATH` the jobs see, which a parameter can set. Jobs run in
/// `dir`, so relative `PATH` entries, including empty ones, are taken from there.
fn missing<'p>(plan: &'p Plan, dir: &Path) -> Vec<&'p str> {
    let path = match plan.params().get("PATH") {
        Some(path) => OsString::from(path),
        None => env::var_os("PATH").unwrap_or_default(),
    };
    plan.requires()
        .iter()
        .map(String::as_str)
        .filter(|command| {
            if command.contains('/') {
                !is_executable(&dir.join(command))
            } else {
                !env::split_paths(&path).any(|d| is_executable(&dir.join(d).join(command)))
            }
        })
        .collect()
}

/// Resolve the config of every job that has one and write it where the job will look.
fn write_configs(plan: &Plan, overrides: &[Override], dir: &Path) -> Result<()> {
    let mut created = false;
    for (index, job) in plan.jobs() {
        let (Some(resolved), Some(path)) = (plan.config(index, overrides)?, job.config_path(dir))
        else {
            continue;
        };
        if !created {
            fs::create_dir_all(dir.join(CONFIG_DIR))?;
            created = true;
        }
        fs::write(&path, resolved.text)?;
    }
    Ok(())
}

/// Run every job of `plan` through the vai daemon, with each job's config written first. Each job is submitted once its prerequisites
/// have succeeded, and the daemon's CPU budget decides how many run at once. After a failure no
/// further job is submitted.
pub fn run(plan: &Plan, overrides: &[Override], dir: &Path) -> Result<RunOutcome> {
    let missing = missing(plan, dir);
    if !missing.is_empty() {
        bail!("missing required commands: {}", missing.join(", "));
    }
    let state = private_dir(dir)?;
    write_configs(plan, overrides, dir)?;
    let all: Vec<&Job> = plan.jobs().map(|(_, job)| job).collect();
    let (steps, dag) = plan.steps(dir);
    let vai = Vai::from_env()?;
    let jobs = NonZeroUsize::new(steps.len()).unwrap_or(NonZeroUsize::MIN);
    let runner = Runner::new().jobs(jobs).forward_signals()?;
    let results = runner.run(
        &steps,
        dag,
        |i, _| check(vai.run(&steps[i], all[i].id.as_str(), all[i].cpus, &state, &runner)?),
        |i, result| match result {
            Ok(finished) if finished.status == Status::Interrupted => {
                report(format_args!("interrupted {}", all[i].id));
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
