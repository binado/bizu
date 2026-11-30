use crate::{
    error::{Error, ErrorKind, Label},
    runbook::{
        Block, Dependency, HeadingId, Line, OutputDecl, OutputTemplate, Params, Runbook, Section,
        Shell,
    },
};
use github_slugger::Slugger;
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag};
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

/// Split YAML frontmatter from the document body. Only an opening `---` at byte 0 counts, so
/// later thematic breaks stay in the body.
fn split_frontmatter(text: &str) -> (Option<&str>, &str) {
    let mut lines = text.split_inclusive('\n');
    let Some(open) = lines.next().filter(|l| l.trim_end() == "---") else {
        return (None, text);
    };
    let mut end = open.len();
    for (i, line) in lines.enumerate() {
        let closes = matches!(line.trim_end(), "---" | "...");
        if closes {
            return (Some(&text[open.len()..end]), &text[end + line.len()..]);
        }
        // A blank line after the opening marker makes it a thematic break.
        if i == 0 && line.trim().is_empty() {
            break;
        }
        end += line.len();
    }
    (None, text)
}

fn metadata(text: &str) -> Result<Params, Error> {
    let line = Line(1);
    let doc: Value =
        serde_yaml_ng::from_str(text).map_err(|e| line.error(ErrorKind::Yaml(e.to_string())))?;
    let mut params = Params::new();
    for key in ["matrix", "loop"] {
        if doc.get(key).is_some() || doc.get("roda").and_then(|r| r.get(key)).is_some() {
            return Err(line.error(ErrorKind::Reserved(key)));
        }
    }
    let Some(roda) = doc.get("roda") else {
        return Ok(params);
    };
    let roda = roda
        .as_mapping()
        .ok_or_else(|| line.error(ErrorKind::ExpectedMapping("roda")))?;
    if let Some(values) = roda.get("params") {
        for (key, val) in values
            .as_mapping()
            .ok_or_else(|| line.error(ErrorKind::ExpectedMapping("params")))?
        {
            let name = key.as_str().unwrap_or_default();
            if name.is_empty()
                || !name.bytes().enumerate().all(|(i, b)| {
                    b == b'_' || b.is_ascii_alphabetic() || (i > 0 && b.is_ascii_digit())
                })
            {
                return Err(line.error(ErrorKind::InvalidParameterName(format!("{key:?}"))));
            }
            let val = val
                .as_str()
                .ok_or_else(|| line.error(ErrorKind::NonStringParameter(name.to_owned())))?;
            params.insert(name.to_owned(), val.to_owned());
        }
    }
    Ok(params)
}

/// Build one declaration from the inline content of each list item.
fn declarations<T>(
    mut items: &[Token],
    line_at: &impl Fn(&Range<usize>) -> Line,
    build: impl Fn(&[Token], Line) -> Result<T, Error>,
) -> Result<Vec<T>, Error> {
    let mut entries = vec![];
    while !items.is_empty() {
        let item = take(&mut items);
        let line = line_at(&item[0].1);
        let mut content = &item[1..item.len() - 1];
        if matches!(content.first(), Some((Event::Start(Tag::Paragraph), _))) {
            let paragraph = take(&mut content);
            if !content.is_empty() {
                return Err(line.error(ErrorKind::ExtraItemContent));
            }
            content = &paragraph[1..paragraph.len() - 1];
        }
        entries.push(build(content, line)?);
    }
    Ok(entries)
}

/// The destination of a link that is the only content of its item.
fn sole_link<'a>(mut content: &'a [Token<'_>], label: Label, line: Line) -> Result<&'a str, Error> {
    let Some((Event::Start(Tag::Link { dest_url, .. }), _)) = content.first() else {
        return Err(line.error(ErrorKind::InvalidItem(label)));
    };
    take(&mut content);
    if !content.is_empty() {
        return Err(line.error(ErrorKind::ExpectedOneLink));
    }
    Ok(dest_url)
}

fn dependency(content: &[Token], line: Line) -> Result<Dependency, Error> {
    let target = sole_link(content, Label::DependsOn, line)?
        .strip_prefix('#')
        .filter(|s| !s.is_empty())
        .ok_or_else(|| line.error(ErrorKind::ExpectedHeadingLink))?;
    Ok(Dependency {
        target: HeadingId::new(target),
        line,
    })
}

fn output(content: &[Token], line: Line) -> Result<OutputDecl, Error> {
    let path = match content {
        [(Event::Code(path), _)] => OutputTemplate::Template(path.to_string()),
        _ => OutputTemplate::Literal(sole_link(content, Label::Produces, line)?.to_owned()),
    };
    Ok(OutputDecl { path, line })
}

/// Read top-level method sections. Quoted examples and unmarked fences are documentation.
pub fn parse(text: &str) -> Result<Runbook, Error> {
    let (frontmatter, body) = split_frontmatter(text);
    let first_line = 1 + text[..text.len() - body.len()].matches('\n').count();
    let newlines: Vec<_> = body.match_indices('\n').map(|(i, _)| i).collect();
    let line_at = |r: &Range<usize>| Line(first_line + newlines.partition_point(|&n| n < r.start));
    let events: Vec<_> = Parser::new_ext(body, Options::ENABLE_STRIKETHROUGH)
        .into_offset_iter()
        .collect();
    let mut tokens = events.as_slice();
    let mut book = Runbook {
        params: frontmatter.map(metadata).transpose()?.unwrap_or_default(),
        sections: vec![],
    };
    let mut slugger = Slugger::default();
    let mut ancestors: Vec<usize> = vec![];
    while !tokens.is_empty() {
        let block = take(&mut tokens);
        let (event, range) = &block[0];
        let line = line_at(range);
        match event {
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
                    id: HeadingId::new(slugger.slug(&title)),
                    title,
                    level,
                    parent: ancestors.last().copied(),
                    line,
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
                    .ok_or_else(|| line.error(ErrorKind::FenceWithoutHeading))?;
                section.blocks.push(Block {
                    shell,
                    script: plain(block),
                    line,
                });
            }
            Event::Start(Tag::Paragraph) => {
                const FOR_EACH: &str = "For each:";
                let raw = body[range.clone()].trim();
                let mut lines = raw.lines().map(str::trim);
                let label = lines.find_map(|l| match l {
                    FOR_EACH => Some(None),
                    l => [Label::DependsOn, Label::Produces]
                        .into_iter()
                        .find(|label| label.as_str() == l)
                        .map(Some),
                });
                let label = match label {
                    None => continue,
                    Some(None) => return Err(line.error(ErrorKind::Reserved(FOR_EACH))),
                    Some(Some(label)) => label,
                };
                if raw != label.as_str() {
                    return Err(line.error(ErrorKind::LabelNotStandalone(label)));
                }
                let section = book
                    .sections
                    .last_mut()
                    .ok_or_else(|| line.error(ErrorKind::DeclarationWithoutHeading))?;
                let repeated = match label {
                    Label::DependsOn => !section.dependencies.is_empty(),
                    Label::Produces => !section.outputs.is_empty(),
                };
                if repeated {
                    return Err(line.error(ErrorKind::RepeatedLabel(label)));
                }
                if !matches!(tokens.first(), Some((Event::Start(Tag::List(None)), _))) {
                    return Err(line.error(ErrorKind::ExpectedBulletList(label)));
                }
                let list = take(&mut tokens);
                let items = &list[1..list.len() - 1];
                match label {
                    Label::DependsOn => {
                        section.dependencies = declarations(items, &line_at, dependency)?;
                    }
                    Label::Produces => section.outputs = declarations(items, &line_at, output)?,
                }
            }
            _ => {}
        }
    }
    Ok(book)
}
