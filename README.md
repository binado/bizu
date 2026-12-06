# Ensaio

Ensaio reproduces results by running shell commands from a Markdown methods document in dependency order.

## Installation

On Unix, install from the checkout with Rust 1.95 or later.

```sh
cargo install --locked --path crates/ensaio
```

## Usage

Try the [example paper](crates/ensaio/tests/fixtures/paper/methods.md) in a temporary directory.

```sh
paper=$(mktemp -d)
cp crates/ensaio/tests/fixtures/paper/methods.md "$paper/"
cd "$paper"
ens list methods.md
ens help 'methods.md#fit-the-model'
ens plan 'methods.md#figure-2'
ens run 'methods.md#main-results' --jobs 2 --set MIN_COVERAGE=0.90
```

`ens list` prints each selectable heading with its location and the first sentence of its description. `ens help 'methods.md#heading'` prints the heading's full description and its dependencies. Without a fragment, `ens help` behaves like `ens list`.

A file target runs the whole document. A heading target runs its selected jobs and their prerequisites. Each invocation reruns shared prerequisites once.

## Features

- Shell fences marked with `sh` or `bash` run by default. Pass `skip=true` (e.g. `sh skip=true`) to opt out. Each fence starts a fresh shell in the document directory. Ensaio enables `-eu` in both shells and `pipefail` in Bash.
- Serial runs inherit stdin from a pipe or redirected file. With terminal input or `--jobs` greater than one, fences receive EOF.
- If a fence starts work in the background, use `wait` in that fence. Ensaio stops remaining processes in the job’s process group when the foreground work finishes.
- Describe a section with a plain paragraph directly under its heading. `ens list` and `ens help` show it as plain text: code and link text stay, emphasis markers and link destinations go. A paragraph after a fence, label, list or other block is ordinary prose, not a description.
- Write `Depends on:` as a paragraph followed by a bullet list of heading links. Link to a group to select its runnable descendants, or collect links under a dependency-only heading to define an aggregate.
- `Produces:` and `For each:` are reserved labels. Using either is an error.
- On `SIGINT`, `SIGTERM`, or `SIGHUP`, Ensaio stops running jobs and exits with 128 plus the signal number. Hangups stay ignored under `nohup`.
- Declare string defaults under `ensaio.params` in YAML frontmatter. A value is a string unless YAML reads it as a number, as `true` or `false`, or as null. Quote such values, including ones with leading zeros or underscores such as `0755` and `1_000`. Parameters overlay the inherited environment, including `PATH`. Overrides can affect command lookup and shell behavior.
- Set `--jobs N` to run independent sections concurrently. With multiple workers, Ensaio labels output lines and writes one log per job under `.ensaio/`.
- Pass `--vai` to run each job through the [vai](https://github.com/binado/vai) daemon instead, which starts if it is not running (`vai` must be on `PATH`). Ensaio submits every job whose prerequisites have succeeded, labelled with its heading, and the daemon's CPU budget decides how many run at once, alongside other vai jobs. Each job reserves one CPU, so vai sets `OMP_NUM_THREADS` and the other thread variables to 1. Fences receive EOF on stdin. Ensaio prints each job's vai id when it submits it, and the job's stdout and stderr when it ends, so `vai logs ID --follow` shows a job while it runs. A termination signal cancels the running jobs. `--vai` and `--jobs` cannot be combined.

## Document syntax

These rules hold for every grammar built on `ensaio-core`, including the [prova](crates/prova/README.md) test fixtures.

- **Labels.** A label is a one-line paragraph that ends in `:` and comes right before a list or a fence. Its text is plain (`Depends on:`) or a single code span (`` `stdout`: ``).
- **Fence info strings.** The format is `lang key=value key="quoted value"`. The first word is the language, so editors still highlight the fence. Bare flags (`sh skip`), commas (`rust,ignore`) and repeated keys are errors in fences that a grammar runs. Fences in other languages are documentation.
- **Heading IDs.** Headings get GitHub-style fragments, with repeats numbered. `{#custom-id}` at the end of a heading sets its fragment instead.
- **Frontmatter.** YAML only, and only at the very start of the file. Each grammar owns one top-level key, such as `ensaio:`.

## Caveats

Run trusted documents. Ensaio does not track the files a job writes: a failed or interrupted job can leave partial files behind. Ensaio reserves `.ensaio/` for logs. Concurrent invocations in the same document directory are unsupported. Put loops inside scripts or invoke `ens` once per parameter value.
