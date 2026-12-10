# Ensaio

Ensaio reproduces results by running shell commands from a Markdown methods document in dependency order.

## Installation

On Unix, install the `ens` binary from PyPI. It needs no Rust toolchain.

```sh
pip install pyensaio        # or: uv tool install pyensaio
```

The distribution is `pyensaio` because `ensaio` on PyPI is an unrelated project. To build from the checkout instead, use Rust 1.95 or later.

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

`ens list` shows each selectable heading with its fragment, the first sentence of its description, and its direct dependencies. Tree guides follow the Markdown heading hierarchy. In a terminal, titles are highlighted and long lines wrap with their guides. Use `ens list methods.md --verbose` (or `-v`) to show the file and line for each heading. `ens help 'methods.md#heading'` prints the heading's full description and its dependencies. Without a fragment, `ens help` behaves like `ens list`.

Use `ens list methods.md --depth 1` (or `-d 1`) to show top-level headings and their immediate children. Top-level headings are at depth zero, and the default shows all levels. The depth limit applies to headings in the tree. Direct dependencies can still point to headings below the limit.

Use `ens list methods.md --json` for a JSON array of top-level headings. Each object has a `title`, `fragment`, `description` (a first-sentence summary or `null`), `dependencies` (an array of fragments), and `children` (an array of nested headings). `--depth` also applies to JSON, and `--verbose` adds a `location` object with `path` and `line`.

A file target runs the whole document. A heading target runs its selected jobs and their prerequisites. Each invocation reruns shared prerequisites once.

## Features

- Shell fences marked with `sh` or `bash` run by default, and so do fences in languages declared under `ensaio.interpreters`. Pass `skip=true` (e.g. `sh skip=true`) to opt out. Each fence starts a fresh shell in the document directory. Ensaio enables `-eu` in both shells and `pipefail` in Bash.
- `ens run` submits each job to the vai daemon. If none is running, `ens` starts one from its own executable. It is shared with every other vai client and exits once it has had nothing to do for a minute (set `VAI_DAEMON_EXIT_WHEN_IDLE`, such as `10m`, to change that); the next client starts a new one, and job records stay on disk. A daemon started with `vai daemon` keeps its own setting. A job is submitted once its prerequisites have succeeded, labelled with its heading, and the daemon's CPU budget decides how many run at once, shared with every other vai job. A job reserves one CPU unless the frontmatter or its fences ask for more (see below), and vai sets `OMP_NUM_THREADS` and the other thread variables to match. Raise the budget with `vai daemon --cpus N`; vai refuses a job that needs more than the whole budget.
- Ensaio prints `<heading>: vai job N` when it submits a job, and the job's stdout and stderr, whole, when it ends. With the `vai` CLI installed, `vai logs N --follow` shows a job while it runs, and `vai show N` records where it came from.
- After a job fails, Ensaio submits no further jobs. Jobs already submitted run to the end.
- Fences receive EOF on stdin.
- If a fence starts work in the background, use `wait` in that fence. Ensaio stops remaining processes in the job’s process group when the job ends.
- Describe a section with a plain paragraph directly under its heading. `ens list` and `ens help` show it as plain text: code and link text stay, emphasis markers and link destinations go. A paragraph after a fence, label, list or other block is ordinary prose, not a description.
- Write `Depends on:` as a paragraph followed by a bullet list of heading links. Link to a group to select its runnable descendants, or collect links under a dependency-only heading to define an aggregate.
- `Produces:` and `For each:` are reserved labels. Using either is an error.
- On `SIGINT`, `SIGTERM`, or `SIGHUP`, Ensaio cancels its submitted jobs in vai and exits with 128 plus the signal number. Hangups stay ignored under `nohup`.

## Frontmatter

Settings go under the `ensaio:` key of the YAML frontmatter. An unknown key is an error.

```yaml
---
ensaio:
  params:
    MIN_COVERAGE: "0.80"
  interpreters:
    python: [uv, run, python]
    julia: { argv: [julia, --project], ext: jl }
  cpus: 2
  join_fences: true
  requires: [uv, julia]
  root: tasks
---
```

- `params` declares string defaults, which `--set NAME=VALUE` overrides. A value is a string unless YAML reads it as a number, as `true` or `false`, or as null. Quote such values, including ones with leading zeros or underscores such as `0755` and `1_000`. Parameters overlay the inherited environment, including `PATH`. Overrides can affect command lookup and shell behavior.
- `interpreters` maps a fence language to the command that runs it. Ensaio writes the fence to a file and runs `<argv…> FILE`, in the document directory with the parameters set. Consecutive fences of one such language in a section run as one script, so later fences see the state that earlier ones left, even with prose or `skip=true` fences between them. A fence that runs in another language, or a fence marked `fresh=true`, ends the run and starts a new script. Set `join_fences: false` to run every fence on its own. Blank lines keep each fence at its distance from the first, so line `n` of the script is document line `L + n` when the first fence opens at line `L`. A fence can run with another language's interpreter with `interpreter=NAME`, such as `python interpreter=plain` with `plain: [python]` declared. The fence keeps its language for highlighting, and it joins only with neighbours that use the same interpreter. Use the mapping form with `ext` for tools that need a file extension, such as `uv run` with inline script metadata (`{ argv: [uv, run], ext: py }`). Key by the fence language, so editors still highlight it. `sh` and `bash` cannot be redefined.
- `join_fences` is whether consecutive fences of a declared language join into one script, `true` by default (see `interpreters`).
- `cpus` is how many CPUs each job reserves in vai, 1 by default. A fence can ask for more with `cpus=N` (e.g. `python cpus=8`), and a job reserves the most that any of its fences asks for.
- `requires` lists commands that must be on `PATH` before `ens run` submits anything. A parameter named `PATH` changes where Ensaio looks. A name with a slash is a path from the document directory.
- `root` names a heading, by its fragment, whose subtree holds the tasks. Everything outside it is plain Markdown: its fences never run and its labels are prose, which lets a README keep install snippets next to a `# Tasks` section. `ens list` and file targets cover only the root and its subsections, and a `Depends on:` link out of the root is an error.

## Document syntax

These rules hold for every grammar built on `ensaio-core`, including the [prova](crates/prova/README.md) test fixtures.

- **Labels.** A label is a one-line paragraph that ends in `:` and comes right before a list or a fence. Its text is plain (`Depends on:`) or a single code span (`` `stdout`: ``).
- **Fence info strings.** The format is `lang key=value key="quoted value"`. The first word is the language, so editors still highlight the fence. Bare flags (`sh skip`), commas (`rust,ignore`) and repeated keys are errors in fences that a grammar runs. Fences in other languages are documentation.
- **Heading IDs.** Headings get GitHub-style fragments, with repeats numbered. `{#custom-id}` at the end of a heading sets its fragment instead.
- **Frontmatter.** YAML only, and only at the very start of the file. Each grammar owns one top-level key, such as `ensaio:`.

## Caveats

Run trusted documents. Ensaio does not track the files a job writes: a failed or interrupted job can leave partial files behind. Ensaio reserves `.ensaio/` for the scripts of running jobs; vai keeps the logs. Concurrent invocations in the same document directory are unsupported. Put loops inside scripts or invoke `ens` once per parameter value.

## Development

Day-to-day checks live in [tasks.md](tasks.md) and mirror `mise.toml`. `mise run ci` stays canonical. `mise run test-py` builds the [pytest-prova](crates/prova-py/README.md) plugin into the active virtualenv and runs its tests.
