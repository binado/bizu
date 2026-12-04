use crate::HeadingId;
use crate::error::{Error, ErrorKind};
use ensaio_exec::Interpreter;
use std::{collections::BTreeMap, fmt};

pub type Params = BTreeMap<String, String>;

/// A one-based line in the methods document.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Line(pub(crate) usize);

impl Line {
    pub fn number(self) -> usize {
        self.0
    }

    pub(crate) fn error(self, kind: ErrorKind) -> Error {
        Error::Document { line: self, kind }
    }
}

impl fmt::Display for Line {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}", self.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shell {
    Sh,
    Bash,
}

impl Shell {
    /// Both shells stop at the first failing command or unset variable. Bash also fails a
    /// pipeline when any command in it fails.
    pub fn interpreter(self) -> Interpreter {
        match self {
            Self::Sh => Interpreter::new(["sh", "-eu"]),
            Self::Bash => Interpreter::new(["bash", "-euo", "pipefail"]),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Block {
    pub shell: Shell,
    pub script: String,
    pub line: Line,
}

#[derive(Debug)]
pub(crate) struct Dependency {
    pub target: HeadingId,
    pub line: Line,
}

#[derive(Debug)]
pub(crate) enum OutputTemplate {
    /// A link destination, used verbatim.
    Literal(String),
    /// A code span that may contain `{PARAM}` placeholders.
    Template(String),
}

#[derive(Debug)]
pub(crate) struct OutputDecl {
    pub path: OutputTemplate,
    pub line: Line,
}

#[derive(Debug)]
pub struct Section {
    pub(crate) id: HeadingId,
    pub(crate) title: String,
    pub(crate) description: Option<String>,
    /// Index of an earlier section in the same runbook.
    pub(crate) parent: Option<usize>,
    pub(crate) line: Line,
    pub(crate) blocks: Vec<Block>,
    pub(crate) dependencies: Vec<Dependency>,
    pub(crate) outputs: Vec<OutputDecl>,
}

impl Section {
    pub fn id(&self) -> &HeadingId {
        &self.id
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    /// The plain text of the paragraph that directly follows the heading, if there is one.
    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }

    pub fn line(&self) -> Line {
        self.line
    }

    /// Headings this section declares with `Depends on:`, in document order.
    pub fn dependencies(&self) -> impl Iterator<Item = &HeadingId> {
        self.dependencies.iter().map(|d| &d.target)
    }
}

/// A parsed methods document. Only [`parse`](crate::parse) builds one.
#[derive(Debug)]
pub struct Runbook {
    pub(crate) params: Params,
    pub(crate) sections: Vec<Section>,
}

impl Runbook {
    /// Sections in document order.
    pub fn sections(&self) -> &[Section] {
        &self.sections
    }
}
