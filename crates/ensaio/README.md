# ensaio

The `ens` command-line tool. It reproduces results by running shell commands from a Markdown methods document in dependency order.

## Installation

On Unix, install from the checkout with Rust 1.89 or later.

```sh
cargo install --locked --path crates/ensaio
```

## Usage

```sh
ens list methods.md
ens plan 'methods.md#figure-2'
ens run 'methods.md#main-results' --jobs 2 --set MIN_COVERAGE=0.90
```

## Features

- `ens list` shows the sections that can be run.
- `ens plan` prints parameters, jobs, produced outputs and dependency edges without launching a shell.
- `ens run` executes a document or a heading with its prerequisites, optionally in parallel.
- Exits with 128 plus the signal number when interrupted, after restoring outputs of unfinished jobs.

The document format, options and caveats are in the [workspace README](../../README.md). The parsing and planning live in `ensaio-dag`, and execution lives in `ensaio-exec`.
