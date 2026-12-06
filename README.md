# Ensaio

Ensaio reproduces results by running shell commands from a Markdown methods document in dependency order.

## Installation

On Unix, install from the checkout with Rust 1.95 or later.

```sh
cargo install --locked --path crates/ensaio
```

`ens run` runs jobs through the [vai](https://github.com/binado/vai) daemon. `ens` contains the daemon, so it needs no separate install. Install the `vai` CLI too if you want `vai ps`, `vai logs` and the other commands.

## Usage

Try the [example paper](crates/ensaio/tests/fixtures/paper/methods.md) in a temporary directory.

```sh
paper=$(mktemp -d)
cp crates/ensaio/tests/fixtures/paper/methods.md "$paper/"
cd "$paper"
ens list methods.md
ens help 'methods.md#fit-the-model'
ens plan 'methods.md#figure-2'
ens run 'methods.md#main-results' --set MIN_COVERAGE=0.90
```

`ens list` prints each selectable heading with its location and the first sentence of its description. `ens help 'methods.md#heading'` prints the heading's full description and its dependencies. Without a fragment, `ens help` behaves like `ens list`.

A file target runs the whole document. A heading target runs its selected jobs and their prerequisites. Each invocation reruns shared prerequisites once.

## Features

- Shell fences marked with `sh` or `bash` run by default. Pass `skip=true` (e.g. `sh skip=true`) to opt out. Each fence starts a fresh shell in the document directory. Ensaio enables `-eu` in both shells and `pipefail` in Bash.
- `ens run` submits each job to the vai daemon. If none is running, `ens` starts one from its own executable, which keeps running after `ens` exits and is shared with every other vai client. A job is submitted once its prerequisites have succeeded, labelled with its heading, and the daemon's CPU budget decides how many run at once, shared with every other vai job. Each job reserves one CPU, so vai sets `OMP_NUM_THREADS` and the other thread variables to 1. Raise the budget with `vai daemon --cpus N`.
- Ensaio prints `<heading>: vai job N` when it submits a job, and the job's stdout and stderr, whole, when it ends. With the `vai` CLI installed, `vai logs N --follow` shows a job while it runs, and `vai show N` records where it came from.
- After a job fails, Ensaio submits no further jobs. Jobs already submitted run to the end.
- Fences receive EOF on stdin.
- If a fence starts work in the background, use `wait` in that fence. Ensaio stops remaining processes in the job’s process group when the job ends.
- Describe a section with a plain paragraph directly under its heading. `ens list` and `ens help` show it as plain text: code and link text stay, emphasis markers and link destinations go. A paragraph after a fence, label, list or other block is ordinary prose, not a description.
- Write `Depends on:` as a paragraph followed by a bullet list of heading links. Link to a group to select its runnable descendants, or collect links under a dependency-only heading to define an aggregate.
- `Produces:` and `For each:` are reserved labels. Using either is an error.
- On `SIGINT`, `SIGTERM`, or `SIGHUP`, Ensaio cancels its submitted jobs in vai and exits with 128 plus the signal number. Hangups stay ignored under `nohup`.
- Declare string defaults under `ensaio.params` in YAML frontmatter. A value is a string unless YAML reads it as a number, as `true` or `false`, or as null. Quote such values, including ones with leading zeros or underscores such as `0755` and `1_000`. Parameters overlay the inherited environment, including `PATH`. Overrides can affect command lookup and shell behavior.

## Document syntax

These rules hold for every grammar built on `ensaio-core`, including the [prova](crates/prova/README.md) test fixtures.

- **Labels.** A label is a one-line paragraph that ends in `:` and comes right before a list or a fence. Its text is plain (`Depends on:`) or a single code span (`` `stdout`: ``).
- **Fence info strings.** The format is `lang key=value key="quoted value"`. The first word is the language, so editors still highlight the fence. Bare flags (`sh skip`), commas (`rust,ignore`) and repeated keys are errors in fences that a grammar runs. Fences in other languages are documentation.
- **Heading IDs.** Headings get GitHub-style fragments, with repeats numbered. `{#custom-id}` at the end of a heading sets its fragment instead.
- **Frontmatter.** YAML only, and only at the very start of the file. Each grammar owns one top-level key, such as `ensaio:`.

## Caveats

Run trusted documents. Ensaio does not track the files a job writes: a failed or interrupted job can leave partial files behind. Ensaio reserves `.ensaio/` for the scripts of running jobs; vai keeps the logs. Concurrent invocations in the same document directory are unsupported. Put loops inside scripts or invoke `ens` once per parameter value.
