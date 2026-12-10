# pytest-prova

A pytest plugin that runs [prova](https://github.com/binado/ensaio/tree/main/crates/prova) fixtures: command-line tests written as Markdown. Each section with a `console` block becomes one pytest item, which runs the command in a fresh temporary directory and compares its stdout, stderr and exit code with the fixture. The fixture format is described in the prova README.

## Installation

```sh
pip install pytest-prova
```

The wheel contains the Rust parser and runner, so no Rust toolchain is needed. prova runs on Unix only.

## Configuration

Name the fixtures and the program they test in your pytest configuration.

```toml
[tool.pytest.ini_options]
prova_files = ["tests/prova/*.md"]
prova_program = "mycli"
```

- `prova_files` lists glob patterns matched from the right of each collected path. Markdown files that match none are not collected.
- `prova_program` is the name that console lines must run, as in `$ mycli --help`.
- `prova_bin` is the executable to run instead, relative to the rootdir. By default prova runs `prova_program` from `PATH`.
- `prova_env` lists `NAME=VALUE` variables set for every command, before the ones a console line declares.

## Usage

```sh
pytest                          # run every section
pytest -k 'Listing'             # select sections by heading
pytest --prova-update           # rewrite expected stdout and stderr to match; review the diff
```

Items are named after their heading path, such as `tests/prova/cli.md::Help - Version`, and failures show a diff for each mismatching stream.
