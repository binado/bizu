//! The methods grammar: sections whose shell fences run in dependency order.
mod error;
mod plan;
mod runbook;

pub use ensaio_core::HeadingId;
pub use error::{Declaration, Error, ErrorKind};
pub use plan::{Job, JobIndex, OutputPath, Plan, plan};
pub use runbook::{Block, Line, Params, Runbook, Section, Shell};

use ensaio_core::{
    Annotated, AttrError, Document, Event, Fence, Frontmatter, Grammar, Inline, Node, Pattern, Span,
};
use runbook::{Dependency, OutputDecl, OutputTemplate};
use serde::Deserialize;
use std::collections::BTreeMap;

const FOR_EACH: &str = "For each:";

/// A fault in the document body, located by span until the whole walk is done.
struct Fault {
    span: Span,
    kind: ErrorKind,
}

impl ErrorKind {
    fn at(self, span: Span) -> Fault {
        Fault { span, kind: self }
    }
}

enum Decl {
    /// A shell fence, or `None` for one marked `skip=true`.
    Shell(Option<Block>),
    DependsOn(Vec<Dependency>),
    Produces(Vec<OutputDecl>),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ShellAttrs {
    #[serde(default)]
    skip: bool,
}

fn fence_option(error: AttrError) -> ErrorKind {
    match error {
        AttrError::Repeated(key) => ErrorKind::RepeatedFenceOption(key),
        AttrError::Unknown(key) => ErrorKind::UnknownFenceOption(key),
        AttrError::InvalidValue { key, value } => {
            ErrorKind::InvalidFenceOption(format!("{key}={value}"))
        }
        AttrError::Malformed(word) | AttrError::Custom(word) => ErrorKind::InvalidFenceOption(word),
    }
}

fn metadata(frontmatter: &Frontmatter) -> Result<Params, Error> {
    let line = Line(1);
    let doc = frontmatter
        .value()
        .map_err(|e| line.error(ErrorKind::Yaml(e.to_string())))?;
    let mut params = Params::new();
    for key in ["matrix", "loop"] {
        if doc.get(key).is_some() || doc.get("ensaio").and_then(|r| r.get(key)).is_some() {
            return Err(line.error(ErrorKind::Reserved(key)));
        }
    }
    let Some(ensaio) = doc.get("ensaio") else {
        return Ok(params);
    };
    let ensaio = ensaio
        .as_object()
        .ok_or_else(|| line.error(ErrorKind::ExpectedMapping("ensaio")))?;
    if let Some(values) = ensaio.get("params") {
        for (key, val) in values
            .as_object()
            .ok_or_else(|| line.error(ErrorKind::ExpectedMapping("params")))?
        {
            if key.is_empty()
                || !key.bytes().enumerate().all(|(i, b)| {
                    b == b'_' || b.is_ascii_alphabetic() || (i > 0 && b.is_ascii_digit())
                })
            {
                return Err(line.error(ErrorKind::InvalidParameterName(format!("{key:?}"))));
            }
            let val = val
                .as_str()
                .ok_or_else(|| line.error(ErrorKind::NonStringParameter(key.clone())))?;
            params.insert(key.clone(), val.to_owned());
        }
    }
    Ok(params)
}

/// The destination of a link that is the only content of its item.
fn sole_link(inlines: &[Inline], label: Declaration) -> Result<&str, ErrorKind> {
    match inlines {
        [Inline::Link { dest }] => Ok(dest),
        [Inline::Link { .. }, ..] => Err(ErrorKind::ExpectedOneLink),
        _ => Err(ErrorKind::InvalidItem(label)),
    }
}

fn dependency(inlines: &[Inline], line: Line) -> Result<Dependency, ErrorKind> {
    let target = sole_link(inlines, Declaration::DependsOn)?
        .strip_prefix('#')
        .filter(|s| !s.is_empty())
        .ok_or(ErrorKind::ExpectedHeadingLink)?;
    Ok(Dependency {
        target: HeadingId::new(target),
        line,
    })
}

fn output(inlines: &[Inline], line: Line) -> Result<OutputDecl, ErrorKind> {
    let path = match inlines {
        [Inline::Code(path)] => OutputTemplate::Template(path.clone()),
        _ => OutputTemplate::Literal(sole_link(inlines, Declaration::Produces)?.to_owned()),
    };
    Ok(OutputDecl { path, line })
}

/// Build one declaration from the inline content of each item of the list after a label.
fn items<T>(
    annotated: &Annotated,
    label: Declaration,
    line: &impl Fn(Span) -> Line,
    build: fn(&[Inline], Line) -> Result<T, ErrorKind>,
) -> Result<Vec<T>, Fault> {
    let list = match annotated.target() {
        Some(Node::List(list)) if !list.ordered() => list,
        _ => return Err(ErrorKind::ExpectedBulletList(label).at(annotated.label_span())),
    };
    list.items()
        .iter()
        .map(|item| {
            if item.has_extra_blocks() {
                return Err(ErrorKind::ExtraItemContent.at(item.span()));
            }
            build(item.inlines(), line(item.span())).map_err(|kind| kind.at(item.span()))
        })
        .collect()
}

/// Read top-level method sections. Non-shell fences and `skip=true` fences are documentation.
pub fn parse(text: &str) -> Result<Runbook, Error> {
    let doc = Document::parse(text);
    let line = |span: Span| Line(doc.line(span.start()));
    let params = doc.frontmatter().map(metadata).transpose()?;

    let shell = |shell: Shell| {
        move |fence: &Fence| -> Result<Decl, Fault> {
            let attrs = fence
                .attrs()
                .map_err(|e| fence_option(e).at(fence.span()))?;
            let ShellAttrs { skip } = attrs
                .deserialize()
                .map_err(|e| fence_option(e).at(fence.span()))?;
            Ok(Decl::Shell((!skip).then(|| Block {
                shell,
                script: fence.body().to_owned(),
                line: line(fence.span()),
            })))
        }
    };
    let grammar = Grammar::new()
        .fence("sh", shell(Shell::Sh))
        .fence("bash", shell(Shell::Bash))
        .label("Depends on:", |a| {
            items(a, Declaration::DependsOn, &line, dependency).map(Decl::DependsOn)
        })
        .label("Produces:", |a| {
            items(a, Declaration::Produces, &line, output).map(Decl::Produces)
        })
        .label(FOR_EACH, |a| {
            Err(ErrorKind::Reserved(FOR_EACH).at(a.label_span()))
        })
        .ignore(Pattern::any_fence());

    // A label line inside a longer paragraph is a mistake, not prose.
    let mut faults: Vec<Fault> = vec![];
    for node in doc.sections().flat_map(|(_, s)| s.nodes()) {
        let Node::Paragraph(paragraph) = node else {
            continue;
        };
        let found = doc
            .source(paragraph.span())
            .lines()
            .map(str::trim)
            .find_map(|l| match l {
                FOR_EACH => Some(None),
                l => [Declaration::DependsOn, Declaration::Produces]
                    .into_iter()
                    .find(|label| label.as_str() == l)
                    .map(Some),
            });
        match found {
            None => {}
            Some(None) => faults.push(ErrorKind::Reserved(FOR_EACH).at(paragraph.span())),
            Some(Some(label)) => {
                faults.push(ErrorKind::LabelNotStandalone(label).at(paragraph.span()))
            }
        }
    }

    let mut book = Runbook {
        params: params.unwrap_or_default(),
        sections: vec![],
    };
    let mut index = BTreeMap::new();
    for event in doc.walk(&grammar) {
        let (section, span, decl) = match event {
            Err(fault) => {
                faults.push(fault);
                continue;
            }
            Ok(Event::Enter(id)) => {
                let section = doc.section(id);
                if let Some(heading) = section.heading() {
                    index.insert(id, book.sections.len());
                    book.sections.push(Section {
                        id: heading.id().clone(),
                        title: heading.title().to_owned(),
                        description: match section.nodes().first() {
                            Some(Node::Paragraph(paragraph)) => Some(paragraph.text().to_owned()),
                            _ => None,
                        },
                        parent: section.parent().and_then(|p| index.get(&p).copied()),
                        line: line(heading.span()),
                        blocks: vec![],
                        dependencies: vec![],
                        outputs: vec![],
                    });
                }
                continue;
            }
            Ok(Event::Exit(_)) => continue,
            Ok(Event::Match {
                section,
                span,
                node,
            }) => (section, span, node),
        };
        let section = index.get(&section).map(|&i| &mut book.sections[i]);
        let fault = match (decl, section) {
            (Decl::Shell(None), _) => None,
            (Decl::Shell(Some(_)), None) => Some(ErrorKind::FenceWithoutHeading),
            (Decl::Shell(Some(block)), Some(section)) => {
                section.blocks.push(block);
                None
            }
            (Decl::DependsOn(_) | Decl::Produces(_), None) => {
                Some(ErrorKind::DeclarationWithoutHeading)
            }
            (Decl::DependsOn(deps), Some(section)) => {
                if section.dependencies.is_empty() {
                    section.dependencies = deps;
                    None
                } else {
                    Some(ErrorKind::RepeatedLabel(Declaration::DependsOn))
                }
            }
            (Decl::Produces(outputs), Some(section)) => {
                if section.outputs.is_empty() {
                    section.outputs = outputs;
                    None
                } else {
                    Some(ErrorKind::RepeatedLabel(Declaration::Produces))
                }
            }
        };
        faults.extend(fault.map(|kind| kind.at(span)));
    }
    // Report the first fault in the document, as a single pass would.
    faults.sort_by_key(|fault| fault.span.start());
    match faults.into_iter().next() {
        Some(fault) => Err(line(fault.span).error(fault.kind)),
        None => Ok(book),
    }
}
