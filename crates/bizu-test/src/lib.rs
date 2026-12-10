//! Markdown fixture harness: each section of a `.md` file is a command-line test.
//! See the crate README for the format.

mod harness;
mod parse;
mod run;

pub use parse::Test;
use std::path::{Path, PathBuf};

/// The binary under test.
#[derive(Clone, Copy)]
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

/// Runs each section of each `.md` file in `root` as its own libtest trial, then exits.
/// Call it from the `main` of a `harness = false` test target. With `MDTEST_UPDATE` set, each
/// selected trial rewrites its section's expected output instead of checking it.
///
/// Subdirectories are not searched, so the file name, which starts each trial's name, is
/// unique.
///
/// # Panics
///
/// If `root` cannot be read. A fixture that does not parse fails its own trial instead.
pub fn main(root: impl AsRef<Path>, config: Config<'static>) -> ! {
    let root = root.as_ref();
    let args = libtest_mimic::Arguments::from_args();
    let update = std::env::var_os("MDTEST_UPDATE").is_some();
    let mut paths: Vec<PathBuf> = std::fs::read_dir(root)
        .unwrap_or_else(|e| panic!("cannot read fixture directory {}: {e}", root.display()))
        .map(|entry| entry.expect("directory entry").path())
        .filter(|path| path.is_file() && path.extension().is_some_and(|ext| ext == "md"))
        .collect();
    paths.sort();
    let trials = paths
        .into_iter()
        .flat_map(|path| harness::trials(path, config, update))
        .collect();
    libtest_mimic::run(&args, trials).exit()
}
