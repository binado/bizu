use crate::{cli::ListOptions, description};
use anyhow::Result;
use ensaio_dag::{Plan, Runbook, Section};
use rustix::termios::tcgetwinsize;
use serde_json::{Value, json};
use std::{
    borrow::Cow,
    env,
    io::{self, IsTerminal, Write},
    ops::Range,
};
use textwrap::{Options, WordSplitter, core::display_width};

pub fn list(book: &Runbook, plan: &Plan, path: &str, options: &ListOptions) -> Result<()> {
    let tree = TaskTree::new(book, plan, options.depth.unwrap_or(usize::MAX));
    let location_path = options.verbose.then_some(path);
    let written = if options.json {
        let json = serde_json::to_string_pretty(&tree.json_children(tree.root(), location_path))?;
        writeln!(io::stdout().lock(), "{json}")
    } else {
        print_tree(&tree, location_path, &mut io::stdout().lock())
    };
    match written {
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        written => Ok(written?),
    }
}

struct TaskTree<'a> {
    sections: &'a [Section],
    children: Vec<Vec<usize>>,
    visible: Vec<usize>,
}

impl<'a> TaskTree<'a> {
    fn new(book: &'a Runbook, plan: &Plan, max_depth: usize) -> Self {
        let sections = book.sections();
        let root = sections.len();
        let mut children = vec![Vec::new(); root + 1];
        let mut depths = vec![0; root];
        let mut visible = Vec::new();
        for (index, section) in sections.iter().enumerate() {
            let parent = section.parent_index();
            let depth = parent.map_or(0, |parent| depths[parent] + 1);
            depths[index] = depth;
            if depth <= max_depth && plan.selectable().contains(section.id()) {
                children[parent.unwrap_or(root)].push(index);
                visible.push(index);
            }
        }
        Self {
            sections,
            children,
            visible,
        }
    }

    fn root(&self) -> usize {
        self.sections.len()
    }

    fn json_children(&self, parent: usize, location_path: Option<&str>) -> Vec<Value> {
        self.children[parent]
            .iter()
            .map(|&index| {
                let section = &self.sections[index];
                let mut task = json!({
                    "title": section.title(),
                    "fragment": format!("#{}", section.id()),
                    "description": section.description().map(description::first_sentence),
                    "dependencies": dependencies(section),
                    "children": self.json_children(index, location_path),
                });
                if let Some(path) = location_path {
                    task["location"] = json!({ "path": path, "line": section.line().number() });
                }
                task
            })
            .collect()
    }
}

fn dependencies(section: &Section) -> Vec<String> {
    section.dependencies().map(|id| format!("#{id}")).collect()
}

fn print_tree(
    tree: &TaskTree<'_>,
    location_path: Option<&str>,
    out: &mut impl Write,
) -> io::Result<()> {
    let stdout = io::stdout();
    let terminal = stdout.is_terminal();
    let width = terminal
        .then(|| tcgetwinsize(&stdout).ok())
        .flatten()
        .map(|size| usize::from(size.ws_col));
    let color = terminal
        && !env::var_os("NO_COLOR").is_some_and(|value| !value.is_empty())
        && !env::var_os("TERM").is_some_and(|value| value == "dumb");
    let (highlight, dim, italic, reset) = if color {
        ("\x1b[1;35m", "\x1b[2m", "\x1b[2;3m", "\x1b[0m")
    } else {
        ("", "", "", "")
    };
    let output = ListOutput { width, dim, reset };

    let root = tree.root();
    let mut prefixes = vec![String::new(); root + 1];
    for &index in &tree.visible {
        let section = &tree.sections[index];
        let parent = section.parent_index().unwrap_or(root);
        let prefix = &prefixes[parent];
        let siblings = &tree.children[parent];
        let (branch, continuation) = if parent == root {
            ("", "  ")
        } else if siblings.last() == Some(&index) {
            ("└─ ", "   ")
        } else {
            ("├─ ", "│  ")
        };
        if siblings.first() != Some(&index) {
            if parent == root {
                writeln!(out)?;
            } else {
                writeln!(out, "{dim}{prefix}│{reset}")?;
            }
        }

        let title_prefix = format!("{prefix}{branch}");
        let detail_prefix = format!("{prefix}{continuation}");
        let title_continuation = if parent == root { "" } else { &detail_prefix };
        let id = section.id();
        let location = location_path
            .map(|path| format!("  {path}:{}", section.line().number()))
            .unwrap_or_default();
        let target = format!("  #{id}{location}");
        output.line(
            out,
            &title_prefix,
            title_continuation,
            &[(highlight, section.title()), (dim, &target)],
        )?;

        if let Some(text) = section.description() {
            output.line(
                out,
                &detail_prefix,
                &detail_prefix,
                &[("", description::first_sentence(text))],
            )?;
        }
        let dependencies = dependencies(section);
        if !dependencies.is_empty() {
            output.line(
                out,
                &detail_prefix,
                &detail_prefix,
                &[
                    (italic, "Depends on"),
                    ("", " "),
                    (dim, &dependencies.join(", ")),
                ],
            )?;
        }
        prefixes[index] = detail_prefix;
    }
    Ok(())
}

struct ListOutput {
    width: Option<usize>,
    dim: &'static str,
    reset: &'static str,
}

impl ListOutput {
    fn line(
        &self,
        out: &mut impl Write,
        prefix: &str,
        continuation: &str,
        parts: &[(&str, &str)],
    ) -> io::Result<()> {
        let text: String = parts.iter().map(|(_, text)| *text).collect();
        let content_width = self
            .width
            .and_then(|columns| columns.checked_sub(display_width(prefix)));
        for (index, Range { start, end }) in
            wrapped_ranges(&text, content_width).into_iter().enumerate()
        {
            let guide = if index == 0 { prefix } else { continuation };
            let mut rendered = format!("{}{guide}{}", self.dim, self.reset);
            let mut part_start = 0;
            for &(style, part) in parts {
                let part_end = part_start + part.len();
                let from = start.max(part_start);
                let to = end.min(part_end);
                if from < to {
                    rendered.push_str(style);
                    rendered.push_str(&part[from - part_start..to - part_start]);
                    if !style.is_empty() {
                        rendered.push_str(self.reset);
                    }
                }
                part_start = part_end;
            }
            writeln!(out, "{rendered}")?;
        }
        Ok(())
    }
}

/// Byte ranges of `text` for each wrapped line. Words longer than `width` stay
/// whole so fragments remain copyable. Falls back to a single unwrapped line
/// when no width applies or the wrapper did not return slices of `text`.
fn wrapped_ranges(text: &str, width: Option<usize>) -> Vec<Range<usize>> {
    let unwrapped = std::iter::once(0..text.len()).collect::<Vec<_>>();
    let Some(width) = width.filter(|&width| width >= 2) else {
        return unwrapped;
    };
    let options = Options::new(width)
        .word_splitter(WordSplitter::NoHyphenation)
        .break_words(false);
    textwrap::wrap(text, options)
        .iter()
        .map(|line| match line {
            Cow::Borrowed(slice) => {
                let start = (slice.as_ptr() as usize).checked_sub(text.as_ptr() as usize)?;
                let end = start + slice.len();
                text.get(start..end).map(|_| start..end)
            }
            Cow::Owned(_) => None,
        })
        .collect::<Option<Vec<_>>>()
        .unwrap_or(unwrapped)
}
