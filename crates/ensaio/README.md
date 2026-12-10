# ensaio

The `ens` command-line tool. It reproduces results by running shell commands from a Markdown methods document in dependency order.

## Installation

On Unix, install the `ens` binary from PyPI. It needs no Rust toolchain.

```sh
pip install pyensaio        # or: uv tool install pyensaio
```

The distribution is `pyensaio` because `ensaio` on PyPI is an unrelated project. To build from the checkout instead, use Rust 1.95 or later.

```sh
cargo install --locked --path crates/ensaio
```

## Usage

```sh
ens list methods.md
ens plan 'methods.md#figure-2'
ens run 'methods.md#main-results' --set MIN_COVERAGE=0.90
```

## Features

- `ens list` shows the sections that can be run as a tree, with their direct dependencies. Use `-d` or `--depth` to limit nesting, `--json` for structured output, and `-v` or `--verbose` to show source lines.
- `ens plan` prints parameters, jobs and dependency edges without launching a shell.
- `ens run` executes a document or a heading with its prerequisites as jobs of the vai daemon, starting the daemon from `ens` itself if none is running.
- Exits with 128 plus the signal number when interrupted, after cancelling its jobs.

The document format, options and caveats are in the [workspace README](../../README.md). The parsing and planning live in `ensaio-dag`, `ensaio-exec` turns each job into a command, and `vai-api` submits it to the daemon.
