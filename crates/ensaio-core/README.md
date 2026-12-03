# ensaio-core

Reads Markdown into sections of fences, labels and lists, matches them against a grammar, and rewrites spans of the source.

## Installation

Not published. Depend on it by path from within the workspace.

```toml
ensaio-core = { path = "crates/ensaio-core" }
```

## Features

- Parses a document into a tree of sections with GitHub-style heading IDs, including `{#custom-id}` overrides.
- Reads YAML frontmatter, where each grammar owns one top-level key.
- Parses fence info strings of the form `lang key=value key="quoted value"`.
- Walks a document with a `Grammar` that claims labelled lists and fences, and reports unclaimed nodes as diagnostics.
- Rewrites spans of the source, such as replacing a fence body, and rejects overlapping edits.
- Has no notion of dependencies, shells or tests. Grammars such as `ensaio-dag` and `prova` decide what nodes mean.

See the rustdoc (`cargo doc -p ensaio-core --open`) for the API and the [workspace README](../../README.md) for the document syntax.
