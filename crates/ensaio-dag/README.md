# ensaio-dag

The methods grammar: sections of a Markdown document whose shell fences run in dependency order.

## Installation

Not published. Depend on it by path from within the workspace.

```toml
ensaio-dag = { path = "crates/ensaio-dag" }
```

## Usage

Parse a document and plan the jobs for a heading. This is what the `ens` binary does.

```rust
use ensaio_dag::{Params, parse, plan};

let book = parse(&text)?;
let plan = plan(&book, Some("figure-2"), &Params::new())?;
for (_, job) in plan.jobs() {
    println!("{}", job.id);
}
```

## Features

- Parses `sh` and `bash` fences, `Depends on:` lists, `Produces:` lists and `ensaio.params` frontmatter into a `Runbook`.
- Builds a `Plan` for a whole document or for one heading and its prerequisites, with parameter overrides.
- Rejects cycles, unknown links and malformed declarations with errors located in the source.
- Produces jobs, output paths and dependency edges for `ensaio-exec` to run.

See the rustdoc (`cargo doc -p ensaio-dag --open`) and the [workspace README](../../README.md) for the document syntax.
