# bizu-test

A harness for command-line tests written as Markdown. Each section of a `.md` file is one libtest trial that runs a binary against inline input files and compares stdout, stderr and the exit code. bizu-test reads fixtures with `bizu-core` and runs them with `bizu-exec`.

## Wiring

```rust
use std::path::Path;

fn main() {
    bizu_test::main(
        "resources/mdtest",
        bizu_test::Config { program: "knf", bin: Path::new(env!("CARGO_BIN_EXE_knf")), env: &[] },
    )
}
```

The test target needs `harness = false`. `main` collects the `.md` files in the directory, relative to the package root and without searching subdirectories, and names each trial after its file and heading path, such as `cli.md - Help - Version`.

Harnesses that drive tests one by one, such as the [pytest plugin](../bizu-test-py/README.md), use `Fixture`: `Fixture::read` parses a file, `check` runs one test and returns its mismatches, and `bless` returns the text with the chosen tests' expected output rewritten.

## Format

- Each heading is a section. A section with a `console` block is a test. Child sections inherit the input files of their parents and may override them by path.
- `` `path/to/file`: `` followed by a fence writes an input file into a fresh temp directory. The path must be relative and must not contain `..`.
- The `console` block holds one `$ [NAME=VALUE ...] <program> <args>` line, with shell-style quoting, and an optional `? N` line for the expected exit code (default 0).
- `` `stdout`: `` and `` `stderr`: `` followed by a fence give the exact expected output. An absent block means empty output.
- Parsing is strict. Fences must not be indented, must be terminated and must be labelled. A test section holds exactly one `console` block and no subsections. Output blocks require a `console` block. Plain-text labels such as `Note:` are prose.
- The command runs with a cleared environment (only `PATH`, `HOME` set to a fresh empty directory, the variables of `Config::env`, and the declared variables), the temp directory as its working directory, and stdin closed. It fails its test if it runs longer than a minute.

## Running

- `cargo test --test <target> -- <substring>` runs only sections whose name contains it, and the other libtest flags such as `--exact` and `--list` work too.
- `MDTEST_UPDATE=1` makes each selected section rewrite its `stdout` and `stderr` blocks to match the actual output. Review the diff.

## Credits

The format and workflow are modelled on the `mdtest` framework of [ty](https://github.com/astral-sh/ty), the Python type checker in Astral's [ruff](https://github.com/astral-sh/ruff) repository ([`crates/ty_test`](https://github.com/astral-sh/ruff/tree/main/crates/ty_test)). No code is copied; any mistakes are ours.
