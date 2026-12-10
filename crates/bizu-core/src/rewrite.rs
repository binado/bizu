use crate::document::{Document, Span};

/// Span edits to a document's text, applied together by [`finish`](Self::finish).
#[derive(Debug)]
pub struct Rewriter<'src> {
    text: &'src str,
    edits: Vec<(Span, String)>,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("edit at bytes {new:?} overlaps an edit at bytes {old:?}")]
pub struct Overlap {
    pub new: std::ops::Range<usize>,
    pub old: std::ops::Range<usize>,
}

fn overlaps(a: Span, b: Span) -> bool {
    let inside = |point: usize, s: Span| s.start() < point && point < s.end();
    (a.start() < b.end() && b.start() < a.end())
        || (a.start() == a.end() && inside(a.start(), b))
        || (b.start() == b.end() && inside(b.start(), a))
}

impl<'src> Document<'src> {
    pub fn rewriter(&self) -> Rewriter<'src> {
        Rewriter {
            text: self.text(),
            edits: vec![],
        }
    }
}

impl Rewriter<'_> {
    /// Replace a span. Newlines in `text` follow the document's line endings.
    pub fn replace(&mut self, span: Span, text: impl Into<String>) -> Result<(), Overlap> {
        if let Some((old, _)) = self.edits.iter().find(|(old, _)| overlaps(span, *old)) {
            return Err(Overlap {
                new: span.range(),
                old: old.range(),
            });
        }
        self.edits.push((span, text.into()));
        Ok(())
    }

    pub fn remove(&mut self, span: Span) -> Result<(), Overlap> {
        self.replace(span, "")
    }

    /// Insert text right after a span. Insertions at one point keep the order they were made.
    pub fn insert_after(&mut self, span: Span, text: impl Into<String>) -> Result<(), Overlap> {
        self.replace(Span::new(span.end()..span.end()), text)
    }

    pub fn finish(mut self) -> String {
        let crlf = self
            .text
            .find('\n')
            .is_some_and(|i| self.text[..i].ends_with('\r'));
        // Stable, so insertions at one point keep their order and come before a replacement there.
        self.edits
            .sort_by_key(|(span, _)| (span.start(), span.end()));
        let mut out = String::with_capacity(self.text.len());
        let mut at = 0;
        for (span, text) in self.edits {
            out.push_str(&self.text[at..span.start()]);
            let text = text.replace("\r\n", "\n");
            out.push_str(&if crlf {
                text.replace('\n', "\r\n")
            } else {
                text
            });
            at = span.end();
        }
        out.push_str(&self.text[at..]);
        out
    }
}

/// A fenced code block, without a newline after the closing fence, to replace a [`Fence`](crate::Fence) span. The fence is longer than any run of backticks
/// in the body, and the body ends with exactly one newline, so rewriting it again is stable.
pub fn fence(info: &str, body: &str) -> String {
    let longest = body.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let marker = "`".repeat((longest + 1).max(3));
    let body = body.trim_end_matches(['\r', '\n']);
    if body.is_empty() {
        format!("{marker}{info}\n{marker}")
    } else {
        format!("{marker}{info}\n{body}\n{marker}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Node;

    fn first_fence(doc: &Document) -> Span {
        doc.sections()
            .flat_map(|(_, s)| s.nodes())
            .find_map(|n| match n {
                Node::Fence(f) => Some(f.span()),
                _ => None,
            })
            .unwrap()
    }

    #[test]
    fn edits_apply_together_and_keep_line_endings() {
        for (text, expected) in [
            (
                "# A\n```\nold\n```\ntail\n",
                "# A\n```\nnew\n```\nadded\ntail\n",
            ),
            (
                "# A\r\n```\r\nold\r\n```\r\ntail\r\n",
                "# A\r\n```\r\nnew\r\n```\r\nadded\r\ntail\r\n",
            ),
        ] {
            let doc = Document::parse(text);
            let span = first_fence(&doc);
            let mut rewriter = doc.rewriter();
            rewriter.replace(span, fence("", "new\n")).unwrap();
            rewriter.insert_after(span, "\nadded").unwrap();
            let inside = Span::new(span.start() + 1..span.start() + 2);
            assert!(rewriter.remove(inside).is_err());
            assert!(rewriter.insert_after(inside, "x").is_err());
            assert_eq!(rewriter.finish(), expected);
        }
    }

    #[test]
    fn fences_outgrow_their_body_and_stay_stable() {
        assert_eq!(fence("sh", "a ```` b"), "`````sh\na ```` b\n`````");
        assert_eq!(fence("", "x\n\n\n"), "```\nx\n```");
        assert_eq!(fence("", ""), "```\n```");
        let once = fence("", "x\n");
        let doc = Document::parse(&once);
        let Some(Node::Fence(f)) = doc.sections().next().unwrap().1.nodes().first() else {
            panic!()
        };
        assert_eq!(fence("", f.body()), once);
    }
}
