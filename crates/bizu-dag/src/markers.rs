//! How a document spells each semantic role, set under `bizu.markers`.
use crate::{RESERVED, error::ErrorKind};
use bizu_core::{Document, Node};
use serde::Deserialize;
use std::fmt;

/// How a document spells one role: a label paragraph such as `Depends on:`, or a subheading
/// whose content belongs to the section above it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Marker {
    Label(String),
    Heading(String),
}

impl Marker {
    /// The label text, when the role is spelled as a label.
    pub(crate) fn label(&self) -> Option<&str> {
        match self {
            Self::Label(label) => Some(label),
            Self::Heading(_) => None,
        }
    }

    /// Whether a heading with this title spells the role.
    pub(crate) fn is_heading(&self, title: &str) -> bool {
        matches!(self, Self::Heading(t) if t == title)
    }
}

impl fmt::Display for Marker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Label(label) => f.write_str(label),
            Self::Heading(title) => write!(f, "{title} heading"),
        }
    }
}

/// The marker of every role, defaults filled in.
pub(crate) struct Markers {
    pub depends: Marker,
    pub config: Marker,
}

/// The `bizu.markers` frontmatter key.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(crate) struct MarkerSettings {
    depends: Option<Marker>,
    config: Option<Marker>,
}

impl MarkerSettings {
    pub(crate) fn resolve(self) -> Result<Markers, ErrorKind> {
        let markers = Markers {
            depends: self
                .depends
                .unwrap_or_else(|| Marker::Label("Depends on:".to_owned())),
            config: self
                .config
                .unwrap_or_else(|| Marker::Label("Config:".to_owned())),
        };
        for marker in [&markers.depends, &markers.config] {
            let valid = match marker {
                Marker::Label(label) => is_label(label) && !RESERVED.contains(&label.as_str()),
                Marker::Heading(title) => !title.trim().is_empty() && title.trim() == title,
            };
            if !valid {
                return Err(ErrorKind::InvalidMarker(marker.clone()));
            }
        }
        if markers.depends == markers.config {
            return Err(ErrorKind::InvalidMarker(markers.config));
        }
        Ok(markers)
    }
}

/// Whether a document can spell `label` as a label paragraph.
fn is_label(label: &str) -> bool {
    let doc = Document::parse(label);
    let nodes: Vec<_> = doc.sections().flat_map(|(_, s)| s.nodes()).collect();
    matches!(nodes.as_slice(), [Node::Annotated(a)] if a.label().to_string() == label)
}
