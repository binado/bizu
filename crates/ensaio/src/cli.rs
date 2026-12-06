use clap::{Args, Parser, Subcommand};
use std::num::NonZeroUsize;

#[derive(Parser)]
#[command(
    version,
    about = "Reproduce results from a Markdown methods document",
    disable_help_subcommand = true
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Action,
}

#[derive(Subcommand)]
pub enum Action {
    /// List selectable headings, their fragments and the first sentence of their descriptions.
    List { document: String },
    /// Describe a heading: its description, dependencies and declared outputs.
    Help(Target),
    /// Show the jobs and dependencies selected by a target.
    Plan(Target),
    /// Execute the target and its prerequisites.
    Run {
        #[command(flatten)]
        target: Target,
        /// Maximum number of jobs running at once.
        #[arg(long, default_value = "1")]
        jobs: NonZeroUsize,
        /// Submit jobs to the vai daemon, whose CPU budget decides how many run at once.
        #[arg(long, conflicts_with = "jobs")]
        vai: bool,
    },
}

#[derive(Args)]
pub struct Target {
    /// Document path with an optional #heading fragment.
    pub target: String,
    /// Override a declared parameter.
    #[arg(long = "set", value_name = "NAME=VALUE", value_parser = assignment)]
    pub overrides: Vec<(String, String)>,
}

fn assignment(s: &str) -> Result<(String, String), String> {
    s.split_once('=')
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .ok_or_else(|| "expected NAME=VALUE".into())
}
