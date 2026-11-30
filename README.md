# Roda

Roda reproduces results by running shell commands from a Markdown methods document in dependency order.

## Installation

On Unix, install from the checkout with Rust 1.89 or later.

```sh
cargo install --locked --path crates/roda
```

## Usage

Try the [example paper](crates/roda/tests/fixtures/paper/methods.md) in a temporary directory.

```sh
paper=$(mktemp -d)
cp crates/roda/tests/fixtures/paper/methods.md "$paper/"
cd "$paper"
roda list methods.md
roda plan 'methods.md#figure-2'
roda run 'methods.md#main-results' --jobs 2 --set MIN_COVERAGE=0.90
```

A file target runs the whole document. A heading target runs its selected jobs and their prerequisites. Each invocation reruns shared prerequisites once.

## Features

- Shell fences marked with `sh` or `bash` run by default. Pass `skip=true` (e.g. `sh skip=true`) to opt out. Each fence starts a fresh shell in the document directory. Roda enables `-eu` in both shells and `pipefail` in Bash.
- Serial runs inherit stdin from a pipe or redirected file. With terminal input or `--jobs` greater than one, fences receive EOF.
- If a fence starts work in the background to produce an output, use `wait` in that fence. Roda stops remaining processes in the job’s process group when the foreground work finishes, before checking outputs.
- Write `Depends on:` as a paragraph followed by a bullet list of heading links. Link to a group to select its runnable descendants, or collect links under a dependency-only heading to define an aggregate.
- Declare files with `Produces:` followed by a bullet list of file links or code spans. Code spans accept `{PARAM}` placeholders. Failed jobs restore previous outputs.
- On `SIGINT`, `SIGTERM`, or `SIGHUP`, Roda stops running jobs, restores their outputs, and exits with 128 plus the signal number. Hangups stay ignored under `nohup`.
- Declare string defaults under `roda.params` in YAML frontmatter. A value is a string unless YAML reads it as a number, as `true` or `false`, or as null. Quote such values, including ones with leading zeros or underscores such as `0755` and `1_000`. Parameters overlay the inherited environment, including `PATH`. Overrides can affect command lookup and shell behavior.
- Set `--jobs N` to run independent sections concurrently. With multiple workers, Roda labels output lines and writes one log per job under `.roda/`.

## Caveats

Run trusted documents. Keep outputs in ordinary files beneath the document directory. Roda reserves `.roda/` for logs and temporary backups. Concurrent invocations in the same document directory are unsupported. Put loops inside scripts or invoke Roda once per parameter value.
