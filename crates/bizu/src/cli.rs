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
        #[command(flatten)]
        options: ListOptions,
    },
    /// Describe a heading: its description, dependencies and declared outputs.
    Help(Selection),
    /// Show the jobs and dependencies selected by a target.
    Plan(Selection),
    /// Execute the target and its prerequisites as jobs of the vai daemon.
    Run(Selection),
    /// Print the resolved config of a heading's job.
    Config(Selection),
}

#[derive(Args, Default)]
pub struct ListOptions {
    /// Show the source file and line for each heading.
    #[arg(short, long)]
    pub verbose: bool,
    /// Limit nesting depth, with top-level headings at depth 0.
    #[arg(short, long)]
    pub depth: Option<usize>,
    /// Print the task tree as JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args)]
pub struct Selection {
    /// Document path with an optional #heading fragment.
    pub target: String,
    /// Override a declared parameter.
    #[arg(long = "set", value_name = "NAME=VALUE", value_parser = assignment)]
    pub overrides: Vec<(String, String)>,
    /// Merge a JSON or TOML file, or a KEY.PATH=VALUE, over the config of every selected job.
    #[arg(short = 'c', long = "config", value_name = "FILE|KEY=VALUE")]
    pub configs: Vec<String>,
}

fn assignment(s: &str) -> Result<(String, String), String> {
    s.split_once('=')
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .ok_or_else(|| "expected NAME=VALUE".into())
}
