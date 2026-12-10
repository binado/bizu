use crate::{document::Span, walk::Unclaimed};
use std::fmt;

/// A message about a span of a document. It owns its data, so it outlives the document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    span: Span,
    message: String,
    labels: Vec<(Span, String)>,
}

impl Diagnostic {
    pub fn new(span: Span, message: impl Into<String>) -> Self {
        Self {
            span,
            message: message.into(),
            labels: vec![],
        }
    }

    /// Point at a related span, such as an earlier declaration that conflicts.
    #[must_use]
    pub fn with_label(mut self, span: Span, message: impl Into<String>) -> Self {
        self.labels.push((span, message.into()));
        self
    }

    pub fn span(&self) -> Span {
        self.span
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn labels(&self) -> &[(Span, String)] {
        &self.labels
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Diagnostic {}

impl From<Unclaimed> for Diagnostic {
    fn from(unclaimed: Unclaimed) -> Self {
        Self::new(unclaimed.span, unclaimed.to_string())
    }
}
