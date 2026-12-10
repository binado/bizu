//! Runs parsed tests against the configured binary and reports or rewrites expectations.

use crate::{
    Config,
    parse::{Expected, Test},
};
use ensaio_core::{Document, Span, fence};
use ensaio_exec::{Cmd, Env, Output, Runner, Status, Stdin, Step};
use similar::TextDiff;
use std::{ffi::OsString, fmt, path::Path, time::Duration};

/// How long one command may run before it fails its test.
const TIMEOUT: Duration = Duration::from_mins(1);

/// How the command under test ended.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Exit {
    Code(i32),
    /// Killed by a signal that the test process did not send.
    Signalled,
    /// The test process was itself interrupted.
    Interrupted,
    TimedOut,
}

impl fmt::Display for Exit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Code(code) => write!(f, "{code}"),
            Self::Signalled => f.write_str("a signal"),
            Self::Interrupted => f.write_str("an interrupt"),
            Self::TimedOut => write!(f, "a timeout after {TIMEOUT:?}"),
        }
    }
}

pub(crate) struct Outcome {
    pub stdout: String,
    pub stderr: String,
    pub exit: Exit,
}

pub(crate) fn execute(test: &Test, config: &Config) -> Outcome {
    let dir = tempfile::tempdir().expect("tempdir");
    // A home of its own keeps the command away from the user's state and configuration,
    // which programs still find through the password database when `HOME` is unset.
    let home = tempfile::tempdir().expect("tempdir");
    for file in &test.files {
        let full = dir.path().join(&file.path);
        std::fs::create_dir_all(full.parent().expect("has a parent")).expect("mkdir");
        std::fs::write(&full, &file.contents).expect("write input file");
    }
    let mut env: Vec<(OsString, OsString)> = std::env::var_os("PATH")
        .map(|path| ("PATH".into(), path))
        .into_iter()
        .chain([("HOME".into(), home.path().into())])
        .collect();
    env.extend(config.env.iter().map(|(k, v)| (k.into(), v.into())));
    env.extend(
        test.invocation
            .env
            .iter()
            .map(|(k, v)| (k.into(), v.into())),
    );
    let argv = std::iter::once(config.bin.as_os_str().to_owned())
        .chain(test.invocation.args.iter().map(OsString::from))
        .collect();
    let step = Step::new(dir.path())
        .command(Cmd::Argv(argv))
        .env(Env::Clear(env))
        .stdin(Stdin::Null)
        .output(Output::Capture)
        .timeout(TIMEOUT);
    let finished = Runner::new().execute(&step).expect("spawn binary");
    Outcome {
        stdout: String::from_utf8_lossy(&finished.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&finished.stderr).into_owned(),
        exit: match finished.status {
            Status::Exited(status) => status.code().map_or(Exit::Signalled, Exit::Code),
            Status::Interrupted => Exit::Interrupted,
            Status::TimedOut => Exit::TimedOut,
        },
    }
}

fn expected_text(expected: Option<&Expected>) -> &str {
    expected.map_or("", |e| e.body.as_str())
}

/// One human-readable failure per mismatching stream, each anchored at `file:line`.
pub(crate) fn mismatches(file: &str, test: &Test, outcome: &Outcome) -> Vec<String> {
    let mut failures = Vec::new();
    let mut fail = |what: &str, detail: String| {
        failures.push(format!(
            "{file}:{line}: {name}\n{what} mismatch:\n{detail}\nrerun with MDTEST_FILTER='{title}'",
            line = test.line,
            name = test.name,
            title = test.name.rsplit(" - ").next().unwrap_or(&test.name),
        ));
    };

    if outcome.exit != Exit::Code(test.invocation.exit_code) {
        fail(
            "exit code",
            format!(
                "expected {}, got {}\nstderr:\n{}",
                test.invocation.exit_code, outcome.exit, outcome.stderr
            ),
        );
    }
    for (what, expected, actual) in [
        (
            "stdout",
            expected_text(test.stdout.as_ref()),
            &outcome.stdout,
        ),
        (
            "stderr",
            expected_text(test.stderr.as_ref()),
            &outcome.stderr,
        ),
    ] {
        if expected != actual {
            let diff = TextDiff::from_lines(expected, actual.as_str());
            fail(
                what,
                diff.unified_diff().header("expected", "actual").to_string(),
            );
        }
    }
    failures
}

/// The offset just past the line on which a span ends.
fn line_end(text: &str, span: Span) -> usize {
    let rest = &text[span.end()..];
    span.end()
        + if rest.starts_with("\r\n") {
            2
        } else {
            usize::from(rest.starts_with('\n'))
        }
}

fn block(label: &str, body: &str) -> String {
    format!("\n`{label}`:\n\n{}\n", fence("text", body))
}

/// Rewrites `stdout`/`stderr` fences of `tests` to match `outcomes`, returning the new text.
pub(crate) fn blessed(text: &str, tests: &[(&Test, Outcome)]) -> String {
    let doc = Document::parse(text);
    let mut rewriter = doc.rewriter();
    let edit = |result: Result<(), ensaio_core::Overlap>| {
        result.expect("each test edits its own blocks");
    };
    for (test, outcome) in tests {
        let mut insertion = String::new();
        for (label, expected, actual) in [
            ("stdout", &test.stdout, &outcome.stdout),
            ("stderr", &test.stderr, &outcome.stderr),
        ] {
            match (expected, actual.is_empty()) {
                (None, true) => {}
                (None, false) => match &test.stdout {
                    Some(stdout) if insertion.is_empty() && label == "stderr" => {
                        let end = line_end(text, stdout.block);
                        edit(rewriter.insert_after(Span::new(end..end), block(label, actual)));
                    }
                    _ => insertion.push_str(&block(label, actual)),
                },
                (Some(e), true) => {
                    let start =
                        e.block.start() - usize::from(text[..e.block.start()].ends_with("\n\n"));
                    edit(rewriter.remove(Span::new(start..line_end(text, e.block))));
                }
                (Some(e), false) if e.body == *actual => {}
                (Some(e), false) => edit(rewriter.replace(e.fence, fence(&e.info, actual))),
            }
        }
        if !insertion.is_empty() {
            let end = line_end(text, test.console);
            edit(rewriter.insert_after(Span::new(end..end), insertion));
        }
    }
    rewriter.finish()
}

pub(crate) fn run_file(path: &Path, config: &Config) -> Result<(), Box<dyn std::error::Error>> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .expect("utf-8 name");
    let text = std::fs::read_to_string(path)?;
    let tests =
        crate::parse::parse(name, &text, config.program).map_err(|e| format!("{name}: {e}"))?;
    let filter = std::env::var("MDTEST_FILTER").ok();
    let selected: Vec<&Test> = tests
        .iter()
        .filter(|t| filter.as_deref().is_none_or(|f| t.name.contains(f)))
        .collect();

    if std::env::var_os("MDTEST_UPDATE").is_some() {
        let outcomes: Vec<(&Test, Outcome)> =
            selected.iter().map(|t| (*t, execute(t, config))).collect();
        let updated = blessed(&text, &outcomes);
        if updated != text {
            std::fs::write(path, updated)?;
        }
        return Ok(());
    }

    let mut failures = Vec::new();
    for test in selected {
        failures.extend(mismatches(name, test, &execute(test, config)));
    }
    if failures.is_empty() {
        return Ok(());
    }
    for failure in &failures {
        eprintln!("\n{failure}");
    }
    Err(format!("{name}: {} section(s) failed", failures.len()).into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse;

    fn outcome(stdout: &str, stderr: &str) -> Outcome {
        Outcome {
            stdout: stdout.into(),
            stderr: stderr.into(),
            exit: Exit::Code(0),
        }
    }

    fn bless(text: &str, outcomes: Vec<Outcome>) -> String {
        let tests = parse("t.md", text, "echo").unwrap();
        let pairs: Vec<_> = tests.iter().zip(outcomes).collect();
        blessed(text, &pairs)
    }

    #[test]
    fn commands_get_an_empty_home_of_their_own() {
        let text = "# A\n\n```console\n$ sh -c 'test -d \"$HOME\" && test -z \"$(ls -A \"$HOME\")\" && test \"$HOME\" != \"$PWD\"'\n```\n";
        let tests = parse("t.md", text, "sh").unwrap();
        let config = Config {
            program: "sh",
            bin: Path::new("/bin/sh"),
            env: &[],
        };
        let outcome = execute(&tests[0], &config);
        assert_eq!(outcome.exit, Exit::Code(0), "{}", outcome.stderr);
    }

    #[test]
    fn bless_inserts_replaces_and_removes_blocks() {
        let text = "# A\n\n```console\n$ echo\n```\n\n# B\n\n```console\n$ echo\n```\n\n`stdout`:\n\n```text\nold\n```\n\n`stderr`:\n\n```text\ngone\n```\n";
        assert_eq!(
            bless(text, vec![outcome("a\n", "e\n"), outcome("new\n", "")]),
            "# A\n\n```console\n$ echo\n```\n\n`stdout`:\n\n```text\na\n```\n\n`stderr`:\n\n```text\ne\n```\n\n# B\n\n```console\n$ echo\n```\n\n`stdout`:\n\n```text\nnew\n```\n",
        );
    }

    #[test]
    fn bless_adds_stderr_after_existing_stdout_and_is_stable() {
        let text = "# A\n\n```console\n$ echo\n```\n\n`stdout`:\n\n```text\nx\n```\n\nafter\n";
        let once = bless(text, vec![outcome("x\n", "e\n")]);
        assert_eq!(
            once,
            "# A\n\n```console\n$ echo\n```\n\n`stdout`:\n\n```text\nx\n```\n\n`stderr`:\n\n```text\ne\n```\n\nafter\n"
        );
        assert_eq!(bless(&once, vec![outcome("x\n", "e\n")]), once);
    }
}
