mod cli;
mod outputs;
mod run;

use anyhow::{Context, Result};
use clap::Parser;
use cli::{Action, Cli};
use roda_core::{Params, parse, plan};
use std::fs;

fn main() -> Result<()> {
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
            for s in &book.sections {
                if plan.selectable.contains(&s.id) {
                    println!("#{}\t{}\t{}:{}", s.id, s.title, path, s.span.line);
                }
            }
        }
        Action::Plan(_) => {
            for (k, v) in &plan.params {
                println!("param {k}={v}");
            }
            for job in &plan.jobs {
                println!("job {}\t{}:{}", job.id, path, job.span.line);
                for output in &job.outputs {
                    println!("  produces {}", output.display());
                }
            }
            for (from, to) in &plan.edges {
                println!("{from} → {to}");
            }
        }
        Action::Run { jobs, .. } => {
            let dir = std::path::Path::new(path)
                .canonicalize()?
                .parent()
                .unwrap()
                .to_owned();
            run::run(&plan, &dir, jobs.get())?;
        }
    }
    Ok(())
}
