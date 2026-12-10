use crate::HeadingId;
use crate::config::Layer;
use crate::error::{Error, ErrorKind};
use bizu_exec::Interpreter;
use std::{collections::BTreeMap, fmt, num::NonZeroU32};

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

/// The language of a fence that runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Language {
    Shell(Shell),
    /// A language declared under `bizu.interpreters`. Consecutive fences of one such language
    /// in a section run as one script.
    Declared {
        name: String,
        interpreter: Interpreter,
    },
}

impl Language {
    pub fn interpreter(&self) -> Interpreter {
        match self {
            Self::Shell(shell) => shell.interpreter(),
            Self::Declared { interpreter, .. } => interpreter.clone(),
        }
    }
}

/// One or more fences that run as one script.
#[derive(Clone, Debug)]
pub struct Block {
    pub language: Language,
    /// CPUs the fences ask vai to reserve.
    pub cpus: NonZeroU32,
    pub script: String,
    /// The opening line of the first fence.
    pub line: Line,
    /// The opening line of the last fence.
    pub last: Line,
    /// Never joined to the block before it.
    pub fresh: bool,
}

impl Block {
    /// Append `next` when both are fences of the same declared language. Blank lines keep each
    /// fence's lines as far after the first fence as they are in the document, so line `n` of the
    /// script is document line `line + n`.
    pub(crate) fn join(&mut self, next: &Self) -> bool {
        if next.fresh
            || !matches!(self.language, Language::Declared { .. })
            || self.language != next.language
        {
            return false;
        }
        if !self.script.is_empty() && !self.script.ends_with('\n') {
            self.script.push('\n');
        }
        let written = self.script.lines().count();
        let gap = (next.line.0 - self.line.0).saturating_sub(written);
        self.script.extend(std::iter::repeat_n('\n', gap));
        self.script.push_str(&next.script);
        self.cpus = self.cpus.max(next.cpus);
        self.last = next.last;
        true
    }

    /// How a failure names the block, such as `fence at line 12`.
    pub fn name(&self) -> String {
        if self.last == self.line {
            format!("fence at {}", self.line)
        } else {
            format!("fences at {} to {}", self.line, self.last.0)
        }
    }
}

#[derive(Debug)]
pub(crate) struct Dependency {
    pub target: HeadingId,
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
    pub(crate) config: Option<Layer>,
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

    /// The parent heading's index in [`Runbook::sections`].
    pub fn parent_index(&self) -> Option<usize> {
        self.parent
    }

    /// The section's own `Config:` fence, without the layers of its ancestors.
    pub fn config(&self) -> Option<&Layer> {
        self.config.as_ref()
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
    pub(crate) requires: Vec<String>,
    pub(crate) sections: Vec<Section>,
}

impl Runbook {
    /// Sections in document order.
    pub fn sections(&self) -> &[Section] {
        &self.sections
    }
}
