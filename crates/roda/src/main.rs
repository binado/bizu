use clap::Parser;

#[derive(Parser)]
#[command(version, about = "Reproduce results from a Markdown methods document")]
struct Cli {}

fn main() {
    Cli::parse();
}
