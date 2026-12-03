use crate::{
    error::{Error, ErrorKind, Label},
    runbook::{
        Block, Dependency, HeadingId, Line, OutputDecl, OutputTemplate, Params, Runbook, Section,
        Shell,
    },
    slugger::Slugger,
};
use pulldown_cmark::{CodeBlockKind, Event, MetadataBlockKind, Options, Parser, Tag};
use serde_json::Value;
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

/// The YAML frontmatter and the offset where the body starts. Only an opening `---` at byte 0
/// counts. Apply the option to this pass alone, because it also matches blocks later in a document.
fn frontmatter(text: &str) -> Option<(String, usize)> {
    let mut events =
        Parser::new_ext(text, Options::ENABLE_YAML_STYLE_METADATA_BLOCKS).into_offset_iter();
    let (Event::Start(Tag::MetadataBlock(MetadataBlockKind::YamlStyle)), range) = events.next()?
    else {
        return None;
    };
    if range.start != 0 {
        return None;
    }
    let yaml = events
        .map_while(|(event, _)| match event {
            Event::Text(t) => Some(t.into_string()),
            _ => None,
        })
        .collect();
    Some((yaml, range.end))
}

fn metadata(text: &str) -> Result<Params, Error> {
    let line = Line(1);
    let options = serde_saphyr::options! { strict_booleans: true };
    let doc: Value = serde_saphyr::from_str_with_options(text, options)
        .map_err(|e| line.error(ErrorKind::Yaml(e.without_snippet().to_string())))?;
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

fn parse_fence_header(info: &str, line: Line) -> Result<Option<Shell>, Error> {
    let mut parts = info.split_whitespace();
    let Some(cmd) = parts.next() else {
        return Ok(None);
    };
    let shell = match cmd {
        "sh" => Shell::Sh,
        "bash" => Shell::Bash,
        _ => return Ok(None),
    };
    let mut skip = None;
    for opt in parts {
        let Some((key, value)) = opt.split_once('=') else {
            return Err(line.error(ErrorKind::InvalidFenceOption(opt.to_owned())));
        };
        match key {
            "skip" => {
                if skip.is_some() {
                    return Err(line.error(ErrorKind::RepeatedFenceOption(key.to_owned())));
                }
                let parsed = match value {
                    "true" => true,
                    "false" => false,
                    _ => return Err(line.error(ErrorKind::InvalidFenceOption(opt.to_owned()))),
                };
                skip = Some(parsed);
            }
            _ => return Err(line.error(ErrorKind::UnknownFenceOption(key.to_owned()))),
        }
    }
    if skip == Some(true) {
        return Ok(None);
    }
    Ok(Some(shell))
}

/// Read top-level method sections. Non-shell fences and `skip=true` fences are documentation.
pub fn parse(text: &str) -> Result<Runbook, Error> {
    let (yaml, body_start) = match frontmatter(text) {
        Some((yaml, end)) => (Some(yaml), end),
        None => (None, 0),
    };
    let newlines: Vec<_> = text.match_indices('\n').map(|(i, _)| i).collect();
    let line_at = |r: &Range<usize>| Line(1 + newlines.partition_point(|&n| n < r.start));
    let events: Vec<_> = Parser::new_ext(&text[body_start..], Options::ENABLE_STRIKETHROUGH)
        .into_offset_iter()
        .map(|(event, r)| (event, r.start + body_start..r.end + body_start))
        .collect();
    let mut tokens = events.as_slice();
    let mut book = Runbook {
        params: yaml
            .as_deref()
            .map(metadata)
            .transpose()?
            .unwrap_or_default(),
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
                let Some(shell) = parse_fence_header(info, line)? else {
                    continue;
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
                let raw = text[range.clone()].trim();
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
