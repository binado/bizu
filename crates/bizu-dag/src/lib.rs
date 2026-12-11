//! The methods grammar: sections whose shell fences run in dependency order.
mod config;
mod error;
mod markers;
mod plan;
mod runbook;

pub use bizu_core::HeadingId;
pub use config::{Format, Layer, Override, Resolved};
pub use error::{Error, ErrorKind};
pub use markers::Marker;
pub use plan::{Job, JobIndex, Plan, plan};
pub use runbook::{Block, Language, Line, Params, Runbook, Section, Shell};

use bizu_core::{
    AttrError, Document, Event, Fence, Frontmatter, Grammar, Inline, Node, Pattern, SectionId, Span,
};
use bizu_exec::Interpreter;
use markers::{MarkerSettings, Markers};
use runbook::Dependency;
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroU32,
};

/// Labels kept for later versions of the grammar.
pub(crate) const RESERVED: [&str; 2] = ["For each:", "Produces:"];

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
    /// A fence that runs, or `None` for one marked `skip=true`.
    Run(Option<Block>),
    DependsOn(Vec<Dependency>),
    Config(Layer),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FenceAttrs {
    #[serde(default)]
    skip: bool,
    cpus: Option<NonZeroU32>,
    /// Run the fence with the interpreter of this language instead of its own.
    interpreter: Option<String>,
    #[serde(default)]
    fresh: bool,
}

/// The `bizu:` frontmatter key.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Settings {
    params: Option<serde_json::Value>,
    #[serde(default)]
    interpreters: BTreeMap<String, InterpreterSpec>,
    cpus: Option<NonZeroU32>,
    join_fences: Option<bool>,
    #[serde(default)]
    requires: Vec<String>,
    root: Option<String>,
    #[serde(default)]
    markers: MarkerSettings,
}

#[derive(Deserialize)]
#[serde(untagged, expecting = "an argv list, or a mapping with argv and ext")]
enum InterpreterSpec {
    Argv(Vec<String>),
    Script(ScriptSpec),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScriptSpec {
    argv: Vec<String>,
    ext: String,
}

/// What the frontmatter declares for the whole document.
struct Metadata {
    params: Params,
    languages: BTreeMap<String, Language>,
    cpus: NonZeroU32,
    join_fences: bool,
    requires: Vec<String>,
    root: Option<HeadingId>,
    markers: Markers,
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

fn metadata(frontmatter: Option<&Frontmatter>) -> Result<Metadata, Error> {
    let line = Line(1);
    let settings = match frontmatter {
        None => Settings::default(),
        Some(frontmatter) => settings(frontmatter).map_err(|kind| line.error(kind))?,
    };
    let mut params = Params::new();
    if let Some(values) = settings.params {
        for (key, val) in values
            .as_object()
            .ok_or_else(|| line.error(ErrorKind::ExpectedMapping("params")))?
        {
            if !is_identifier(key) {
                return Err(line.error(ErrorKind::InvalidParameterName(format!("{key:?}"))));
            }
            let val = val
                .as_str()
                .ok_or_else(|| line.error(ErrorKind::NonStringParameter(key.to_owned())))?;
            params.insert(key.to_owned(), val.to_owned());
        }
    }
    let mut languages = BTreeMap::from([
        ("sh".to_owned(), Language::Shell(Shell::Sh)),
        ("bash".to_owned(), Language::Shell(Shell::Bash)),
    ]);
    for (lang, spec) in settings.interpreters {
        if languages.contains_key(&lang) {
            return Err(line.error(ErrorKind::BuiltinInterpreter(lang)));
        }
        if lang.is_empty() || lang.contains(|c: char| c.is_whitespace() || c == '`') {
            return Err(line.error(ErrorKind::InvalidLanguage(format!("{lang:?}"))));
        }
        let (argv, ext) = match spec {
            InterpreterSpec::Argv(argv) => (argv, None),
            InterpreterSpec::Script(ScriptSpec { argv, ext }) => (argv, Some(ext)),
        };
        if argv.is_empty() {
            return Err(line.error(ErrorKind::EmptyInterpreter(lang)));
        }
        let interpreter = Interpreter::new(argv);
        let interpreter = match ext {
            Some(ext) if ext.is_empty() || ext.contains('/') => {
                return Err(line.error(ErrorKind::InvalidExtension(format!("{ext:?}"))));
            }
            Some(ext) => interpreter.extension(ext),
            None => interpreter,
        };
        languages.insert(
            lang.clone(),
            Language::Declared {
                name: lang,
                interpreter,
            },
        );
    }
    if let Some(command) = settings.requires.iter().find(|c| c.trim().is_empty()) {
        return Err(line.error(ErrorKind::InvalidRequirement(format!("{command:?}"))));
    }
    Ok(Metadata {
        params,
        languages,
        cpus: settings.cpus.unwrap_or(NonZeroU32::MIN),
        join_fences: settings.join_fences.unwrap_or(true),
        requires: settings.requires,
        root: settings.root.map(HeadingId::new),
        markers: settings
            .markers
            .resolve()
            .map_err(|kind| line.error(kind))?,
    })
}

fn settings(frontmatter: &Frontmatter) -> Result<Settings, ErrorKind> {
    let doc = frontmatter
        .value()
        .map_err(|e| ErrorKind::Yaml(e.to_string()))?;
    for key in ["matrix", "loop"] {
        if doc.get(key).is_some() || doc.get("bizu").and_then(|r| r.get(key)).is_some() {
            return Err(ErrorKind::Reserved(key));
        }
    }
    match doc.get("bizu") {
        None => Ok(Settings::default()),
        Some(bizu) if !bizu.is_object() => Err(ErrorKind::ExpectedMapping("bizu")),
        Some(bizu) => Settings::deserialize(bizu).map_err(|e| ErrorKind::Settings(e.to_string())),
    }
}

fn is_identifier(key: &str) -> bool {
    !key.is_empty()
        && key
            .bytes()
            .enumerate()
            .all(|(i, b)| b == b'_' || b.is_ascii_alphabetic() || (i > 0 && b.is_ascii_digit()))
}

/// The destination of a link that is the only content of its item.
fn sole_link<'a>(inlines: &'a [Inline], marker: &Marker) -> Result<&'a str, ErrorKind> {
    match inlines {
        [Inline::Link { dest }] => Ok(dest),
        [Inline::Link { .. }, ..] => Err(ErrorKind::ExpectedOneLink),
        _ => Err(ErrorKind::InvalidItem(marker.clone())),
    }
}

fn dependency(inlines: &[Inline], marker: &Marker, line: Line) -> Result<Dependency, ErrorKind> {
    let target = sole_link(inlines, marker)?
        .strip_prefix('#')
        .filter(|s| !s.is_empty())
        .ok_or(ErrorKind::ExpectedHeadingLink)?;
    Ok(Dependency {
        target: HeadingId::new(target),
        line,
    })
}

/// The `toml` or `json` fence of the config marker at `span`.
fn config(target: Option<&Node>, span: Span, marker: &Marker) -> Result<Layer, Fault> {
    let expected = || ErrorKind::ExpectedConfigFence(marker.clone()).at(span);
    let Some(Node::Fence(fence)) = target else {
        return Err(expected());
    };
    let format = fence
        .lang()
        .and_then(Format::from_lang)
        .ok_or_else(expected)?;
    let attrs = fence
        .attrs()
        .map_err(|e| fence_option(e).at(fence.span()))?;
    if let Some((key, _)) = attrs.iter().next() {
        return Err(ErrorKind::UnknownFenceOption(key.to_owned()).at(fence.span()));
    }
    Layer::parse(format, fence.body()).map_err(|e| ErrorKind::InvalidConfig(e).at(fence.span()))
}

/// One dependency from each item of the bullet list of the depends marker at `span`.
fn dependencies(
    target: Option<&Node>,
    span: Span,
    marker: &Marker,
    line: &impl Fn(Span) -> Line,
) -> Result<Vec<Dependency>, Fault> {
    let list = match target {
        Some(Node::List(list)) if !list.ordered() => list,
        _ => return Err(ErrorKind::ExpectedBulletList(marker.clone()).at(span)),
    };
    list.items()
        .iter()
        .map(|item| {
            if item.has_extra_blocks() {
                return Err(ErrorKind::ExtraItemContent.at(item.span()));
            }
            dependency(item.inlines(), marker, line(item.span()))
                .map_err(|kind| kind.at(item.span()))
        })
        .collect()
}

/// Whether each section is under `root`, or every section when there is no root. Sections come
/// after their parents.
fn scope(doc: &Document, root: Option<&HeadingId>) -> Result<BTreeMap<SectionId, bool>, Error> {
    let mut scope = BTreeMap::new();
    for (id, section) in doc.sections() {
        let inside = match root {
            None => true,
            Some(root) => {
                section.heading().is_some_and(|h| h.id() == root)
                    || section.parent().is_some_and(|p| scope[&p])
            }
        };
        scope.insert(id, inside);
    }
    match root {
        Some(root) if !scope.values().any(|&inside| inside) => {
            Err(Line(1).error(ErrorKind::UnknownRoot(root.clone())))
        }
        _ => Ok(scope),
    }
}

/// Add `decl` to `section`, or say why it does not fit there.
fn apply(decl: Decl, section: Option<&mut Section>, markers: &Markers) -> Option<ErrorKind> {
    match (decl, section) {
        (Decl::Run(None), _) => None,
        (Decl::Run(Some(_)), None) => Some(ErrorKind::FenceWithoutHeading),
        (Decl::Run(Some(block)), Some(section)) => {
            section.blocks.push(block);
            None
        }
        (Decl::DependsOn(_) | Decl::Config(_), None) => Some(ErrorKind::DeclarationWithoutHeading),
        (Decl::Config(layer), Some(section)) => {
            if section.config.is_none() {
                section.config = Some(layer);
                None
            } else {
                Some(ErrorKind::RepeatedLabel(markers.config.clone()))
            }
        }
        (Decl::DependsOn(deps), Some(section)) => {
            if section.dependencies.is_empty() {
                section.dependencies = deps;
                None
            } else {
                Some(ErrorKind::RepeatedLabel(markers.depends.clone()))
            }
        }
    }
}

/// Read top-level method sections. Fences in languages without an interpreter, `skip=true`
/// fences, and everything outside the `root` heading are documentation.
#[allow(clippy::too_many_lines)] // the document walk is one pass; splitting it is a larger refactor
pub fn parse(text: &str) -> Result<Runbook, Error> {
    let doc = Document::parse(text);
    let line = |span: Span| Line(doc.line(span.start()));
    let Metadata {
        params,
        languages,
        cpus: default_cpus,
        join_fences,
        requires,
        root,
        markers,
    } = metadata(doc.frontmatter())?;
    let scope = scope(&doc, root.as_ref())?;

    let declared = &languages;
    let run = |own: &str| {
        let own = own.to_owned();
        move |fence: &Fence| -> Result<Decl, Fault> {
            let attrs = fence
                .attrs()
                .map_err(|e| fence_option(e).at(fence.span()))?;
            let FenceAttrs {
                skip,
                cpus,
                interpreter,
                fresh,
            } = attrs
                .deserialize()
                .map_err(|e| fence_option(e).at(fence.span()))?;
            let name = interpreter.unwrap_or_else(|| own.clone());
            let language = declared
                .get(&name)
                .ok_or_else(|| ErrorKind::UnknownInterpreter(name).at(fence.span()))?;
            Ok(Decl::Run((!skip).then(|| Block {
                language: language.clone(),
                cpus: cpus.unwrap_or(default_cpus),
                script: fence.body().to_owned(),
                line: line(fence.span()),
                last: line(fence.span()),
                fresh: fresh || !join_fences,
            })))
        }
    };
    let grammar = languages
        .keys()
        .fold(Grammar::new(), |grammar, lang| {
            grammar.fence(lang, run(lang))
        })
        .ignore(Pattern::any_fence());
    let markers = &markers;
    let grammar = match markers.depends.label() {
        Some(label) => grammar.label(label, |a| {
            dependencies(a.target(), a.label_span(), &markers.depends, &line).map(Decl::DependsOn)
        }),
        None => grammar,
    };
    let grammar = match markers.config.label() {
        Some(label) => grammar.label(label, |a| {
            config(a.target(), a.label_span(), &markers.config).map(Decl::Config)
        }),
        None => grammar,
    };
    let grammar = RESERVED.into_iter().fold(grammar, |grammar, label| {
        grammar.label(label, move |a| {
            Err(ErrorKind::Reserved(label).at(a.label_span()))
        })
    });

    // A label line inside a longer paragraph is a mistake, not prose.
    let mut faults: Vec<Fault> = vec![];
    for node in doc
        .sections()
        .filter(|(id, _)| scope[id])
        .flat_map(|(_, s)| s.nodes())
    {
        let Node::Paragraph(paragraph) = node else {
            continue;
        };
        let found = doc
            .source(paragraph.span())
            .lines()
            .map(str::trim)
            .find_map(|l| {
                if let Some(marker) = [&markers.depends, &markers.config]
                    .into_iter()
                    .find(|m| m.label() == Some(l))
                {
                    Some(ErrorKind::LabelNotStandalone(marker.clone()))
                } else {
                    RESERVED
                        .into_iter()
                        .find(|&r| r == l)
                        .map(ErrorKind::Reserved)
                }
            });
        faults.extend(found.map(|kind| kind.at(paragraph.span())));
    }

    let mut book = Runbook {
        params,
        requires,
        sections: vec![],
    };
    let mut index = BTreeMap::new();
    // Marker headings, whose content belongs to the section above them.
    let mut marker_headings: BTreeMap<SectionId, &Marker> = BTreeMap::new();
    // The walk matches a section's own nodes right after entering it, before any subsection.
    let mut current = None;
    for event in doc.walk(&grammar) {
        let inside = current.is_some_and(|id| scope[&id] && !marker_headings.contains_key(&id));
        let (section, span, decl) = match event {
            Err(fault) => {
                if inside {
                    faults.push(fault);
                }
                continue;
            }
            Ok(Event::Enter(id)) => {
                current = Some(id);
                if !scope[&id] {
                    continue;
                }
                let section = doc.section(id);
                if let (Some(&marker), Some(heading)) = (
                    section.parent().and_then(|p| marker_headings.get(&p)),
                    section.heading(),
                ) {
                    let fault = ErrorKind::MarkerWithSubheadings(marker.clone());
                    faults.push(fault.at(heading.span()));
                    continue;
                }
                let marker = section.heading().and_then(|heading| {
                    [&markers.depends, &markers.config]
                        .into_iter()
                        .find(|m| m.is_heading(heading.title()))
                        .map(|m| (heading, m))
                });
                if let Some((heading, marker)) = marker {
                    marker_headings.insert(id, marker);
                    let span = heading.span();
                    // A label paragraph here is prose that introduces the content.
                    let mut content = section
                        .nodes()
                        .iter()
                        .filter_map(|n| match n {
                            Node::Annotated(a) => a.target(),
                            n => Some(n),
                        })
                        .filter(|n| !matches!(n, Node::Paragraph(_) | Node::Prose(_)));
                    let target = content.next();
                    if let Some(extra) = content.next() {
                        faults.push(ErrorKind::ExtraMarkerContent(marker.clone()).at(extra.span()));
                        continue;
                    }
                    let decl = if marker == &markers.depends {
                        dependencies(target, span, marker, &line).map(Decl::DependsOn)
                    } else {
                        config(target, span, marker).map(Decl::Config)
                    };
                    let parent = section.parent().and_then(|p| index.get(&p).copied());
                    let fault = match decl {
                        Ok(decl) => apply(decl, parent.map(|i| &mut book.sections[i]), markers)
                            .map(|kind| kind.at(span)),
                        Err(fault) => Some(fault),
                    };
                    faults.extend(fault);
                    continue;
                }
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
                        config: None,
                    });
                }
                continue;
            }
            Ok(Event::Exit(_)) => continue,
            Ok(Event::Match { .. }) if !inside => continue,
            Ok(Event::Match {
                section,
                span,
                node,
            }) => (section, span, node),
        };
        let section = index.get(&section).map(|&i| &mut book.sections[i]);
        faults.extend(apply(decl, section, markers).map(|kind| kind.at(span)));
    }
    // Report the first fault in the document, as a single pass would.
    faults.sort_by_key(|fault| fault.span.start());
    if let Some(fault) = faults.into_iter().next() {
        return Err(line(fault.span).error(fault.kind));
    }
    let outside: BTreeSet<&HeadingId> = doc
        .sections()
        .filter(|(id, _)| !scope[id])
        .filter_map(|(_, s)| Some(s.heading()?.id()))
        .collect();
    for dep in book.sections.iter().flat_map(|s| &s.dependencies) {
        if outside.contains(&dep.target) {
            return Err(dep.line.error(ErrorKind::OutsideRoot(dep.target.clone())));
        }
    }
    Ok(book)
}
