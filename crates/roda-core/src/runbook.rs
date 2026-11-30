use std::{collections::BTreeMap, fmt, ops::Range};

pub type Params = BTreeMap<String, String>;

#[derive(Clone, Debug)]
pub struct Span {
    pub bytes: Range<usize>,
    pub line: usize,
}

#[derive(Debug, thiserror::Error)]
#[error("line {}: {message}", span.line)]
pub struct Error {
    pub span: Span,
    pub message: String,
}

impl Span {
    pub(crate) fn error(&self, message: impl Into<String>) -> Error {
        Error {
            span: self.clone(),
            message: message.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct JobId(pub String);

impl fmt::Display for JobId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Shell {
    Sh,
    Bash,
}

#[derive(Clone, Debug)]
pub struct Block {
    pub shell: Shell,
    pub script: String,
    pub span: Span,
}

#[derive(Debug)]
pub struct Declaration {
    pub value: String,
    pub template: bool,
    pub span: Span,
}

#[derive(Debug)]
pub struct Section {
    pub id: JobId,
    pub title: String,
    pub level: usize,
    pub parent: Option<usize>,
    pub span: Span,
    pub blocks: Vec<Block>,
    pub dependencies: Vec<Declaration>,
    pub outputs: Vec<Declaration>,
}

#[derive(Default, Debug)]
pub struct Runbook {
    pub params: Params,
    pub sections: Vec<Section>,
}
