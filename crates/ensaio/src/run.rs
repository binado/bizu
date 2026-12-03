use crate::outputs::{Outputs, private_dir};
use anyhow::{Context, Result, bail};
use ensaio_dag::{Job, Plan};
use ensaio_exec::{Finished, Output, Runner, Signal, Status, Stdin};
use std::{
    fmt,
    io::{self, IsTerminal, Write},
    num::NonZeroUsize,
    path::Path,
};

/// How a run ended without a job failure.
pub enum RunOutcome {
    Completed,
    Interrupted(Signal),
}

/// Stage the job's outputs, run it, then check them, or restore the originals if it did not
/// succeed.
fn run_job(
    job: &Job,
    dir: &Path,
    state: &Path,
    runner: &Runner,
    launch: &dyn Fn() -> io::Result<Finished>,
) -> Result<Finished> {
    let mut outputs = Outputs::new(dir, state)?;
    let result = outputs.stage(&job.outputs).and_then(|()| {
        let finished = launch()?;
        match finished.status {
            Status::Exited(status) if !status.success() => bail!("shell exited with {status}"),
            Status::TimedOut => bail!("timed out"),
            Status::Interrupted => return Ok(finished),
            Status::Exited(_) => (),
        }
        outputs.verify()?;
        if runner.interrupted().is_some() {
            return Ok(Finished {
                status: Status::Interrupted,
                ..finished
            });
        }
        Ok(finished)
    });
    match &result {
        Ok(finished) if finished.succeeded() => (),
        Ok(_) => outputs.restore().context("job interrupted")?,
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
        |i, launch| run_job(all[i], dir, &state, &runner, launch),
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
