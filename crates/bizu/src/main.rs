mod cli;
mod description;
mod listing;
mod run;
mod vai;

use anyhow::{Context, Result, anyhow, bail};
use bizu_dag::{Override, Params, Plan, Runbook, parse, plan};
use clap::Parser;
use cli::{Action, Cli};
use listing::list;
use run::RunOutcome;
use std::{
    fs,
    io::{self, Write},
    process::ExitCode,
};

fn help(book: &Runbook, id: &str) {
    let section = book
        .sections()
        .iter()
        .find(|s| s.id().as_str() == id)
        .expect("planning found the heading");
    println!("{} (#{})", section.title(), section.id());
    if let Some(text) = section.description() {
        println!("\n{text}");
    }
    let dependencies: Vec<_> = section.dependencies().collect();
    if !dependencies.is_empty() {
        println!("\nDepends on:");
        for id in dependencies {
            println!("  #{id}");
        }
    }
}

/// Print the resolved config of the job at `id`.
fn config(plan: &Plan, id: Option<&str>, overrides: &[Override]) -> Result<()> {
    let id = id.context("bizu config needs a #heading target")?;
    let (index, _) = plan
        .jobs()
        .find(|(_, job)| job.id.as_str() == id)
        .with_context(|| format!("#{id} is not a job"))?;
    let resolved = plan
        .config(index, overrides)?
        .with_context(|| format!("#{id} has no config"))?;
    print!("{}", resolved.text);
    Ok(())
}

fn main() -> Result<ExitCode> {
    // `bizu run` starts the vai daemon by re-launching this executable.
    if let Some(code) = vai_daemon::run_if_daemon_mode() {
        return Ok(code);
    }
    let action = Cli::parse().command;
    let (path, fragment, overrides, configs) = match &action {
        Action::List { document, .. } => (document.as_str(), None, Params::new(), vec![]),
        Action::Help(t) | Action::Plan(t) | Action::Run(t) | Action::Config(t) => {
            let (path, fragment) = t
                .target
                .split_once('#')
                .map_or((t.target.as_str(), None), |(p, f)| (p, Some(f)));
            let configs = t
                .configs
                .iter()
                .map(|arg| Override::from_arg(arg).map_err(|e| anyhow!(e)))
                .collect::<Result<Vec<_>>>()?;
            (
                path,
                fragment,
                t.overrides.iter().cloned().collect(),
                configs,
            )
        }
    };
    let text = fs::read_to_string(path).with_context(|| format!("reading {path}"))?;
    let book = parse(&text).with_context(|| path.to_owned())?;
    let plan = plan(&book, fragment, &overrides).with_context(|| path.to_owned())?;
    if !configs.is_empty() && plan.jobs().all(|(_, job)| job.layers.is_empty()) {
        bail!("-c needs a selected job with a Config: fence");
    }
    match &action {
        Action::List { options, .. } => list(&book, &plan, path, options)?,
        Action::Help(_) => match fragment {
            Some(id) => help(&book, id),
            None => list(&book, &plan, path, &cli::ListOptions::default())?,
        },
        Action::Plan(_) => {
            for (k, v) in plan.params() {
                println!("param {k}={v}");
            }
            for (_, job) in plan.jobs() {
                println!("job {}\t{}:{}", job.id, path, job.line.number());
            }
            for (from, to) in plan.edges() {
                println!("{from} → {to}");
            }
        }
        Action::Config(_) => config(&plan, fragment, &configs)?,
        Action::Run(_) => {
            let dir = std::path::Path::new(path)
                .canonicalize()?
                .parent()
                .unwrap()
                .to_owned();
            if let RunOutcome::Interrupted(signal) = run::run(&plan, &configs, &dir)? {
                // The terminal can be gone after a hangup, so a failed write must not panic.
                let _ = writeln!(io::stderr(), "interrupted by {signal}");
                return Ok(ExitCode::from(128 + signal as u8));
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}
