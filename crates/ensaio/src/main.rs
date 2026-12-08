mod cli;
mod description;
mod run;
mod vai;

use anyhow::{Context, Result};
use clap::Parser;
use cli::{Action, Cli};
use ensaio_dag::{Params, Plan, Runbook, parse, plan};
use run::RunOutcome;
use std::{
    env, fs,
    io::{self, IsTerminal, Write},
    process::ExitCode,
};

fn list(book: &Runbook, plan: &Plan, location_path: Option<&str>) {
    let color = io::stdout().is_terminal()
        && !env::var_os("NO_COLOR").is_some_and(|value| !value.is_empty())
        && !env::var_os("TERM").is_some_and(|value| value == "dumb");
    let (highlight, dim, italic, reset) = if color {
        ("\x1b[1;35m", "\x1b[2m", "\x1b[3m", "\x1b[0m")
    } else {
        ("", "", "", "")
    };

    let visible: Vec<_> = book
        .sections()
        .iter()
        .enumerate()
        .filter(|(_, section)| plan.selectable().contains(section.id()))
        .collect();
    let root = book.sections().len();
    let mut children = vec![Vec::new(); root + 1];
    for &(index, section) in &visible {
        children[section.parent_index().unwrap_or(root)].push(index);
    }

    let mut prefixes = vec![String::new(); root + 1];
    for (index, section) in visible {
        let parent = section.parent_index().unwrap_or(root);
        let prefix = &prefixes[parent];
        let siblings = &children[parent];
        let (branch, continuation) = if parent == root {
            ("", "  ")
        } else if siblings.last() == Some(&index) {
            ("└─ ", "   ")
        } else {
            ("├─ ", "│  ")
        };
        if siblings.first() != Some(&index) {
            if parent == root {
                println!();
            } else {
                println!("{dim}{prefix}│{reset}");
            }
        }
        let title = section.title();
        let id = section.id();
        let location = location_path
            .map(|path| format!("  {path}:{}", section.line().number()))
            .unwrap_or_default();
        println!(
            "{dim}{prefix}{branch}{reset}{highlight}{title}{reset}  {dim}#{id}{location}{reset}"
        );

        let detail_prefix = format!("{prefix}{continuation}");
        if let Some(text) = section.description() {
            println!(
                "{dim}{detail_prefix}{reset}{}",
                description::first_sentence(text)
            );
        }
        let dependencies: Vec<_> = section.dependencies().map(|id| format!("#{id}")).collect();
        if !dependencies.is_empty() {
            println!(
                "{dim}{detail_prefix}{italic}Depends on{reset} {dim}{}{reset}",
                dependencies.join(", ")
            );
        }
        prefixes[index] = detail_prefix;
    }
}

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

fn main() -> Result<ExitCode> {
    // `ens run` starts the vai daemon by re-launching this executable.
    if let Some(code) = vai_daemon::run_if_daemon_mode() {
        return Ok(code);
    }
    let action = Cli::parse().command;
    let (path, fragment, overrides) = match &action {
        Action::List { document, .. } => (document.as_str(), None, Params::new()),
        Action::Help(t) | Action::Plan(t) | Action::Run(t) => {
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
        Action::List { locations, .. } => list(&book, &plan, locations.then_some(path)),
        Action::Help(_) => match fragment {
            Some(id) => help(&book, id),
            None => list(&book, &plan, None),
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
        Action::Run(_) => {
            let dir = std::path::Path::new(path)
                .canonicalize()?
                .parent()
                .unwrap()
                .to_owned();
            if let RunOutcome::Interrupted(signal) = run::run(&plan, &dir)? {
                // The terminal can be gone after a hangup, so a failed write must not panic.
                let _ = writeln!(io::stderr(), "interrupted by {signal}");
                return Ok(ExitCode::from(128 + signal as u8));
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}
