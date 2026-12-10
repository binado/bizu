use crate::{
    diagnostic::Diagnostic,
    document::{Annotated, Document, Fence, Label, Node, SectionId, Span},
};
use std::{collections::BTreeMap, fmt};

type Handler<'g, N, T, E> = Box<dyn Fn(&N) -> Result<T, E> + 'g>;
type Predicate<'g> = Box<dyn Fn(&str) -> bool + 'g>;
type CodeHandler<'g, T, E> = Box<dyn Fn(&str, &Annotated) -> Result<T, E> + 'g>;

/// Nodes that a grammar claims without giving them a meaning.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pattern {
    AnyFence,
    Fence(String),
    AnyLabel,
}

impl Pattern {
    pub fn any_fence() -> Self {
        Self::AnyFence
    }

    pub fn any_label() -> Self {
        Self::AnyLabel
    }

    fn fence(&self, lang: Option<&str>) -> bool {
        match self {
            Self::AnyFence => true,
            Self::Fence(l) => Some(l.as_str()) == lang,
            Self::AnyLabel => false,
        }
    }
}

/// A fence or label that a strict grammar does not claim.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unclaimed {
    pub span: Span,
    pub node: UnclaimedNode,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UnclaimedNode {
    Fence(Option<String>),
    Label(Label),
}

impl fmt::Display for Unclaimed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.node {
            UnclaimedNode::Fence(Some(lang)) => write!(f, "unexpected `{lang}` fence"),
            UnclaimedNode::Fence(None) => f.write_str("unexpected fence without a language"),
            UnclaimedNode::Label(label) => write!(f, "unexpected label {label}"),
        }
    }
}

/// The nodes one grammar recognizes. Exact keys beat the code-label predicate, which beats
/// [`ignore`](Self::ignore). Registration order never changes which handler runs.
pub struct Grammar<'g, T, E = Diagnostic> {
    fences: BTreeMap<String, Handler<'g, Fence, T, E>>,
    labels: BTreeMap<Label, Handler<'g, Annotated, T, E>>,
    code_labels: Option<(Predicate<'g>, CodeHandler<'g, T, E>)>,
    ignored: Vec<Pattern>,
    strict: Option<fn(Unclaimed) -> E>,
}

impl<T, E> Default for Grammar<'_, T, E> {
    fn default() -> Self {
        Self {
            fences: BTreeMap::new(),
            labels: BTreeMap::new(),
            code_labels: None,
            ignored: vec![],
            strict: None,
        }
    }
}

impl<'g, T, E> Grammar<'g, T, E> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Claim fences whose info string starts with `lang`.
    ///
    /// # Panics
    ///
    /// Panics if another handler already claims `lang`.
    #[must_use]
    pub fn fence(mut self, lang: &str, handler: impl Fn(&Fence) -> Result<T, E> + 'g) -> Self {
        let previous = self.fences.insert(lang.to_owned(), Box::new(handler));
        assert!(previous.is_none(), "two patterns claim `{lang}` fences");
        self
    }

    /// Claim a label written as in the document, such as `Depends on:` or `` `stdout`: ``.
    ///
    /// # Panics
    ///
    /// Panics if `label` does not end with a colon or another handler already claims it.
    #[must_use]
    pub fn label(mut self, label: &str, handler: impl Fn(&Annotated) -> Result<T, E> + 'g) -> Self {
        let previous = self.labels.insert(Label::parse(label), Box::new(handler));
        assert!(previous.is_none(), "two patterns claim the label {label}");
        self
    }

    /// Claim the code-span labels whose code satisfies `predicate` and no exact label claims.
    /// The handler receives the code with the label.
    ///
    /// # Panics
    ///
    /// Panics if the grammar already has a code-label predicate.
    #[must_use]
    pub fn code_labels(
        mut self,
        predicate: impl Fn(&str) -> bool + 'g,
        handler: impl Fn(&str, &Annotated) -> Result<T, E> + 'g,
    ) -> Self {
        assert!(
            self.code_labels.is_none(),
            "a grammar takes one code-label predicate"
        );
        self.code_labels = Some((Box::new(predicate), Box::new(handler)));
        self
    }

    /// Claim nodes without producing a match. A label that is ignored or not claimed is prose,
    /// and the block after it is walked on its own.
    #[must_use]
    pub fn ignore(mut self, pattern: Pattern) -> Self {
        self.ignored.push(pattern);
        self
    }

    fn claim_label(&self, annotated: &Annotated) -> Option<Result<T, E>> {
        let label = annotated.label();
        if let Some(handler) = self.labels.get(label) {
            return Some(handler(annotated));
        }
        match (label, &self.code_labels) {
            (Label::Code(code), Some((predicate, handler))) if predicate(code) => {
                Some(handler(code, annotated))
            }
            _ => None,
        }
    }
}

impl<T, E: From<Unclaimed>> Grammar<'_, T, E> {
    /// Report every fence and label that no pattern claims.
    #[must_use]
    pub fn strict(mut self) -> Self {
        self.strict = Some(E::from);
        self
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Event<T> {
    Enter(SectionId),
    Match {
        section: SectionId,
        span: Span,
        node: T,
    },
    Exit(SectionId),
}

impl Document<'_> {
    /// Match every direct child of every section against a grammar. The walk keeps going after
    /// an error, so it reports every one.
    // `pop` follows a check that the ancestor stack is non-empty.
    #[allow(clippy::missing_panics_doc)]
    pub fn walk<T, E>(
        &self,
        grammar: &Grammar<'_, T, E>,
    ) -> std::vec::IntoIter<Result<Event<T>, E>> {
        let mut out = vec![];
        let mut open: Vec<SectionId> = vec![];
        for (id, section) in self.sections() {
            while open
                .last()
                .is_some_and(|&top| Some(top) != section.parent())
            {
                out.push(Ok(Event::Exit(open.pop().unwrap())));
            }
            out.push(Ok(Event::Enter(id)));
            open.push(id);
            for node in section.nodes() {
                dispatch(grammar, id, node, &mut out);
            }
        }
        out.extend(open.into_iter().rev().map(|id| Ok(Event::Exit(id))));
        out.into_iter()
    }
}

fn dispatch<T, E>(
    grammar: &Grammar<'_, T, E>,
    section: SectionId,
    node: &Node,
    out: &mut Vec<Result<Event<T>, E>>,
) {
    let matched = |result: Result<T, E>, span| {
        result.map(|node| Event::Match {
            section,
            span,
            node,
        })
    };
    match node {
        Node::Fence(fence) => {
            if let Some(handler) = fence.lang().and_then(|lang| grammar.fences.get(lang)) {
                out.push(matched(handler(fence), fence.span()));
            } else if let Some(strict) = grammar.strict
                && !grammar.ignored.iter().any(|p| p.fence(fence.lang()))
            {
                out.push(Err(strict(Unclaimed {
                    span: fence.span(),
                    node: UnclaimedNode::Fence(fence.lang().map(str::to_owned)),
                })));
            }
        }
        Node::Annotated(annotated) => {
            if let Some(result) = grammar.claim_label(annotated) {
                out.push(matched(result, annotated.span()));
                return;
            }
            if let Some(strict) = grammar.strict
                && !grammar.ignored.contains(&Pattern::AnyLabel)
            {
                out.push(Err(strict(Unclaimed {
                    span: annotated.label_span(),
                    node: UnclaimedNode::Label(annotated.label().clone()),
                })));
            }
            if let Some(target) = annotated.target() {
                dispatch(grammar, section, target, out);
            }
        }
        Node::List(_) | Node::Paragraph(_) | Node::Prose(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq)]
    enum Seen {
        Sh(String),
        Label(String),
        File(String),
    }

    fn walk(text: &str, grammar: &Grammar<Seen>) -> Vec<Result<String, String>> {
        let doc = Document::parse(text);
        doc.walk(grammar)
            .map(|event| {
                event
                    .map(|event| match event {
                        Event::Enter(_) => "enter".to_owned(),
                        Event::Exit(_) => "exit".to_owned(),
                        Event::Match { node, span, .. } => {
                            format!("{node:?} at line {}", doc.line(span.start()))
                        }
                    })
                    .map_err(|e| e.to_string())
            })
            .collect()
    }

    fn grammar<'g>() -> Grammar<'g, Seen> {
        Grammar::new()
            .fence("sh", |f| Ok(Seen::Sh(f.body().trim().to_owned())))
            .label("`stdout`:", |a| Ok(Seen::Label(a.label().to_string())))
            .code_labels(
                |code| code.contains('.'),
                |_, a| match a.target() {
                    Some(Node::Fence(f)) => Ok(Seen::File(f.body().trim().to_owned())),
                    _ => Err(Diagnostic::new(a.label_span(), "expected a fence")),
                },
            )
    }

    const DOC: &str = "# A\n```sh\nx\n```\n\n`stdout`:\n\n```\ny\n```\n\n## B\n`a.txt`:\n\n```\nz\n```\n\n`b.txt`:\n\nprose\n\nNote:\n\n```sh\nw\n```\n\n```py\nv\n```\n# C\n";

    #[test]
    fn exact_labels_beat_predicates_and_unclaimed_labels_are_prose() {
        assert_eq!(
            walk(DOC, &grammar()),
            [
                Ok("enter".into()),
                Ok("enter".into()),
                Ok("Sh(\"x\") at line 2".into()),
                Ok("Label(\"`stdout`:\") at line 6".into()),
                Ok("enter".into()),
                Ok("File(\"z\") at line 13".into()),
                Err("expected a fence".into()),
                Ok("Sh(\"w\") at line 25".into()),
                Ok("exit".into()),
                Ok("exit".into()),
                Ok("enter".into()),
                Ok("exit".into()),
                Ok("exit".into()),
            ]
        );
    }

    #[test]
    fn strict_grammars_report_every_unclaimed_node() {
        let errors: Vec<_> = walk(DOC, &grammar().strict())
            .into_iter()
            .filter_map(Result::err)
            .collect();
        assert_eq!(
            errors,
            [
                "expected a fence",
                "unexpected label Note:",
                "unexpected `py` fence"
            ]
        );
        let ignoring = grammar()
            .ignore(Pattern::any_fence())
            .ignore(Pattern::any_label())
            .strict();
        assert_eq!(
            walk(DOC, &ignoring).iter().filter(|e| e.is_err()).count(),
            1
        );
    }

    #[test]
    #[should_panic(expected = "two patterns claim")]
    fn duplicate_keys_are_rejected_when_built() {
        let _ = grammar().label("`stdout`:", |_| Ok(Seen::Label(String::new())));
    }
}
