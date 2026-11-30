use crate::runbook::*;
use github_slugger::Slugger;
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use serde_yaml_ng::Value;
use std::ops::Range;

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
        .unwrap();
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

fn metadata(text: &str, span: &Span) -> Result<Params, Error> {
    let doc: Value = serde_yaml_ng::from_str(text).map_err(|e| span.error(e.to_string()))?;
    let mut params = Params::new();
    for key in ["matrix", "loop"] {
        if doc.get(key).is_some() || doc.get("roda").and_then(|r| r.get(key)).is_some() {
            return Err(span.error(format!("{key} is reserved for v2")));
        }
    }
    let Some(roda) = doc.get("roda") else {
        return Ok(params);
    };
    let roda = roda
        .as_mapping()
        .ok_or_else(|| span.error("roda must be a mapping"))?;
    if let Some(values) = roda.get("params") {
        for (key, val) in values
            .as_mapping()
            .ok_or_else(|| span.error("params must be a mapping"))?
        {
            let name = key.as_str().unwrap_or_default();
            if name.is_empty()
                || !name.bytes().enumerate().all(|(i, b)| {
                    b == b'_' || b.is_ascii_alphabetic() || (i > 0 && b.is_ascii_digit())
                })
            {
                return Err(span.error(format!("invalid environment parameter {key:?}")));
            }
            let val = val
                .as_str()
                .ok_or_else(|| span.error(format!("{name} requires a YAML string")))?;
            params.insert(name.to_owned(), val.to_owned());
        }
    }
    Ok(params)
}

const DEPENDS: &str = "Depends on:";
const PRODUCES: &str = "Produces:";

fn declaration(
    label: &str,
    mut items: &[Token],
    location: &impl Fn(&Range<usize>) -> Span,
) -> Result<Vec<Declaration>, Error> {
    let mut entries = vec![];
    while !items.is_empty() {
        let item = take(&mut items);
        let span = location(&item[0].1);
        let mut content = &item[1..item.len() - 1];
        if matches!(content.first(), Some((Event::Start(Tag::Paragraph), _))) {
            let paragraph = take(&mut content);
            if !content.is_empty() {
                return Err(span.error("extra content in declaration item"));
            }
            content = &paragraph[1..paragraph.len() - 1];
        }
        let (value, template) = match content {
            [(Event::Code(path), _)] if label == PRODUCES => (path.to_string(), true),
            [(Event::Start(Tag::Link { dest_url, .. }), _), ..] => {
                let link = take(&mut content);
                if !content.is_empty()
                    || !matches!(link.last(), Some((Event::End(TagEnd::Link), _)))
                {
                    return Err(span.error("expected one link per item"));
                }
                if label == DEPENDS {
                    let id = dest_url
                        .strip_prefix('#')
                        .filter(|s| !s.is_empty())
                        .ok_or_else(|| span.error("expected a same-document heading link"))?;
                    (id.to_owned(), false)
                } else {
                    (dest_url.to_string(), false)
                }
            }
            _ => return Err(span.error(format!("invalid {label} item"))),
        };
        entries.push(Declaration {
            value,
            template,
            span,
        });
    }
    Ok(entries)
}

/// Read top-level method sections. Quoted examples and unmarked fences are documentation.
pub fn parse(text: &str) -> Result<Runbook, Error> {
    let lines: Vec<_> = text.match_indices('\n').map(|(i, _)| i).collect();
    let location = |r: &Range<usize>| Span {
        bytes: r.clone(),
        line: 1 + lines.partition_point(|&n| n < r.start),
    };
    let events: Vec<_> = Parser::new_ext(
        text,
        Options::ENABLE_YAML_STYLE_METADATA_BLOCKS | Options::ENABLE_STRIKETHROUGH,
    )
    .into_offset_iter()
    .collect();
    let mut tokens = events.as_slice();
    let mut book = Runbook::default();
    let mut slugger = Slugger::default();
    let mut ancestors: Vec<usize> = vec![];
    while !tokens.is_empty() {
        let block = take(&mut tokens);
        let (event, range) = &block[0];
        let span = location(range);
        match event {
            Event::Start(Tag::MetadataBlock(_)) => book.params = metadata(&plain(block), &span)?,
            Event::Start(Tag::Heading { level, .. }) => {
                let level = *level as usize;
                while ancestors
                    .last()
                    .is_some_and(|&i| book.sections[i].level >= level)
                {
                    ancestors.pop();
                }
                let title = plain(block);
                let section = Section {
                    id: JobId(slugger.slug(&title)),
                    title,
                    level,
                    parent: ancestors.last().copied(),
                    span,
                    blocks: vec![],
                    dependencies: vec![],
                    outputs: vec![],
                };
                ancestors.push(book.sections.len());
                book.sections.push(section);
            }
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) => {
                let shell = match info.trim() {
                    "sh run" => Shell::Sh,
                    "bash run" => Shell::Bash,
                    _ => continue,
                };
                let section = book
                    .sections
                    .last_mut()
                    .ok_or_else(|| span.error("run fence needs a heading"))?;
                section.blocks.push(Block {
                    shell,
                    script: plain(block),
                    span,
                });
            }
            Event::Start(Tag::Paragraph) => {
                let raw = text[range.clone()].trim();
                let Some(label) = raw
                    .lines()
                    .map(str::trim)
                    .find(|l| matches!(*l, DEPENDS | PRODUCES | "For each:"))
                else {
                    continue;
                };
                if label == "For each:" {
                    return Err(span.error("For each: is reserved for v2"));
                }
                if raw != label {
                    return Err(span.error(format!("{label} must be a standalone paragraph")));
                }
                let section = book
                    .sections
                    .last_mut()
                    .ok_or_else(|| span.error("declaration needs a heading"))?;
                let entries = if label == DEPENDS {
                    &mut section.dependencies
                } else {
                    &mut section.outputs
                };
                if !entries.is_empty() {
                    return Err(span.error(format!("repeated {label}")));
                }
                if !matches!(tokens.first(), Some((Event::Start(Tag::List(None)), _))) {
                    return Err(span.error(format!("{label} requires a bullet list")));
                }
                let list = take(&mut tokens);
                *entries = declaration(label, &list[1..list.len() - 1], &location)?;
            }
            _ => {}
        }
    }
    Ok(book)
}
