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
    os::unix::process::CommandExt,
    path::Path,
    process::{Child, Command, ExitStatus},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

const POLL: Duration = Duration::from_millis(20);

fn terminate(group: Pid) -> Result<()> {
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

fn wait(child: &mut Child, interrupt: &AtomicBool) -> Result<ExitStatus> {
    loop {
        if interrupt.load(Ordering::SeqCst) {
            terminate(Pid::from_raw(child.id() as i32))?;
            child.wait()?;
            bail!("interrupted");
        }
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        thread::sleep(POLL);
    }
}

fn execute(
    job: &Job,
    params: &Params,
    dir: &Path,
    work: &Path,
    interrupt: &AtomicBool,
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
        .current_dir(dir)
        .process_group(0);
    if interrupt.load(Ordering::SeqCst) {
        bail!("interrupted");
    }
    let mut child = cmd.spawn()?;
    let status = wait(&mut child, interrupt)?;
    if !status.success() {
        bail!("shell exited with {status}");
    }
    Ok(())
}

fn run_job(
    job: &Job,
    params: &Params,
    dir: &Path,
    state: &Path,
    interrupt: &AtomicBool,
) -> Result<()> {
    let mut outputs = Outputs::new(dir, state)?;
    let result = outputs
        .stage(&job.outputs)
        .and_then(|()| execute(job, params, dir, outputs.work.path(), interrupt))
        .and_then(|()| outputs.verify());
    if let Err(e) = result {
        outputs
            .restore()
            .with_context(|| format!("job failed: {e:#}"))?;
        return Err(e);
    }
    Ok(())
}

pub fn run(plan: &Plan, dir: &Path) -> Result<()> {
    let dir = dir.canonicalize()?;
    let state = private_dir(&dir)?;
    let interrupt = Arc::new(AtomicBool::new(false));
    signal_hook::flag::register(signal_hook::consts::SIGINT, interrupt.clone())?;
    let mut done = BTreeSet::new();
    while done.len() < plan.jobs.len() {
        let job = plan
            .jobs
            .iter()
            .find(|j| {
                !done.contains(&j.id)
                    && plan
                        .edges
                        .iter()
                        .filter(|(_, to)| *to == j.id)
                        .all(|(from, _)| done.contains(from))
            })
            .context("no ready jobs")?;
        if let Err(e) = run_job(job, &plan.params, &dir, &state, &interrupt) {
            for pending in &plan.jobs {
                if pending.id != job.id && !done.contains(&pending.id) {
                    eprintln!("skipped {}", pending.id);
                }
            }
            return Err(e).with_context(|| format!("job {}", job.id));
        }
        done.insert(job.id.clone());
    }
    Ok(())
}
