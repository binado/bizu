//! Markdown fixture harness: each section of a `.md` file is a command-line test.
//! See the crate README for the format.

mod parse;
mod run;

pub use parse::Test;
use std::path::Path;

/// The binary under test.
pub struct Config<'a> {
    /// Name expected after `$ ` in console blocks, e.g. `knf`.
    pub program: &'a str,
    /// Executable actually run.
    pub bin: &'a Path,
    /// Variables set for every command, before the ones a console line declares.
    pub env: &'a [(&'a str, &'a str)],
}

/// A parsed fixture file, for harnesses that drive its tests one by one.
pub struct Fixture {
    name: String,
    text: String,
    tests: Vec<Test>,
}

impl Fixture {
    /// Reads the fixture at `path`, whose console lines must run `program`.
    pub fn read(path: &Path, program: &str) -> Result<Self, Box<dyn std::error::Error>> {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| format!("{}: not a UTF-8 file name", path.display()))?
            .to_owned();
        let text = std::fs::read_to_string(path)?;
        let tests = parse::parse(&name, &text, program).map_err(|e| format!("{name}: {e}"))?;
        Ok(Self { name, text, tests })
    }

    pub fn tests(&self) -> &[Test] {
        &self.tests
    }

    /// Runs `test` and returns one message per mismatching stream or exit code.
    pub fn check(&self, test: &Test, config: &Config) -> Vec<String> {
        run::mismatches(&self.name, test, &run::execute(test, config))
    }

    /// Runs `tests` and returns the fixture text with their expected output rewritten to match.
    pub fn bless<'a>(&self, tests: impl IntoIterator<Item = &'a Test>, config: &Config) -> String {
        let outcomes: Vec<_> = tests
            .into_iter()
            .map(|t| (t, run::execute(t, config)))
            .collect();
        run::blessed(&self.text, &outcomes)
    }
}

/// Runs every selected section of the fixture at `path`, or rewrites its expected output
/// when `MDTEST_UPDATE` is set.
pub fn run_file(path: &Path, config: &Config) -> Result<(), Box<dyn std::error::Error>> {
    run::run_file(path, config)
}
