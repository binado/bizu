//! Running steps as jobs of the vai daemon.

use crate::run::report;
use anyhow::{Context, Result, bail};
use bizu_dag::Resolved;
use bizu_exec::{Finished, Runner, Status, Step};
use nix::{
    sys::signal::{Signal, killpg},
    unistd::Pid,
};
use std::{
    fs::File,
    io::{self, Write},
    num::NonZeroU32,
    os::unix::process::ExitStatusExt,
    path::Path,
    process::ExitStatus,
    sync::{
        Mutex,
        mpsc::{self, RecvTimeoutError},
    },
    thread,
    time::Duration,
};
use tokio::runtime::Runtime;
use vai_api::{Argv, Client, Exit, JobId, JobRecord, JobState, SubmitOptions, Target};

/// How often a waiting job checks for a termination signal.
const POLL: Duration = Duration::from_millis(200);

/// How long a daemon that `bizu` starts stays up with nothing to do, unless
/// `VAI_DAEMON_EXIT_WHEN_IDLE` says otherwise.
const EXIT_WHEN_IDLE: Duration = Duration::from_mins(1);

/// The record of a job that is final or stale.
enum Wait {
    Ended(JobRecord),
    /// Cancelled on a termination signal.
    Cancelled(JobRecord),
}

pub struct Vai {
    client: Client,
    /// Jobs submitted and not yet cancelled by a termination signal.
    submitted: Mutex<Vec<JobId>>,
}

impl Vai {
    /// The daemon of the current user. If none runs, the first request starts one from this
    /// executable, which exits once it has been idle for [`EXIT_WHEN_IDLE`] or
    /// `$VAI_DAEMON_EXIT_WHEN_IDLE`.
    pub fn from_env() -> Result<Self> {
        let idle = match std::env::var("VAI_DAEMON_EXIT_WHEN_IDLE") {
            Ok(value) => vai_api::parse_duration(&value)
                .map_err(anyhow::Error::msg)
                .with_context(|| format!("VAI_DAEMON_EXIT_WHEN_IDLE={value:?}"))?,
            Err(_) => EXIT_WHEN_IDLE,
        };
        Ok(Self {
            client: Client::from_env()?
                .with_current_exe()
                .with_exit_when_idle(idle),
            submitted: Mutex::new(Vec::new()),
        })
    }

    /// Submit `step` as one job labelled `label` that reserves `cpus`, wait for it, then write its output. A
    /// termination signal that `runner` receives cancels the job. The job's `config`, if any, goes
    /// in a file of the job's own that `KNF_CONFIG_PATH` names.
    pub fn run(
        &self,
        step: &Step,
        config: Option<&Resolved>,
        label: &str,
        cpus: NonZeroU32,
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
        let mut env: std::collections::BTreeMap<String, String> = step
            .environment()
            .into_iter()
            .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
            .collect();
        if let Some(config) = config {
            let path = scripts
                .path()
                .join(format!("config.{}", config.format.extension()));
            std::fs::write(&path, &config.text)?;
            let path = path
                .into_os_string()
                .into_string()
                .map_err(|_| anyhow::anyhow!("non-UTF-8 config path"))?;
            env.insert("KNF_CONFIG_PATH".to_owned(), path);
        }
        let options = SubmitOptions::new()
            .cwd(step.cwd())
            .env(env)
            .cpus(cpus)
            .label(label);
        if runner.interrupted().is_some() {
            return Ok(interrupted());
        }
        let id = runtime
            .block_on(self.client.submit(Argv::new(words)?, options))
            .context("submitting to vai")?;
        self.submitted.lock().unwrap().push(id);
        report(format_args!("{label}: vai job {id}"));
        let (record, cancelled) = match self.wait(&runtime, id, runner)? {
            Wait::Ended(record) => (record, false),
            Wait::Cancelled(record) => (record, true),
        };
        // Like a local step, a job leaves nothing running in its process group.
        if let Some(process) = record.process() {
            // `pid_t` is `i32`; the job record stores that process id as `u32`.
            #[allow(clippy::cast_possible_wrap)]
            let _ = killpg(Pid::from_raw(process.pid() as i32), Signal::SIGKILL);
        }
        if cancelled {
            // The terminal may not be reading, so skip the output rather than block on it.
            return Ok(interrupted());
        }
        self.write_output(id, runner);
        if runner.interrupted().is_some() {
            return Ok(interrupted());
        }
        Ok(Finished {
            status: Status::Exited(exit_status(&record)?),
            stdout: vec![],
            stderr: vec![],
        })
    }

    /// Wait for the job to end, cancelling it on a termination signal.
    fn wait(&self, runtime: &Runtime, id: JobId, runner: &Runner) -> Result<Wait> {
        let target = || vec![Target::Job(id)];
        let record = |waited: vai_api::Waited| {
            waited
                .jobs
                .into_iter()
                .next()
                .context("the daemon forgot the job")
        };
        loop {
            if runner.interrupted().is_some() {
                self.cancel_submitted(runtime)?;
                let waited = runtime.block_on(self.client.wait(target(), None))?;
                return Ok(Wait::Cancelled(record(waited)?));
            }
            let waited = runtime.block_on(self.client.wait(target(), Some(POLL)))?;
            if !waited.timed_out {
                return Ok(Wait::Ended(record(waited)?));
            }
        }
    }

    /// Cancel every job submitted so far in one request. The daemon then ends the queued jobs
    /// before a cancelled job frees its CPUs, which cancelling job by job would not guarantee.
    fn cancel_submitted(&self, runtime: &Runtime) -> Result<()> {
        let ids = std::mem::take(&mut *self.submitted.lock().unwrap());
        if ids.is_empty() {
            return Ok(());
        }
        let targets = ids.iter().map(|&id| Target::Job(id)).collect();
        if let Err(error) = runtime.block_on(self.client.cancel(targets)) {
            // Leave the jobs for another thread to cancel.
            self.submitted.lock().unwrap().extend(ids);
            return Err(error.into());
        }
        Ok(())
    }

    /// Copy the job's stdout and stderr logs, whole, so the output of jobs never mixes. A
    /// termination signal stops the wait, since a reader that has stopped reading can block the
    /// copy forever.
    /// A log that cannot be read is reported, but the job's status stands.
    fn write_output(&self, id: JobId, runner: &Runner) {
        let paths = self.client.paths();
        let (stdout, stderr) = (paths.stdout(id), paths.stderr(id));
        let (done, copied) = mpsc::channel();
        // Not joined: the process exits without it if a signal arrives first.
        thread::spawn(move || {
            copy(&stdout, &mut io::stdout().lock());
            copy(&stderr, &mut io::stderr().lock());
            let _ = done.send(());
        });
        while let Err(RecvTimeoutError::Timeout) = copied.recv_timeout(POLL) {
            if runner.interrupted().is_some() {
                break;
            }
        }
    }
}

fn copy(log: &Path, out: &mut dyn Write) {
    match File::open(log) {
        // The terminal can be gone after a hangup, so a failed write is not an error.
        Ok(mut file) => {
            let _ = io::copy(&mut file, out);
        }
        Err(e) => report(format_args!("cannot read {}: {e}", log.display())),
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
