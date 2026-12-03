//! Read Markdown into sections of fences, labels and lists, match them against a grammar, and
//! rewrite spans of the source. The [`methods`] grammar resolves the dependency graph of a
//! methods document.
mod attrs;
mod diagnostic;
mod document;
mod frontmatter;
pub mod methods;
mod rewrite;
mod slugger;
mod walk;

pub use attrs::{AttrError, Attrs};
pub use diagnostic::Diagnostic;
pub use document::{
    Annotated, Document, Fence, Heading, HeadingId, Inline, Item, Label, List, Node, Section,
    SectionId, Span,
};
pub use frontmatter::{Frontmatter, FrontmatterError};
pub use rewrite::{Overlap, Rewriter, fence};
pub use walk::{Event, Grammar, Pattern, Unclaimed, UnclaimedNode};

pub use methods::{
    Block, Declaration, Error, ErrorKind, Job, JobIndex, Line, OutputPath, Params, Plan, Runbook,
    Shell, parse, plan,
};
