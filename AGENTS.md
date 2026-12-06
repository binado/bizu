# AGENTS.md

This file provides guidance to AI Agents when working with code in this repository.

Ensaio reproduces results by running shell fences from a Markdown methods document in dependency order. It is Unix only. [README.md](README.md) defines the user-facing behavior, so update it when that behavior changes.

## Commands

Tasks are defined in `mise.toml`.

```sh
mise run ci            # fmt-check, clippy (-D warnings), test, build, docs (-D warnings)
mise run fmt           # apply formatting
mise run clippy
mise run test

cargo test --locked -p ensaio --test cli figure_plan_launches_no_shell   # one integration test
cargo test --locked -p ensaio-dag --test planning                        # one test file
MDTEST_UPDATE=1 cargo test --locked -p ensaio --test prova               # rewrite expected output in tests/prova/*.md
cargo run -p ensaio --bin ens -- plan 'crates/ensaio/tests/fixtures/paper/methods.md#figure-2'
```

`ens run` submits jobs to the vai daemon, which `ens` starts by re-launching itself (`vai_daemon::run_if_daemon_mode` at the top of `main`), and writes outputs and `.ensaio/` into the document's directory. Its tests serve a daemon in-process from `vai-daemon` (see `crates/ensaio/tests/common`). To try it on the example paper, first copy `methods.md` to a temporary directory.

## Guidelines

- Use conventional commits for commit messages.
- Don't enforce invariants or patterns with comments. Those should be manifested in the type design
