use clap::{Args, Parser, Subcommand};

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
    /// List selectable headings, their descriptions and direct dependencies.
    List {
        document: String,
        /// Show the source file and line for each heading.
        #[arg(short, long)]
        verbose: bool,
    },
    /// Describe a heading: its description, dependencies and declared outputs.
    Help(Target),
    /// Show the jobs and dependencies selected by a target.
    Plan(Target),
    /// Execute the target and its prerequisites as jobs of the vai daemon.
    Run(Target),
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
