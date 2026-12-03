use crate::error::{Error, ErrorKind};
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

/// The fragment that identifies a heading, without its leading `#`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HeadingId(String);

impl HeadingId {
    pub(crate) fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for HeadingId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shell {
    Sh,
    Bash,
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
    pub(crate) level: usize,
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

    pub fn line(&self) -> Line {
        self.line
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
