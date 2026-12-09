use crate::{
    attrs::{AttrError, Attrs},
    frontmatter::{self, Frontmatter},
    slugger::Slugger,
};
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag};
use std::{fmt, ops::Range};

/// A byte range in the source text of a [`Document`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Span {
    start: usize,
    end: usize,
}

impl Span {
    pub fn new(range: Range<usize>) -> Self {
        Self {
            start: range.start,
            end: range.end,
        }
    }

    pub fn start(self) -> usize {
        self.start
    }

    pub fn end(self) -> usize {
        self.end
    }

    pub fn range(self) -> Range<usize> {
        self.start..self.end
    }

    /// The smallest span that covers both.
    #[must_use]
    pub fn to(self, other: Self) -> Self {
        Self {
            start: self.start.min(other.start),
            end: self.end.max(other.end),
        }
    }
}

/// The fragment that identifies a heading, without its leading `#`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HeadingId(String);

impl HeadingId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for HeadingId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// The position of a section in the [`Document`] that issued it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SectionId(usize);

#[derive(Debug)]
pub struct Heading {
    id: HeadingId,
    title: String,
    level: u8,
    span: Span,
}

impl Heading {
    pub fn id(&self) -> &HeadingId {
        &self.id
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    /// From 1 for `#` to 6 for `######`.
    pub fn level(&self) -> u8 {
        self.level
    }

    pub fn span(&self) -> Span {
        self.span
    }
}

/// A heading and the blocks up to the next heading. The root section holds the content before
/// the first heading and has no heading of its own.
#[derive(Debug)]
pub struct Section {
    heading: Option<Heading>,
    parent: Option<SectionId>,
    nodes: Vec<Node>,
}

impl Section {
    pub fn heading(&self) -> Option<&Heading> {
        self.heading.as_ref()
    }

    /// The nearest enclosing section, which is the root for a top-level heading.
    pub fn parent(&self) -> Option<SectionId> {
        self.parent
    }

    /// Blocks that are direct children of the section, in document order.
    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }
}

/// A block that is a direct child of a section.
#[derive(Debug)]
pub enum Node {
    Fence(Fence),
    /// A label paragraph and the list or fence that follows it, if any.
    Annotated(Annotated),
    List(List),
    /// A paragraph that is not a label.
    Paragraph(Paragraph),
    /// Any other block, including indented code, block quotes and HTML.
    Prose(Span),
}

impl Node {
    pub fn span(&self) -> Span {
        match self {
            Self::Fence(fence) => fence.span,
            Self::Annotated(annotated) => annotated.span(),
            Self::List(list) => list.span,
            Self::Paragraph(paragraph) => paragraph.span,
            Self::Prose(span) => *span,
        }
    }
}

/// The text of a label paragraph without its trailing colon.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Label {
    /// `Depends on:`
    Text(String),
    /// `` `stdout`: ``
    Code(String),
}

impl Label {
    /// Read a label as written in a document, such as `Depends on:` or `` `stdout`: ``.
    ///
    /// # Panics
    ///
    /// Panics unless the text ends with a colon.
    pub(crate) fn parse(written: &str) -> Self {
        let text = written
            .strip_suffix(':')
            .unwrap_or_else(|| panic!("label {written:?} must end with a colon"));
        match text
            .strip_prefix('`')
            .and_then(|code| code.strip_suffix('`'))
        {
            Some(code) => Self::Code(code.to_owned()),
            None => Self::Text(text.to_owned()),
        }
    }
}

impl fmt::Display for Label {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Text(text) => write!(f, "{text}:"),
            Self::Code(code) => write!(f, "`{code}`:"),
        }
    }
}

#[derive(Debug)]
pub struct Annotated {
    label: Label,
    label_span: Span,
    target: Option<Box<Node>>,
}

impl Annotated {
    pub fn label(&self) -> &Label {
        &self.label
    }

    pub fn label_span(&self) -> Span {
        self.label_span
    }

    /// The list or fence that immediately follows the label.
    pub fn target(&self) -> Option<&Node> {
        self.target.as_deref()
    }

    pub fn span(&self) -> Span {
        match &self.target {
            Some(target) => self.label_span.to(target.span()),
            None => self.label_span,
        }
    }
}

/// A paragraph that is not a label.
#[derive(Debug)]
pub struct Paragraph {
    text: String,
    span: Span,
}

impl Paragraph {
    /// The text without Markdown syntax. Code and link text stay, link destinations and
    /// emphasis markers go, and every run of whitespace becomes one space.
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn span(&self) -> Span {
        self.span
    }
}

/// A fenced code block. Indented code blocks are prose.
#[derive(Debug)]
pub struct Fence {
    info: String,
    body: String,
    span: Span,
}

impl Fence {
    /// The info string after the opening backticks, trimmed.
    pub fn info(&self) -> &str {
        &self.info
    }

    /// The first word of the info string.
    pub fn lang(&self) -> Option<&str> {
        self.info.split_whitespace().next()
    }

    /// The `key=value` attributes after the language.
    pub fn attrs(&self) -> Result<Attrs, AttrError> {
        let rest = self
            .info
            .split_once(char::is_whitespace)
            .map_or("", |(_, rest)| rest);
        Attrs::parse(rest)
    }

    pub fn body(&self) -> &str {
        &self.body
    }

    /// From the opening fence line through the closing one.
    pub fn span(&self) -> Span {
        self.span
    }
}

#[derive(Debug)]
pub struct List {
    ordered: bool,
    items: Vec<Item>,
    span: Span,
}

impl List {
    pub fn ordered(&self) -> bool {
        self.ordered
    }

    pub fn items(&self) -> &[Item] {
        &self.items
    }

    pub fn span(&self) -> Span {
        self.span
    }
}

/// A list item, read as the inline content of its first paragraph.
#[derive(Debug)]
pub struct Item {
    inlines: Vec<Inline>,
    extra: bool,
    span: Span,
}

impl Item {
    pub fn inlines(&self) -> &[Inline] {
        &self.inlines
    }

    /// Whether the item holds blocks after its first paragraph, such as a nested list.
    pub fn has_extra_blocks(&self) -> bool {
        self.extra
    }

    pub fn span(&self) -> Span {
        self.span
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Inline {
    Text(String),
    Code(String),
    Link {
        dest: String,
    },
    /// Emphasis, line breaks, images, inline HTML and any other inline content.
    Other,
}

/// A Markdown document split into sections. Every span indexes the text it was parsed from.
#[derive(Debug)]
pub struct Document<'src> {
    text: &'src str,
    frontmatter: Option<Frontmatter>,
    sections: Vec<Section>,
    newlines: Vec<usize>,
}

const OPTIONS: Options = Options::ENABLE_STRIKETHROUGH.union(Options::ENABLE_HEADING_ATTRIBUTES);

type Token<'a> = (Event<'a>, Range<usize>);

// Consume one balanced Markdown element, including its opening and closing tags.
fn take<'a, 'b>(tokens: &mut &'b [Token<'a>]) -> &'b [Token<'a>] {
    let mut depth = 0;
    let end = tokens
        .iter()
        .position(|(event, _)| {
            match event {
                Event::Start(_) => depth += 1,
                Event::End(_) => depth -= 1,
                _ => {}
            }
            depth == 0
        })
        .expect("pulldown-cmark balances its tags");
    let (element, rest) = tokens.split_at(end + 1);
    *tokens = rest;
    element
}

fn plain(tokens: &[Token]) -> String {
    let mut s = String::new();
    for (event, _) in tokens {
        match event {
            Event::Text(t) | Event::Code(t) => s.push_str(t),
            Event::SoftBreak | Event::HardBreak => s.push('\n'),
            _ => {}
        }
    }
    s
}

fn inner<'b, 'a>(element: &'b [Token<'a>]) -> &'b [Token<'a>] {
    &element[1..element.len() - 1]
}

fn is_block(tag: &Tag) -> bool {
    !matches!(
        tag,
        Tag::Emphasis
            | Tag::Strong
            | Tag::Strikethrough
            | Tag::Superscript
            | Tag::Subscript
            | Tag::Link { .. }
            | Tag::Image { .. }
    )
}

fn inlines(mut tokens: &[Token]) -> Vec<Inline> {
    let mut out = vec![];
    while let Some((event, _)) = tokens.first() {
        out.push(match event {
            Event::Text(t) => Inline::Text(t.to_string()),
            Event::Code(c) => Inline::Code(c.to_string()),
            Event::Start(Tag::Link { dest_url, .. }) => Inline::Link {
                dest: dest_url.to_string(),
            },
            _ => Inline::Other,
        });
        match event {
            Event::Start(_) => {
                take(&mut tokens);
            }
            _ => tokens = &tokens[1..],
        }
    }
    out
}

fn list(element: &[Token], ordered: bool) -> List {
    let mut rest = inner(element);
    let mut items = vec![];
    while !rest.is_empty() {
        let item = take(&mut rest);
        let mut content = inner(item);
        // A paragraph item and a tight item are different shapes, not one pattern.
        #[allow(clippy::single_match_else)]
        let line = match content.first() {
            Some((Event::Start(Tag::Paragraph), _)) => inner(take(&mut content)),
            _ => {
                let end = content
                    .iter()
                    .position(|(event, _)| matches!(event, Event::Start(tag) if is_block(tag)))
                    .unwrap_or(content.len());
                let (line, blocks) = content.split_at(end);
                content = blocks;
                line
            }
        };
        items.push(Item {
            inlines: inlines(line),
            extra: !content.is_empty(),
            span: Span::new(item[0].1.clone()),
        });
    }
    List {
        ordered,
        items,
        span: Span::new(element[0].1.clone()),
    }
}

fn fence(element: &[Token], info: &str) -> Fence {
    Fence {
        info: info.trim().to_owned(),
        body: plain(element),
        span: Span::new(element[0].1.clone()),
    }
}

/// A single-line paragraph of plain text or one code span, followed by a colon.
fn label(text: &str, element: &[Token]) -> Option<Label> {
    let raw = text[element[0].1.clone()].trim();
    if raw.contains('\n') || !raw.ends_with(':') {
        return None;
    }
    match inner(element) {
        [(Event::Code(code), _), (Event::Text(colon), _)] if &**colon == ":" => {
            Some(Label::Code(code.to_string()))
        }
        tokens => {
            let mut written = String::new();
            for (event, _) in tokens {
                let Event::Text(t) = event else { return None };
                written.push_str(t);
            }
            let text = written.strip_suffix(':')?;
            (written == raw && !text.trim().is_empty()).then(|| Label::Text(text.to_owned()))
        }
    }
}

impl<'src> Document<'src> {
    // `expect` guards the root section, which this function never closes.
    #[allow(clippy::missing_panics_doc)]
    pub fn parse(text: &'src str) -> Self {
        let (frontmatter, body_start) = match frontmatter::split(text) {
            Some((frontmatter, end)) => (Some(frontmatter), end),
            None => (None, 0),
        };
        let events: Vec<Token> = Parser::new_ext(&text[body_start..], OPTIONS)
            .into_offset_iter()
            .map(|(event, r)| (event, r.start + body_start..r.end + body_start))
            .collect();
        let mut sections = vec![Section {
            heading: None,
            parent: None,
            nodes: vec![],
        }];
        let mut slugger = Slugger::default();
        // Open sections and their levels. The root, at level 0, is never closed.
        let mut ancestors = vec![(SectionId(0), 0)];
        let mut tokens = events.as_slice();
        while !tokens.is_empty() {
            let element = take(&mut tokens);
            let (event, range) = &element[0];
            let span = Span::new(range.clone());
            let node = match event {
                Event::Start(Tag::Heading { level, id, .. }) => {
                    let level = *level as u8;
                    while ancestors.last().is_some_and(|&(_, l)| l >= level) {
                        ancestors.pop();
                    }
                    let title = plain(element);
                    let id = match id {
                        Some(id) => slugger.claim(id),
                        None => slugger.slug(&title),
                    };
                    let section = SectionId(sections.len());
                    sections.push(Section {
                        heading: Some(Heading {
                            id: HeadingId(id),
                            title,
                            level,
                            span,
                        }),
                        parent: ancestors.last().map(|&(parent, _)| parent),
                        nodes: vec![],
                    });
                    ancestors.push((section, level));
                    continue;
                }
                Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) => {
                    Node::Fence(fence(element, info))
                }
                Event::Start(Tag::List(start)) => Node::List(list(element, start.is_some())),
                Event::Start(Tag::Paragraph) => match label(text, element) {
                    Some(label) => {
                        let target = match tokens.first() {
                            Some((Event::Start(Tag::List(start)), _)) => {
                                let ordered = start.is_some();
                                Some(Node::List(list(take(&mut tokens), ordered)))
                            }
                            Some((
                                Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))),
                                _,
                            )) => {
                                let info = info.to_string();
                                Some(Node::Fence(fence(take(&mut tokens), &info)))
                            }
                            _ => None,
                        };
                        Node::Annotated(Annotated {
                            label,
                            label_span: span,
                            target: target.map(Box::new),
                        })
                    }
                    None => Node::Paragraph(Paragraph {
                        text: plain(inner(element))
                            .split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" "),
                        span,
                    }),
                },
                _ => Node::Prose(span),
            };
            let &(section, _) = ancestors.last().expect("the root section stays open");
            sections[section.0].nodes.push(node);
        }
        Self {
            text,
            frontmatter,
            sections,
            newlines: text.match_indices('\n').map(|(i, _)| i).collect(),
        }
    }

    pub fn text(&self) -> &'src str {
        self.text
    }

    /// The YAML block that opens the document at byte 0.
    pub fn frontmatter(&self) -> Option<&Frontmatter> {
        self.frontmatter.as_ref()
    }

    /// Every section in document order, starting with the root.
    pub fn sections(&self) -> impl Iterator<Item = (SectionId, &Section)> {
        self.sections
            .iter()
            .enumerate()
            .map(|(i, s)| (SectionId(i), s))
    }

    /// The section at an id that this document issued.
    ///
    /// # Panics
    ///
    /// May panic for an id from another document.
    pub fn section(&self, id: SectionId) -> &Section {
        &self.sections[id.0]
    }

    /// The one-based line that contains a byte offset.
    pub fn line(&self, offset: usize) -> usize {
        1 + self.newlines.partition_point(|&n| n < offset)
    }

    pub fn source(&self, span: Span) -> &'src str {
        &self.text[span.range()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nodes(doc: &Document) -> Vec<String> {
        doc.sections()
            .flat_map(|(_, s)| s.nodes())
            .map(|node| match node {
                Node::Fence(f) => format!("fence {:?}", f.lang()),
                Node::Annotated(a) => format!(
                    "{} -> {}",
                    a.label(),
                    match a.target() {
                        Some(Node::List(_)) => "list",
                        Some(Node::Fence(_)) => "fence",
                        _ => "none",
                    }
                ),
                Node::List(_) => "list".into(),
                Node::Paragraph(_) => "paragraph".into(),
                Node::Prose(_) => "prose".into(),
            })
            .collect()
    }

    fn first_paragraph_text(text: &str) -> String {
        let doc = Document::parse(text);
        let Some(Node::Paragraph(paragraph)) = doc.sections().flat_map(|(_, s)| s.nodes()).next()
        else {
            panic!("expected a paragraph");
        };
        paragraph.text().to_owned()
    }

    #[test]
    fn paragraph_text_drops_syntax_and_collapses_whitespace() {
        assert_eq!(
            first_paragraph_text(
                "A *bold*  `code` and [a link](https://x.org),\nwrapped\\\nhard ~~gone~~.\n"
            ),
            "A bold code and a link, wrapped hard gone."
        );
    }

    #[test]
    fn paragraph_text_resolves_reference_links_defined_elsewhere() {
        assert_eq!(
            first_paragraph_text(
                "Uses [cleaned data][data] and [raw].\n\n[data]: https://x.org\n[raw]: https://y.org\n"
            ),
            "Uses cleaned data and raw."
        );
    }

    #[test]
    fn labels_need_one_line_of_plain_text_or_one_code_span() {
        let doc = Document::parse(
            "Depends on:\n\n- a\n\n`stdout`:\n\n```\nx\n```\n\nNote:\n\ntext\n\nTwo\nlines:\n\n*Em*:\n\n- b\n\n> quote:\n",
        );
        assert_eq!(
            nodes(&doc),
            [
                "Depends on: -> list",
                "`stdout`: -> fence",
                "Note: -> none",
                "paragraph",
                "paragraph",
                "paragraph",
                "list",
                "prose"
            ]
        );
    }

    #[test]
    fn sections_nest_under_the_root() {
        let doc = Document::parse("intro\n# A\n## B {#custom}\n# C\n```sh x=1\nbody\n```\n");
        let sections: Vec<_> = doc
            .sections()
            .map(|(_, s)| {
                (
                    s.heading().map(|h| h.id().as_str().to_owned()),
                    s.parent(),
                    s.nodes().len(),
                )
            })
            .collect();
        assert_eq!(
            sections,
            [
                (None, None, 1),
                (Some("a".into()), Some(SectionId(0)), 0),
                (Some("custom".into()), Some(SectionId(1)), 0),
                (Some("c".into()), Some(SectionId(0)), 1),
            ]
        );
        let (_, c) = doc.sections().last().unwrap();
        let Node::Fence(fence) = &c.nodes()[0] else {
            panic!()
        };
        assert_eq!((fence.lang(), fence.body()), (Some("sh"), "body\n"));
        assert_eq!(fence.attrs().unwrap().get("x"), Some("1"));
        assert_eq!(doc.line(fence.span().start()), 5);
    }

    #[test]
    fn list_items_keep_their_inline_content() {
        let doc = Document::parse("- [a](#a) more\n- `b`\n\n- c\n\n  extra\n");
        let (_, root) = doc.sections().next().unwrap();
        let Node::List(list) = &root.nodes()[0] else {
            panic!()
        };
        let items: Vec<_> = list
            .items()
            .iter()
            .map(|i| (i.inlines(), i.has_extra_blocks()))
            .collect();
        assert_eq!(
            items,
            [
                (
                    &[
                        Inline::Link { dest: "#a".into() },
                        Inline::Text(" more".into())
                    ][..],
                    false
                ),
                (&[Inline::Code("b".into())][..], false),
                (&[Inline::Text("c".into())][..], true),
            ]
        );
    }
}
