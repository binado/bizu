# pytest-bizu

A pytest plugin that runs [bizu-test](https://github.com/binado/ensaio/tree/main/crates/bizu-test) fixtures: command-line tests written as Markdown. Each section with a `console` block becomes one pytest item, which runs the command in a fresh temporary directory and compares its stdout, stderr and exit code with the fixture. The fixture format is described in the bizu-test README.

## Installation

```sh
pip install pytest-bizu
```

The wheel contains the Rust parser and runner, so no Rust toolchain is needed. bizu-test runs on Unix only.

## Configuration

Name the fixtures and the program they test in your pytest configuration.

```toml
[tool.pytest.ini_options]
bizu_files = ["tests/mdtest/*.md"]
bizu_program = "mycli"
```

- `bizu_files` lists glob patterns matched from the right of each collected path. Markdown files that match none are not collected.
- `bizu_program` is the name that console lines must run, as in `$ mycli --help`.
- `bizu_bin` is the executable to run instead, relative to the rootdir. By default bizu-test runs `bizu_program` from `PATH`.
- `bizu_env` lists `NAME=VALUE` variables set for every command, before the ones a console line declares.

## Usage

```sh
pytest                          # run every section
pytest -k 'Listing'             # select sections by heading
pytest --bizu-update           # rewrite expected stdout and stderr to match; review the diff
```

Items are named after their heading path, such as `tests/mdtest/cli.md::Help - Version`, and failures show a diff for each mismatching stream.
