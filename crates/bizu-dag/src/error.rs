use crate::{HeadingId, runbook::Line};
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
    /// A job's config layers and overrides do not merge, interpolate or convert.
    #[error("config of #{id}")]
    Config {
        id: HeadingId,
        source: crate::config::ConfigError,
    },
}

/// A paragraph that introduces a declaration list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Declaration {
    DependsOn,
    Config,
}

impl Declaration {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::DependsOn => "Depends on:",
            Self::Config => "Config:",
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
    #[error("bizu: {0}")]
    Settings(String),
    #[error("{0} must be a mapping")]
    ExpectedMapping(&'static str),
    #[error("invalid environment parameter {0}")]
    InvalidParameterName(String),
    #[error("{0} requires a YAML string")]
    NonStringParameter(String),
    #[error("cannot redefine the built-in {0} interpreter")]
    BuiltinInterpreter(String),
    #[error("invalid interpreter language {0}")]
    InvalidLanguage(String),
    #[error("interpreter for {0} needs a program")]
    EmptyInterpreter(String),
    #[error("invalid script extension {0}")]
    InvalidExtension(String),
    #[error("invalid required command {0}")]
    InvalidRequirement(String),
    #[error("invalid fence option {0}")]
    InvalidFenceOption(String),
    #[error("unknown fence option {0}")]
    UnknownFenceOption(String),
    #[error("unknown interpreter {0}")]
    UnknownInterpreter(String),
    #[error("repeated fence option {0}")]
    RepeatedFenceOption(String),
    #[error("run fence needs a heading")]
    FenceWithoutHeading,
    #[error("declaration needs a heading")]
    DeclarationWithoutHeading,
    #[error("{0} must be a standalone paragraph")]
    LabelNotStandalone(Declaration),
    #[error("Config: requires a toml or json fence")]
    ExpectedConfigFence,
    #[error("invalid config: {0}")]
    InvalidConfig(String),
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
    #[error("unknown root heading #{0}")]
    UnknownRoot(HeadingId),
    #[error("dependency on #{0} outside the root heading")]
    OutsideRoot(HeadingId),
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
}
