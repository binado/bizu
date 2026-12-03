use crate::document::Span;
use pulldown_cmark::{Event, MetadataBlockKind, Options, Parser, Tag};
use serde::de::DeserializeOwned;

/// The YAML block between `---` lines at byte 0 of a document.
#[derive(Debug)]
pub struct Frontmatter {
    yaml: String,
    span: Span,
}

/// A YAML error, on one line and without a source snippet.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct FrontmatterError(String);

fn options() -> serde_saphyr::Options {
    serde_saphyr::options! { strict_booleans: true }
}

impl Frontmatter {
    pub fn yaml(&self) -> &str {
        &self.yaml
    }

    /// From the opening `---` through the closing one.
    pub fn span(&self) -> Span {
        self.span
    }

    pub fn deserialize<T: DeserializeOwned>(&self) -> Result<T, FrontmatterError> {
        serde_saphyr::from_str_with_options(&self.yaml, options())
            .map_err(|e| FrontmatterError(e.without_snippet().to_string()))
    }

    /// The whole block, for callers that explore a document they do not know.
    pub fn value(&self) -> Result<serde_json::Value, FrontmatterError> {
        self.deserialize()
    }
}

/// The frontmatter and the offset where the body starts. Only an opening `---` at byte 0 counts.
/// Apply the option to this pass alone, because it also matches blocks later in a document.
pub(crate) fn split(text: &str) -> Option<(Frontmatter, usize)> {
    let mut events =
        Parser::new_ext(text, Options::ENABLE_YAML_STYLE_METADATA_BLOCKS).into_offset_iter();
    let (Event::Start(Tag::MetadataBlock(MetadataBlockKind::YamlStyle)), range) = events.next()?
    else {
        return None;
    };
    if range.start != 0 {
        return None;
    }
    let yaml = events
        .map_while(|(event, _)| match event {
            Event::Text(t) => Some(t.into_string()),
            _ => None,
        })
        .collect();
    Some((
        Frontmatter {
            yaml,
            span: Span::new(range.clone()),
        },
        range.end,
    ))
}
