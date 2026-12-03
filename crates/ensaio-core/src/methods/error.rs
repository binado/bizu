use super::runbook::{HeadingId, Line};
use std::fmt;

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// A fault in the methods document.
    #[error("{line}: {kind}")]
    Document { line: Line, kind: ErrorKind },
    /// An override names a parameter that the document does not declare.
    #[error("unknown parameter {0}")]
    UnknownOverride(String),
    /// The requested target names a heading that the document does not contain.
    #[error("unknown heading #{0}")]
    UnknownTarget(String),
}

/// A paragraph that introduces a declaration list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Declaration {
    DependsOn,
    Produces,
}

impl Declaration {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::DependsOn => "Depends on:",
            Self::Produces => "Produces:",
        }
    }
}

impl fmt::Display for Declaration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ErrorKind {
    #[error("{0}")]
    Yaml(String),
    #[error("{0} is reserved for v2")]
    Reserved(&'static str),
    #[error("{0} must be a mapping")]
    ExpectedMapping(&'static str),
    #[error("invalid environment parameter {0}")]
    InvalidParameterName(String),
    #[error("{0} requires a YAML string")]
    NonStringParameter(String),
    #[error("invalid fence option {0}")]
    InvalidFenceOption(String),
    #[error("unknown fence option {0}")]
    UnknownFenceOption(String),
    #[error("repeated fence option {0}")]
    RepeatedFenceOption(String),
    #[error("run fence needs a heading")]
    FenceWithoutHeading,
    #[error("declaration needs a heading")]
    DeclarationWithoutHeading,
    #[error("{0} must be a standalone paragraph")]
    LabelNotStandalone(Declaration),
    #[error("{0} requires a bullet list")]
    ExpectedBulletList(Declaration),
    #[error("repeated {0}")]
    RepeatedLabel(Declaration),
    #[error("invalid {0} item")]
    InvalidItem(Declaration),
    #[error("extra content in declaration item")]
    ExtraItemContent,
    #[error("expected one link per item")]
    ExpectedOneLink,
    #[error("expected a same-document heading link")]
    ExpectedHeadingLink,
    #[error("unknown heading #{0}")]
    UnknownHeading(HeadingId),
    #[error("heading #{0} is not selectable")]
    NotSelectable(HeadingId),
    #[error("dependency cycle through #{0}")]
    Cycle(HeadingId),
    #[error("dependency on enclosing group")]
    EnclosingGroup,
    #[error("run fence mixed with runnable descendants")]
    MixedRunFence,
    #[error("structural group cannot declare dependencies")]
    GroupWithDependencies,
    #[error("Produces: requires a run fence")]
    OutputWithoutFence,
    #[error("unclosed parameter placeholder")]
    UnclosedPlaceholder,
    #[error("unknown parameter {0}")]
    UnknownParameter(String),
    #[error("output outside document directory: {0}")]
    OutputOutsideDirectory(String),
    #[error("expected a document-relative output file: {0}")]
    InvalidOutput(String),
    #[error("output {path} conflicts with {other} already declared by #{owner}")]
    OutputConflict {
        path: String,
        other: String,
        owner: HeadingId,
    },
}
