---
ensaio:
  requires: [cargo]
---

# Tasks

This file mirrors `mise.toml` for dogfooding. `mise run ci` stays canonical.

## fmt

Applies formatting.

```sh
cargo fmt --all
```

## fmt-check

Checks formatting without changing files.

```sh
cargo fmt --all -- --check
```

## clippy

Runs Clippy with warnings denied.

```sh
cargo clippy --locked --workspace --all-targets -- -D warnings
```

## test

Runs the test suite.

```sh
cargo test --locked --workspace
```

## build

Builds the workspace.

```sh
cargo build --locked --workspace
```

## docs

Builds docs with warnings denied.

```sh
RUSTDOCFLAGS="-D warnings" cargo doc --locked --workspace --no-deps
```

## ci

Runs the full check suite.

Depends on:

- [fmt-check](#fmt-check)
- [clippy](#clippy)
- [test](#test)
- [build](#build)
- [docs](#docs)
