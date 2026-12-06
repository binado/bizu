//! Running steps as jobs of the vai daemon.

use crate::run::report;
use anyhow::{Context, Result, bail};
use ensaio_exec::{Finished, Runner, Status, Step};
use std::{
    fs::File, io, os::unix::process::ExitStatusExt, path::Path, process::ExitStatus, time::Duration,
};
use tokio::runtime::Runtime;
use vai_api::{Argv, Client, Exit, JobId, JobRecord, JobState, SubmitOptions, Target};

/// How often a waiting job checks for a termination signal.
const POLL: Duration = Duration::from_millis(200);

pub struct Vai {
    client: Client,
}

impl Vai {
    /// The daemon of the current user, started on the first request if none runs.
    pub fn from_env() -> Result<Self> {
        Ok(Self {
            client: Client::from_env()?,
        })
    }

    /// Submit `step` as one job labelled `label`, wait for it, then write its output. A
    /// termination signal that `runner` receives cancels the job.
    pub fn run(
        &self,
        step: &Step,
        label: &str,
        scratch: &Path,
        runner: &Runner,
    ) -> Result<Finished> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        // The job reads its scripts while it runs, so they outlive the wait below.
        let scripts = tempfile::Builder::new()
            .prefix("step-")
            .tempdir_in(scratch)?;
        let (program, args) = step.argv(scripts.path())?;
        let words = std::iter::once(program)
            .chain(args)
            .map(|word| {
                word.into_string()
                    .map_err(|_| anyhow::anyhow!("non-UTF-8 command"))
            })
            .collect::<Result<_>>()?;
        // The daemon carries text only, as `vai submit` does.
        let env = step
            .environment()
            .into_iter()
            .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
            .collect();
        let options = SubmitOptions::new().cwd(step.cwd()).env(env).label(label);
        if runner.interrupted().is_some() {
            return Ok(interrupted());
        }
        let id = runtime
            .block_on(self.client.submit(Argv::new(words)?, options))
            .context("submitting to vai (is `vai` on PATH?)")?;
        report(format_args!("{label}: vai job {id}"));
        let record = self.wait(&runtime, id, runner)?;
        self.write_output(id)?;
        let Some(record) = record else {
            return Ok(interrupted());
        };
        Ok(Finished {
            status: Status::Exited(exit_status(&record)?),
            stdout: vec![],
            stderr: vec![],
        })
    }

    /// The job's record once it ends, or `None` after cancelling it on a termination signal.
    fn wait(&self, runtime: &Runtime, id: JobId, runner: &Runner) -> Result<Option<JobRecord>> {
        let target = || vec![Target::Job(id)];
        loop {
            if runner.interrupted().is_some() {
                runtime.block_on(self.client.cancel(target()))?;
                runtime.block_on(self.client.wait(target(), None))?;
                return Ok(None);
            }
            let waited = runtime.block_on(self.client.wait(target(), Some(POLL)))?;
            if !waited.timed_out {
                return Ok(waited.jobs.into_iter().next());
            }
        }
    }

    /// Copy the job's stdout and stderr logs, whole, so the output of parallel jobs never mixes.
    fn write_output(&self, id: JobId) -> Result<()> {
        let paths = self.client.paths();
        // The terminal can be gone after a hangup, so a failed write is not an error.
        let _ = io::copy(&mut File::open(paths.stdout(id))?, &mut io::stdout().lock());
        let _ = io::copy(&mut File::open(paths.stderr(id))?, &mut io::stderr().lock());
        Ok(())
    }
}

fn interrupted() -> Finished {
    Finished {
        status: Status::Interrupted,
        stdout: vec![],
        stderr: vec![],
    }
}

fn exit_status(record: &JobRecord) -> Result<ExitStatus> {
    match (record.state(), record.exit()) {
        (JobState::Succeeded | JobState::Failed, Some(Exit::Code(code))) => {
            Ok(ExitStatus::from_raw((code & 0xff) << 8))
        }
        (JobState::Failed, Some(Exit::Signal(signal))) => Ok(ExitStatus::from_raw(signal)),
        (JobState::Failed, None) => bail!("vai job {} could not start", record.id()),
        (state, _) => bail!("vai job {} is {state}", record.id()),
    }
}
