mod capture;
mod cli;
mod interrupt;
mod outputs;
mod run;

use anyhow::{Context, Result};
use clap::Parser;
use cli::{Action, Cli};
use ensaio_core::{Params, parse, plan};
use run::RunOutcome;
use std::{
    fs,
    io::{self, Write},
    process::ExitCode,
};

fn main() -> Result<ExitCode> {
    let action = Cli::parse().command;
    let (path, fragment, overrides) = match &action {
        Action::List { document } => (document.as_str(), None, Params::new()),
        Action::Plan(t) | Action::Run { target: t, .. } => {
            let (path, fragment) = t
                .target
                .split_once('#')
                .map_or((t.target.as_str(), None), |(p, f)| (p, Some(f)));
            (path, fragment, t.overrides.iter().cloned().collect())
        }
    };
    let text = fs::read_to_string(path).with_context(|| format!("reading {path}"))?;
    let book = parse(&text).with_context(|| path.to_owned())?;
    let plan = plan(&book, fragment, &overrides).with_context(|| path.to_owned())?;
    match action {
        Action::List { .. } => {
            for s in book.sections() {
                if plan.selectable().contains(s.id()) {
                    println!("#{}\t{}\t{}:{}", s.id(), s.title(), path, s.line().number());
                }
            }
        }
        Action::Plan(_) => {
            for (k, v) in plan.params() {
                println!("param {k}={v}");
            }
            for (_, job) in plan.jobs() {
                println!("job {}\t{}:{}", job.id, path, job.line.number());
                for output in &job.outputs {
                    println!("  produces {output}");
                }
            }
            for (from, to) in plan.edges() {
                println!("{from} → {to}");
            }
        }
        Action::Run { jobs, .. } => {
            let dir = std::path::Path::new(path)
                .canonicalize()?
                .parent()
                .unwrap()
                .to_owned();
            if let RunOutcome::Interrupted(signal) = run::run(&plan, &dir, jobs.get())? {
                // The terminal can be gone after a hangup, so a failed write must not panic.
                let _ = writeln!(io::stderr(), "interrupted by {signal}");
                return Ok(ExitCode::from(128 + signal as u8));
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}
