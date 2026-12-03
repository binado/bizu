# Design: a layered Markdown runner

Status: implemented. The notes at the end of the roda-exec section list where the code departs from this design.

Ensaio, formerly roda, began as one grammar: methods documents whose shell fences run in dependency order. The same machinery fits other consumers, most immediately the `mdtest` harness from `binado/knf`, ported here as `prova`. That harness runs command-line tests written as Markdown and is modelled on ty's mdtest. This document splits ensaio into layers so that each grammar is a thin crate over a shared, grammar-agnostic core.

## Crates

```
ensaio-core Markdown → Document, patterns and walker, attributes, frontmatter, diagnostics, rewriter
ensaio-exec Step execution: scripts and argv, process groups, capture, signals, timeouts
ensaio-dag  methods grammar (Depends on, Produces, params, outputs) and Plan   → core, exec
ensaio      CLI                                                                  → ensaio-dag, exec
prova       test grammar, comparison, bless                                      → core, exec
```

`ensaio-core` knows Markdown structure and nothing else. It has no notion of dependencies, outputs, shells, tests or a DAG. Each grammar decides what nodes mean.

## ensaio-core

### Document tree

The tree does not depend on the Markdown backend. pulldown-cmark is a private dependency, and every public type belongs to ensaio-core.

```rust
pub struct Document<'src> { text: &'src str, frontmatter: Option<Frontmatter>, sections: Vec<Section> }
pub struct Section { id: HeadingId, title: String, level: u8, parent: Option<SectionId>, heading: Span, nodes: Vec<Node> }
pub enum Node {
    Fence(Fence),
    Annotated { label: Label, label_span: Span, target: Box<Node> },
    List(List),
    Prose(Span),
}
pub enum Label { Text(String), Code(String) }
pub struct Fence { lang: Option<String>, attrs: Attrs, body: Span, span: Span }
```

- `Document` borrows the source text, and every `Span` is an exact byte range into it. Spans are needed for diagnostics and for rewriting.
- Content before the first heading belongs to an implicit root section at level 0. Grammars that forbid it reject it themselves.
- Only direct children of a section take part in matching. Fences inside lists, block quotes or HTML blocks count as prose.
- The raw tree stays public as an escape hatch for grammars the walker cannot express.

### Core syntax

These are the only rules that every grammar shares. The README documents them for users.

**Labels.** A label is a paragraph that is a single line ending in `:` and is immediately followed by a block (a list or a fence). The text before the colon is either plain text (`Depends on:`) or a single code span (`` `stdout`: ``).

**Fence info strings.** The format is `lang key=value key="quoted value"`. The first word is the language, so editors and renderers still highlight the fence (`sh skip=true` highlights as `sh`). Bare flags (`sh skip`) and rustdoc-style commas (`rust,ignore`) are not accepted. Duplicate keys are an error. `{` is reserved, so Pandoc or Quarto style `{python key=val}` can be given a meaning later without breaking existing documents.

**Heading IDs.** By default, GitHub-compatible slugs, with duplicates numbered. An explicit `{#custom-id}` heading attribute overrides the slug so that links survive rewording.

**Frontmatter.** YAML only, and only at byte 0. Each grammar owns a top-level key (`ensaio:`, `prova:`).

### Typed attributes and frontmatter

Attributes are stored as written: ordered `(key, raw string, span)` entries. Callers deserialize them into their own types through a serde `Deserializer` that interprets each raw string only when the target field's type asks for it, as `envy` and `serde_urlencoded` do. Nothing is converted to `serde_json::Value` first, so `version=1.10` stays `"1.10"` for a `String` field, and a `bool` field still rejects `skip=yes`.

```rust
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ShellAttrs { #[serde(default)] skip: bool, timeout: Option<u64> }

let attrs: ShellAttrs = fence.attrs().deserialize()?; // errors point at the offending key=value
```

Frontmatter offers `deserialize::<T>()`, which deserializes directly through serde-saphyr so errors keep the YAML line and column. It also offers `value()` for callers that want to explore an unknown document.

### Patterns and the walker

Each grammar declares the nodes it recognizes. The core walks the tree and dispatches to those handlers.

```rust
enum Methods { Shell(ShellFence), DependsOn(Vec<Dependency>), Produces(Vec<OutputDecl>) }

let grammar = Grammar::<Methods>::new()
    .fence("sh",   |f| shell(Shell::Sh, f))
    .fence("bash", |f| shell(Shell::Bash, f))
    .label("Depends on:", |a| Ok(Methods::DependsOn(a.list()?.map(dependency).collect()?)))
    .label("Produces:",   |a| Ok(Methods::Produces(a.list()?.map(output).collect()?)))
    .ignore(Pattern::any_fence())
    .strict();

for event in doc.walk(&grammar) {
    match event? {
        Event::Enter(section) => {}
        Event::Match { section, span, node } => {}
        Event::Exit(section) => {}
    }
}
```

The rules:

1. **Claim, then parse.** Each pattern has a key: the fence language, the label text, or a predicate over a code-span label. The key claims a node, and the pattern's handler then validates the node's shape. Once a node is claimed, a shape error is reported as an error and never falls through to prose. For example, `Depends on:` followed by a paragraph reports "expected a bullet list".
2. **Strict mode.** Every fence and every label-shaped paragraph must be claimed by some pattern, and `ignore(..)` counts as a claim. Prose is never subject to strict mode.
3. **No overlap by order.** Exact keys beat predicates and wildcards, and `ignore` has the lowest priority. Two exact patterns on the same key are rejected when the grammar is built. The order in which patterns are registered never changes behavior.
4. **Headings are scopes, not matches.** `.within(heading("Tasks"), ..)` turns patterns on for a subtree.
5. **Relations stay in the caller.** Cardinality and ordering rules, such as "exactly one console block per section", are checked by the grammar while it consumes the events. Matching never checks them.

`Enter` and `Exit` events give each grammar its section context (prova's file inheritance, ensaio-dag's job boundaries) without keeping its own heading stack.

### Diagnostics

`Diagnostic` owns its data: a primary span, a message and optional secondary labels, so it can outlive the document. Handlers return `Result<T, Diagnostic>`. The walk collects every error and keeps going after a failed match, so a strict run reports every unclaimed node at once. ensaio-core only produces diagnostics. Rendering them, as plain `file:line: message` or as annotated snippets, is up to the CLI and prova.

### Rewriter

`doc.rewriter()` collects span edits (`replace`, `remove`, `insert_after`), rejects edits that overlap, and applies them from the end of the text backwards. It guarantees three things:

- A fence it writes is wider than the longest run of backticks in its content.
- It keeps the line endings the file already uses (LF or CRLF).
- It normalizes the final newline of fence bodies, so repeated blessing produces no diff.

## ensaio-exec

The unit of execution is a step: one process group that runs a sequence of commands and stops at the first failure.

```rust
pub struct Step { commands: Vec<Cmd>, cwd: PathBuf, env: Env, stdin: Stdin, output: Output, timeout: Option<Duration> }
pub enum Cmd {
    Argv(Vec<OsString>),                               // run directly, no shell
    Script { interpreter: Interpreter, body: String }, // written to a file, run as `sh -eu FILE`
}
pub enum Stdin { Null, Inherit, Bytes(Vec<u8>) }
pub enum Output { Inherit, Capture, Log(PathBuf) }
```

- **Scripts are written to temp files**, not passed with `-c` or on stdin. stdin stays free for the script, argv size limits and quoting do not apply, and shell errors name a real file. Paths are passed as arguments to a supervising `/bin/sh` driver, so no document text is ever placed inside the driver. This is how scripts already run today.
- **The supervisor keeps the group alive.** A process group dies with its leader, so the driver shell leads the group and starts a fresh interpreter for each command.
- **`Argv` is run directly**, so the shell cannot change what prova is testing.
- **The runner accepts dependency edges.** `run(steps, edges)` takes the steps plus optional edges between them, so steps can later run in parallel without an API change. prova passes no edges, and ensaio-dag passes the edges of its `Plan`.
- **Signal forwarding is opt-in** at the `Runner` level. The `ens` CLI enables it. prova leaves it off, because it runs inside libtest's threads, and a library must not install process-wide handlers.
- **On timeout or interrupt**, the runner sends SIGTERM to the whole group, waits a grace period, then sends SIGKILL. Timeouts and interrupts share this one code path.
- Unix only.

### Interpreters

An interpreter is data, not code, as in `just`. Running a fence means writing its body to a file and running `<argv…> FILE`:

```rust
pub struct Interpreter { argv: Vec<OsString>, extension: Option<String> }
// sh     → ["sh", "-eu"]
// bash   → ["bash", "-euo", "pipefail"]
// python → ["python3"]
// uv     → ["uv", "run", "--script"], extension "py"
```

- The `extension` is for tools that only accept files with a particular extension (`deno run`, `go run`).
- A body that starts with `#!` is made executable and run directly, so the shebang chooses the interpreter.
- Compile-then-run languages need no new mechanism: they are two `Argv` commands in one step.
- ensaio-exec does not map fence languages to interpreters. Each grammar owns that table.
- There is no `Runner` trait. Persistent sessions that share state across fences, like a Jupyter kernel or a REPL, would be a separate execution mode added later and would not use `Step`.

The signal and process-cleanup tests in `crates/ensaio/tests` move with this code and become ensaio-exec's own test suite.

## Consumers

### ensaio-dag

ensaio-dag holds what `ensaio-core` contains today beyond parsing: the `Depends on:` and `Produces:` labels (with `For each:` reserved), `sh` and `bash` fences and `skip=true`, `ensaio.params` and `{PARAM}` substitution, `OutputPath`, `Runbook`, `Plan` and `Job`. Each job becomes one `Step` with one `Script` per fence.

ensaio-dag owns the table that maps fence languages to interpreters. `sh` and `bash` are built in, and the frontmatter can extend the table:

```yaml
ensaio:
  interpreters:
    python: [uv, run, --script]
    julia:  [julia, --project=.]
```

The frontmatter is therefore read before the grammar is built: `frontmatter → config → Grammar (one fence pattern per configured language) → walk`. Fences in languages that are not in the table stay ignored as documentation.

### prova

prova keeps the public API of knf's mdtest (`run_file(path, &Config)`) and its fixture format. It owns:

- the labels `` `stdout` ``, `` `stderr` `` and input-file paths
- the `$ … ` and `? N` console syntax (an optional `console exit=N` attribute is possible)
- inheritance and overriding of files from parent sections
- comparing output and producing diffs
- the format of blessed blocks
- `MDTEST_FILTER` and `MDTEST_UPDATE`, which keep their names so the workflow of knf and other users does not change

It runs strict with no ignores, so unlabelled fences are errors without any check of its own. Each test becomes one `Step` with a single `Argv`, a cleared environment, captured output, and a temp directory as its working directory.

## Migration

1. Build the document model and walker in ensaio-core, and reimplement methods parsing on top of them with no change in behavior. The planning tests and CLI tests guard this step.
2. Move the methods grammar and planning into ensaio-dag. Move process handling into ensaio-exec.
3. Port knf's mdtest into this workspace as prova. knf's existing fixtures must pass unchanged.
4. Convert the CLI integration tests to prova fixtures.

### Implementation notes

Where the code departs from the sketches above:

- `Cmd::Script` also carries a `name`, such as `fence at line 12`, which the driver prints when the script fails.
- `Runner::run(steps, edges, around, finished)` takes two callbacks. `around` runs on the step's thread and wraps the launch it is handed, so the CLI stages, verifies and restores declared outputs around each job. `finished` runs on the calling thread as each step ends, for live reporting. `Runner::execute(step)` runs a single step.
- `Env` is either `Inherit` (variables set over the runner's environment) or `Clear` (only the given variables).
- Not yet implemented: `Stdin::Bytes`, running a script that starts with `#!` directly, and `Grammar::within`. No consumer needs them yet, and running shebang scripts directly would change how existing `sh` fences behave.
- prova ignores plain-text labels, so `Note:` before a fence stays prose and the fence is still checked. An indented code block (four spaces) is prose, so prova cannot report it as an indented fence.
- The signal, stdin and process-cleanup tests stay in `crates/ensaio/tests`, because they drive the `ens` binary and check its exit codes and messages.

## Repository and publishing

All five crates live in this repository, at least until ensaio-core's API is stable:

- A breaking change to ensaio-core is caught by both consumers in the same `cargo test` and fixed in the same commit.
- The CLI's own tests use prova, so prova must build against the ensaio-core in this repository, not a published version.

ensaio-dag stays a separate crate even though only the CLI uses it, because the crate boundary stops it from reaching into ensaio-core internals. `cargo publish` requires path dependencies to be published, so publishing the CLI means publishing ensaio-dag, ensaio-core and ensaio-exec as well. prova is published for other projects such as knf. It moves to its own repository only if it gains users and a release cadence of its own.

## Naming

The project was renamed from roda to **ensaio** before the crate split, so every new crate starts with its final name. In Portuguese the word means a rehearsal, an essay, and a scientific trial or assay, which covers both a methods document and a test fixture. The binary is **`ens`**, the same split as ripgrep and `rg`:

| Before | After |
|---|---|
| `roda` (CLI crate and binary) | `ensaio` crate, with `[[bin]] name = "ens"` |
| `roda-core` | `ensaio-core` |
| `roda-exec` | `ensaio-exec` |
| `roda-dag` | `ensaio-dag` |
| `roda:` frontmatter key | `ensaio:` |
| `.roda/` state directory | `.ensaio/` |
| knf's `mdtest` harness | `prova` |

`ensaio` was free on crates.io as of 2026-12-03. The `ens` crate is taken, which does not matter because users install `ensaio`. No command or Homebrew formula is named `ens`, and nothing on a typical PATH starts with `ens`. One drawback: "ENS" also names the Ethereum Name Service, so people should find the tool by searching for "ensaio". `prova`, Portuguese for proof, test or exam, was also free on crates.io.

## Open questions

- Once knf depends on the published prova, ensaio-core and ensaio-exec need semver discipline before the CLI does.
- Whether to give `{…}` info strings a meaning, and TOML frontmatter.
