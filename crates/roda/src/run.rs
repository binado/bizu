use crate::outputs::{Outputs, private_dir};
use anyhow::{Context, Result, bail};
use nix::{
    errno::Errno,
    sys::signal::{Signal, killpg},
    unistd::Pid,
};
use roda_core::{Job, Params, Plan, Shell};
use std::{
    collections::BTreeSet,
    fs,
    io::{self, BufRead, BufReader, IsTerminal, Write},
    os::unix::process::CommandExt,
    path::Path,
    process::{Child, Command, ExitStatus, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

const POLL: Duration = Duration::from_millis(20);

struct JobProcessGroup {
    child: Child,
}

impl JobProcessGroup {
    fn spawn(mut cmd: Command) -> Result<Self> {
        let child = cmd.process_group(0).spawn()?;
        Ok(Self { child })
    }

    fn finish(mut self, interrupt: &AtomicBool) -> Result<Option<ExitStatus>> {
        let status = self.wait_for_shell(interrupt);
        // Background descendants can still have the log pipe or declared outputs open.
        self.terminate().context("stopping job processes")?;
        self.child.wait()?;
        status
    }

    fn terminate(&self) -> Result<()> {
        let group = Pid::from_raw(self.child.id() as i32);
        let signal = |sig| match killpg(group, sig) {
            Ok(()) => Ok(true),
            Err(Errno::ESRCH) => Ok(false),
            Err(e) => Err(e),
        };
        if signal(Some(Signal::SIGTERM))? {
            let deadline = Instant::now() + Duration::from_secs(2);
            while Instant::now() < deadline {
                if !signal(None)? {
                    return Ok(());
                }
                thread::sleep(POLL);
            }
            signal(Some(Signal::SIGKILL))?;
        }
        Ok(())
    }

    fn wait_for_shell(&mut self, interrupt: &AtomicBool) -> Result<Option<ExitStatus>> {
        loop {
            if interrupt.load(Ordering::SeqCst) {
                return Ok(None);
            }
            if let Some(status) = self.child.try_wait()? {
                return Ok(Some(status));
            }
            thread::sleep(POLL);
        }
    }
}

fn capture(
    cmd: &mut Command,
    id: &str,
    state: &Path,
) -> Result<thread::JoinHandle<io::Result<()>>> {
    let log = tempfile::NamedTempFile::new_in(state)?;
    let mut log = log.persist(state.join(format!("{id}.log")))?;
    let (read, write) = io::pipe()?;
    cmd.stdout(write.try_clone()?).stderr(write);
    let label = format!("[{id}] ");
    Ok(thread::spawn(move || {
        let mut stream = BufReader::new(read);
        let mut line = Vec::new();
        while stream.read_until(b'\n', &mut line)? > 0 {
            log.write_all(&line)?;
            let mut out = io::stdout().lock();
            out.write_all(label.as_bytes())?;
            out.write_all(&line)?;
            if !line.ends_with(b"\n") {
                out.write_all(b"\n")?;
            }
            out.flush()?;
            line.clear();
        }
        Ok(())
    }))
}

fn execute(
    job: &Job,
    params: &Params,
    dir: &Path,
    work: &Path,
    interrupt: &AtomicBool,
    parallel: bool,
) -> Result<()> {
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
        driver.push_str(&format!("{shell} \"$1\" || {{ rc=$?; echo 'fence at line {} failed' >&2; exit \"$rc\"; }}\nshift\n",block.span.line));
    }
    let mut cmd = Command::new("/bin/sh");
    cmd.arg("-c")
        .arg(driver)
        .arg("roda")
        .args(files)
        .envs(params)
        .current_dir(dir);
    // Jobs have their own process groups. Reading from the terminal could stop them.
    if parallel || io::stdin().is_terminal() {
        cmd.stdin(Stdio::null());
    }
    if interrupt.load(Ordering::SeqCst) {
        bail!("interrupted");
    }
    let reader = if parallel {
        Some(capture(&mut cmd, &job.id.0, work.parent().unwrap())?)
    } else {
        None
    };
    let group = JobProcessGroup::spawn(cmd)?;
    let status = group.finish(interrupt)?;
    let log = reader.map(|reader| reader.join().expect("log reader panicked"));
    let Some(status) = status else {
        bail!("interrupted");
    };
    if !status.success() {
        bail!("shell exited with {status}");
    }
    log.transpose()?;
    Ok(())
}

fn run_job(
    job: &Job,
    params: &Params,
    dir: &Path,
    state: &Path,
    interrupt: &AtomicBool,
    parallel: bool,
) -> Result<()> {
    let mut outputs = Outputs::new(dir, state)?;
    let result = outputs
        .stage(&job.outputs)
        .and_then(|()| execute(job, params, dir, outputs.work.path(), interrupt, parallel))
        .and_then(|()| {
            outputs.verify()?;
            if interrupt.load(Ordering::SeqCst) {
                bail!("interrupted");
            }
            Ok(())
        });
    if let Err(e) = result {
        outputs
            .restore()
            .with_context(|| format!("job failed: {e:#}"))?;
        return Err(e);
    }
    Ok(())
}

pub fn run(plan: &Plan, dir: &Path, limit: usize) -> Result<()> {
    let state = private_dir(dir)?;
    let interrupt = Arc::new(AtomicBool::new(false));
    signal_hook::flag::register(signal_hook::consts::SIGINT, interrupt.clone())?;
    let stopped = AtomicBool::new(false);
    let mut started = BTreeSet::new();
    let mut done = BTreeSet::new();
    let mut failures = 0;
    thread::scope(|scope| -> Result<()> {
        let (tx, rx) = mpsc::channel();
        let mut active = 0;
        loop {
            while active < limit
                && !stopped.load(Ordering::SeqCst)
                && !interrupt.load(Ordering::SeqCst)
            {
                let ready = plan.jobs.iter().find(|j| {
                    !started.contains(&j.id)
                        && plan
                            .edges
                            .iter()
                            .filter(|(_, to)| *to == j.id)
                            .all(|(from, _)| done.contains(from))
                });
                let Some(job) = ready else { break };
                started.insert(job.id.clone());
                active += 1;
                let tx = tx.clone();
                let (state, interrupt, stopped) = (&state, &interrupt, &stopped);
                scope.spawn(move || {
                    let result = run_job(job, &plan.params, dir, state, interrupt, limit > 1);
                    if result.is_err() {
                        stopped.store(true, Ordering::SeqCst);
                    }
                    tx.send((&job.id, result)).expect("scheduler disconnected");
                });
            }
            if active == 0 {
                break;
            }
            let (id, result) = rx.recv()?;
            active -= 1;
            match result {
                Ok(()) => {
                    done.insert(id.clone());
                }
                Err(e) => {
                    eprintln!("job {id}: {e:#}");
                    failures += 1;
                }
            }
        }
        Ok(())
    })?;
    for job in &plan.jobs {
        if !started.contains(&job.id) {
            eprintln!("skipped {}", job.id);
        }
    }
    if failures > 0 {
        bail!("{failures} job(s) failed");
    }
    if interrupt.load(Ordering::SeqCst) {
        bail!("interrupted");
    }
    Ok(())
}
