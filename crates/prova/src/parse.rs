//! The fixture format described in the crate README, read through an ensaio-core grammar.

use ensaio_core::{
    Annotated, Document, Event, Fence, Grammar, Node, Pattern, Span, Unclaimed, UnclaimedNode,
};
use std::fmt;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ParseError {
    pub line: usize,
    pub message: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InputFile {
    pub path: String,
    pub contents: String,
}

/// An expected-output fence, located by span so that it can be rewritten in place.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Expected {
    pub body: String,
    pub info: String,
    pub fence: Span,
    /// The label through the closing fence.
    pub block: Span,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Invocation {
    pub env: Vec<(String, String)>,
    pub args: Vec<String>,
    pub exit_code: i32,
}

/// One section with a console block.
#[derive(Debug, PartialEq, Eq)]
pub struct Test {
    pub(crate) name: String,
    pub(crate) parents: Vec<String>,
    pub(crate) title: String,
    pub(crate) line: usize,
    pub(crate) files: Vec<InputFile>,
    pub(crate) invocation: Invocation,
    pub(crate) console: Span,
    pub(crate) stdout: Option<Expected>,
    pub(crate) stderr: Option<Expected>,
}

impl Test {
    /// The file name and the heading path, joined by ` - `.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The headings from the outermost section down to this one.
    pub fn headings(&self) -> impl Iterator<Item = &str> {
        self.parents.iter().chain([&self.title]).map(String::as_str)
    }

    /// The 1-based line of the section's heading.
    pub fn line(&self) -> usize {
        self.line
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stream {
    Stdout,
    Stderr,
}

impl Stream {
    fn name(self) -> &'static str {
        match self {
            Self::Stdout => "stdout",
            Self::Stderr => "stderr",
        }
    }
}

enum Item {
    Console(Invocation),
    Output(Stream, Expected),
    File(InputFile),
}

/// A fault located by span until the whole document has been read.
struct Fault {
    span: Span,
    message: String,
}

fn fault(span: Span, message: impl Into<String>) -> Fault {
    Fault {
        span,
        message: message.into(),
    }
}

impl From<Unclaimed> for Fault {
    fn from(unclaimed: Unclaimed) -> Self {
        let message = match unclaimed.node {
            UnclaimedNode::Fence(_) => "unlabelled code block: put a `path`: label line before it",
            UnclaimedNode::Label(_) => "unexpected label",
        };
        fault(unclaimed.span, message)
    }
}

fn parse_console(body: &str, program: &str) -> Result<Invocation, String> {
    let mut rows = body.lines();
    let Some(command) = rows.next().and_then(|row| row.strip_prefix("$ ")) else {
        return Err("a console block must start with `$ `".into());
    };
    let exit_code = match rows.next() {
        None => 0,
        Some(row) => row
            .strip_prefix("? ")
            .and_then(|n| n.trim().parse().ok())
            .ok_or_else(|| format!("expected `? <exit code>`, found `{row}`"))?,
    };
    if rows.next().is_some() {
        return Err("a console block holds one `$ ` command and an optional `? N` line".into());
    }
    let tokens = shlex::split(command).ok_or("unbalanced quotes in command")?;
    let mut tokens = tokens.into_iter().peekable();
    let mut env = Vec::new();
    while let Some(token) = tokens.next_if(|t| is_assignment(t)) {
        let (name, value) = token.split_once('=').expect("checked by is_assignment");
        env.push((name.to_owned(), value.to_owned()));
    }
    if tokens.next().as_deref() != Some(program) {
        return Err(format!(
            "the command must be `[NAME=VALUE ...] {program} <args>`"
        ));
    }
    Ok(Invocation {
        env,
        args: tokens.collect(),
        exit_code,
    })
}

fn is_assignment(token: &str) -> bool {
    token.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty()
            && !name.starts_with(|c: char| c.is_ascii_digit())
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

fn validate_path(path: &str) -> Result<(), String> {
    let escapes = path
        .split('/')
        .any(|part| part.is_empty() || part == "." || part == "..");
    if escapes || path.contains('\\') {
        return Err(format!(
            "invalid input file path `{path}`: expected a relative path inside the fixture"
        ));
    }
    Ok(())
}

fn expected(annotated: &Annotated, name: &str) -> Result<Expected, Fault> {
    match annotated.target() {
        Some(Node::Fence(fence)) => Ok(Expected {
            body: fence.body().to_owned(),
            info: fence.info().to_owned(),
            fence: fence.span(),
            block: annotated.span(),
        }),
        _ => Err(fault(
            annotated.label_span(),
            format!("label `{name}` is not followed by a code block"),
        )),
    }
}

/// Fences must start at the margin and be closed. The Markdown parser accepts both.
fn fence_shape(doc: &Document, fence: &Fence) -> Option<Fault> {
    let span = fence.span();
    let line_start = doc.text()[..span.start()].rfind('\n').map_or(0, |i| i + 1);
    let source = doc.source(span);
    if line_start < span.start() || source.starts_with(char::is_whitespace) {
        return Some(fault(span, "code fences must not be indented"));
    }
    let ticks = source.bytes().take_while(|&b| b == b'`').count();
    let closed = source.lines().count() > 1
        && source.lines().last().is_some_and(|last| {
            let last = last.trim();
            last.len() >= ticks && last.bytes().all(|b| b == b'`')
        });
    (!closed).then(|| fault(span, "unterminated code fence"))
}

/// A heading as written, without its `#` marks.
fn title(doc: &Document, span: Span) -> String {
    doc.source(span)
        .trim()
        .trim_start_matches('#')
        .trim()
        .to_owned()
}

struct Open {
    title: String,
    line: usize,
    files: Vec<InputFile>,
    console: Option<(Invocation, Span)>,
    stdout: Option<Expected>,
    stderr: Option<Expected>,
}

fn finish(
    file_name: &str,
    ancestors: &[Open],
    section: Open,
    heading: Span,
) -> Result<Option<Test>, Fault> {
    let Open {
        title,
        line,
        files,
        console,
        stdout,
        stderr,
    } = section;
    let Some((invocation, console)) = console else {
        if stdout.is_some() || stderr.is_some() {
            return Err(fault(
                heading,
                format!("`{title}` has expected output but no console block"),
            ));
        }
        return Ok(None);
    };
    let mut inherited: Vec<InputFile> = Vec::new();
    for source in ancestors.iter().map(|s| &s.files).chain([&files]) {
        for file in source {
            inherited.retain(|f| f.path != file.path);
            inherited.push(file.clone());
        }
    }
    let parents: Vec<String> = ancestors.iter().map(|s| s.title.clone()).collect();
    let name = std::iter::once(file_name)
        .chain(parents.iter().map(String::as_str))
        .chain([title.as_str()])
        .collect::<Vec<_>>()
        .join(" - ");
    Ok(Some(Test {
        name,
        parents,
        title,
        line,
        files: inherited,
        invocation,
        console,
        stdout,
        stderr,
    }))
}

/// Reads a fixture file into runnable tests.
#[allow(clippy::too_many_lines)] // the section walk is one state machine; splitting it is a larger refactor
pub(crate) fn parse(file_name: &str, text: &str, program: &str) -> Result<Vec<Test>, ParseError> {
    let doc = Document::parse(text);
    let grammar = Grammar::<Item, Fault>::new()
        .fence("console", |fence| {
            if !fence.attrs().is_ok_and(|attrs| attrs.is_empty()) {
                return Err(fault(fence.span(), "a console block takes no attributes"));
            }
            parse_console(fence.body(), program)
                .map(Item::Console)
                .map_err(|message| fault(fence.span(), message))
        })
        .label("`stdout`:", |a| {
            expected(a, "stdout").map(|e| Item::Output(Stream::Stdout, e))
        })
        .label("`stderr`:", |a| {
            expected(a, "stderr").map(|e| Item::Output(Stream::Stderr, e))
        })
        .code_labels(
            |_| true,
            |path, a| {
                validate_path(path).map_err(|message| fault(a.label_span(), message))?;
                let contents = expected(a, path)?.body;
                Ok(Item::File(InputFile {
                    path: path.to_owned(),
                    contents,
                }))
            },
        )
        // Plain-text labels such as `Note:` are prose.
        .ignore(Pattern::any_label())
        .strict();

    let mut faults: Vec<Fault> = vec![];
    for node in doc.sections().flat_map(|(_, s)| s.nodes()) {
        let fence = match node {
            Node::Fence(fence) => fence,
            Node::Annotated(a) => match a.target() {
                Some(Node::Fence(fence)) => fence,
                _ => continue,
            },
            _ => continue,
        };
        faults.extend(fence_shape(&doc, fence));
    }

    let mut stack: Vec<Open> = vec![];
    let mut tests = vec![];
    for event in doc.walk(&grammar) {
        match event {
            Err(f) => faults.push(f),
            Ok(Event::Enter(id)) => {
                let Some(heading) = doc.section(id).heading() else {
                    continue;
                };
                if let Some(parent) = stack.last()
                    && parent.console.is_some()
                {
                    faults.push(fault(
                        heading.span(),
                        "a section with a console block cannot have subsections",
                    ));
                }
                stack.push(Open {
                    title: title(&doc, heading.span()),
                    line: doc.line(heading.span().start()),
                    files: vec![],
                    console: None,
                    stdout: None,
                    stderr: None,
                });
            }
            Ok(Event::Exit(id)) => {
                let Some(heading) = doc.section(id).heading() else {
                    continue;
                };
                let done = stack.pop().expect("headed sections exit in order");
                match finish(file_name, &stack, done, heading.span()) {
                    Ok(built) => tests.extend(built),
                    Err(f) => faults.push(f),
                }
            }
            Ok(Event::Match { span, node, .. }) => {
                let Some(section) = stack.last_mut() else {
                    let message = match node {
                        Item::Console(_) => "code block outside any section",
                        Item::Output(..) | Item::File(_) => "label outside any section",
                    };
                    faults.push(fault(span, message));
                    continue;
                };
                match node {
                    Item::Console(invocation) => {
                        if section.console.is_some() {
                            faults.push(fault(span, "a test has exactly one console block"));
                        } else {
                            section.console = Some((invocation, span));
                        }
                    }
                    Item::Output(stream, expected) => {
                        let slot = match stream {
                            Stream::Stdout => &mut section.stdout,
                            Stream::Stderr => &mut section.stderr,
                        };
                        if slot.is_some() {
                            faults
                                .push(fault(span, format!("duplicate `{}` block", stream.name())));
                        } else {
                            *slot = Some(expected);
                        }
                    }
                    Item::File(file) => {
                        if section.files.iter().any(|f| f.path == file.path) {
                            faults
                                .push(fault(span, format!("duplicate input file `{}`", file.path)));
                        } else {
                            section.files.push(file);
                        }
                    }
                }
            }
        }
    }
    faults.sort_by_key(|f| f.span.start());
    match faults.into_iter().next() {
        Some(f) => Err(ParseError {
            line: doc.line(f.span.start()),
            message: f.message,
        }),
        None => Ok(tests),
    }
}

#[cfg(test)]
mod tests {
    use super::parse;

    fn parse_err(text: &str) -> String {
        parse("t.md", text, "knf")
            .expect_err("should be rejected")
            .message
    }

    #[test]
    fn parses_files_command_and_expected_output() {
        let text = "# A\n\n## B\n\n`x/a.toml`:\n\n```toml\nk = 1\n```\n\n```console\n$ FOO='a b' knf x/a.toml -i\n? 1\n```\n\n`stderr`:\n\n```text\nboom\n```\n";
        let tests = parse("t.md", text, "knf").unwrap();
        assert_eq!(tests.len(), 1);
        let built = &tests[0];
        assert_eq!(built.name, "t.md - A - B");
        assert_eq!(built.line, 3);
        assert_eq!(built.files[0].path, "x/a.toml");
        assert_eq!(built.files[0].contents, "k = 1\n");
        assert_eq!(built.invocation.env, [("FOO".into(), "a b".into())]);
        assert_eq!(built.invocation.args, ["x/a.toml", "-i"]);
        assert_eq!(built.invocation.exit_code, 1);
        assert!(built.stdout.is_none());
        let stderr = built.stderr.as_ref().unwrap();
        assert_eq!(stderr.body, "boom\n");
        assert_eq!(&text[stderr.fence.range()], "```text\nboom\n```");
    }

    #[test]
    fn children_inherit_and_override_parent_files() {
        let text = "# G\n\n`a.toml`:\n\n```toml\nx = 1\n```\n\n`b.toml`:\n\n```toml\ny = 1\n```\n\n## T\n\n`b.toml`:\n\n```toml\ny = 2\n```\n\n```console\n$ knf a.toml b.toml\n```\n";
        let tests = parse("t.md", text, "knf").unwrap();
        assert_eq!(tests.len(), 1);
        let files: Vec<_> = tests[0]
            .files
            .iter()
            .map(|f| (f.path.as_str(), f.contents.as_str()))
            .collect();
        assert_eq!(files, [("a.toml", "x = 1\n"), ("b.toml", "y = 2\n")]);
    }

    #[test]
    fn rejects_indented_fence() {
        assert!(parse_err("# T\n\n  ```console\n  $ knf\n  ```\n").contains("indented"));
    }

    #[test]
    fn rejects_unterminated_fence() {
        assert!(parse_err("# T\n\n```console\n$ knf\n").contains("unterminated"));
    }

    #[test]
    fn rejects_two_console_blocks() {
        let text = "# T\n\n```console\n$ knf\n```\n\n```console\n$ knf\n```\n";
        assert!(parse_err(text).contains("exactly one console"));
    }

    #[test]
    fn rejects_unknown_labels() {
        assert!(parse_err("# T\n\n`a.toml`:\n\nprose\n").contains("not followed"));
        assert!(parse_err("# T\n\n`../a.toml`:\n\n```toml\n```\n").contains("invalid input file"));
        assert!(parse_err("# T\n\n```toml\na = 1\n```\n").contains("unlabelled"));
        assert!(parse_err("# T\n\nNote:\n\n```toml\na = 1\n```\n").contains("unlabelled"));
    }

    #[test]
    fn rejects_heading_inside_a_test_section() {
        let text = "# T\n\n```console\n$ knf\n```\n\n## Sub\n";
        assert!(parse_err(text).contains("subsections"));
    }

    #[test]
    fn rejects_output_without_a_console_block() {
        assert!(parse_err("# T\n\n`stdout`:\n\n```text\nx\n```\n").contains("no console"));
    }

    #[test]
    fn rejects_malformed_console_blocks() {
        assert!(parse_err("# T\n\n```console\nknf\n```\n").contains("start with"));
        assert!(parse_err("# T\n\n```console\n$ echo hi\n```\n").contains("must be"));
        assert!(parse_err("# T\n\n```console\n$ knf\n? x\n```\n").contains("exit code"));
        assert!(parse_err("# T\n\n```console\n$ knf 'a\n```\n").contains("quotes"));
    }

    #[test]
    fn headings_inside_fences_are_not_sections() {
        let text =
            "# T\n\n`a.toml`:\n\n```toml\n# not a heading\n```\n\n```console\n$ knf a.toml\n```\n";
        assert_eq!(parse("t.md", text, "knf").unwrap().len(), 1);
    }

    #[test]
    fn errors_report_the_first_line() {
        let error = parse("t.md", "intro\n\n```console\n$ knf\n```\n", "knf").unwrap_err();
        assert_eq!(error.to_string(), "line 3: code block outside any section");
    }
}
