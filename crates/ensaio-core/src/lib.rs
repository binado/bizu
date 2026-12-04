//! Read Markdown into sections of fences, labels and lists, match them against a grammar, and
//! rewrite spans of the source. The core has no notion of dependencies, shells or tests: each
//! grammar decides what nodes mean.
mod attrs;
mod diagnostic;
mod document;
mod frontmatter;
mod rewrite;
mod slugger;
mod walk;

pub use attrs::{AttrError, Attrs};
pub use diagnostic::Diagnostic;
pub use document::{
    Annotated, Document, Fence, Heading, HeadingId, Inline, Item, Label, List, Node, Paragraph,
    Section, SectionId, Span,
};
pub use frontmatter::{Frontmatter, FrontmatterError};
pub use rewrite::{Overlap, Rewriter, fence};
pub use walk::{Event, Grammar, Pattern, Unclaimed, UnclaimedNode};
