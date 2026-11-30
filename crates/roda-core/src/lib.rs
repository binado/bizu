//! Parse executable Markdown and resolve its explicit dependency graph.
mod error;
mod markdown;
mod plan;
mod runbook;
mod slugger;

pub use error::{Error, ErrorKind, Label};
pub use markdown::parse;
pub use plan::{Job, JobIndex, OutputPath, Plan, plan};
pub use runbook::{Block, HeadingId, Line, Params, Runbook, Section, Shell};
