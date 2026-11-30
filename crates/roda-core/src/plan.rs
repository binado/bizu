use crate::runbook::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Component, Path, PathBuf},
};

#[derive(Clone, Debug)]
pub struct Job {
    pub id: JobId,
    pub span: Span,
    pub blocks: Vec<Block>,
    pub outputs: Vec<PathBuf>,
}

#[derive(Debug)]
pub struct Plan {
    pub params: Params,
    /// Selected jobs in document order.
    pub jobs: Vec<Job>,
    /// Explicit prerequisites, expanded to executable sections.
    pub edges: BTreeSet<(JobId, JobId)>,
    pub selectable: Vec<JobId>,
}

fn output(decl: &Declaration, params: &Params) -> Result<PathBuf, Error> {
    let mut rest = decl.value.as_str();
    let mut value = String::new();
    if decl.template {
        while let Some((prefix, tail)) = rest.split_once('{') {
            let (name, suffix) = tail
                .split_once('}')
                .ok_or_else(|| decl.span.error("unclosed parameter placeholder"))?;
            value.push_str(prefix);
            value.push_str(
                params
                    .get(name)
                    .ok_or_else(|| decl.span.error(format!("unknown parameter {name}")))?,
            );
            rest = suffix;
        }
    }
    value.push_str(rest);
    let mut path = PathBuf::new();
    for component in Path::new(&value).components() {
        match component {
            Component::Normal(name) => path.push(name),
            Component::CurDir => (),
            Component::ParentDir if path.pop() => (),
            _ => {
                return Err(decl
                    .span
                    .error(format!("output outside document directory: {value}")));
            }
        }
    }
    if path.as_os_str().is_empty()
        || path.starts_with(".roda")
        || value.contains("://")
        || value.starts_with('#')
        || value.ends_with('/')
    {
        return Err(decl
            .span
            .error(format!("expected a document-relative output file: {value}")));
    }
    Ok(path)
}

struct Graph<'a> {
    sections: &'a [Section],
    children: Vec<Vec<usize>>,
    links: Vec<Vec<(usize, &'a Span)>>,
    visiting: BTreeSet<usize>,
    // Each target expands to the executable jobs that a consumer must wait for.
    expanded: Vec<Option<BTreeSet<usize>>>,
    edges: BTreeSet<(usize, usize)>,
}

impl Graph<'_> {
    fn expand(&mut self, i: usize, source: &Span) -> Result<BTreeSet<usize>, Error> {
        if let Some(jobs) = &self.expanded[i] {
            return Ok(jobs.clone());
        }
        let section = &self.sections[i];
        if !self.visiting.insert(i) {
            return Err(source.error(format!("dependency cycle through #{}", section.id)));
        }
        let mut jobs = BTreeSet::new();
        for child in self.children[i].clone() {
            jobs.extend(self.expand(child, &section.span)?);
        }
        if !jobs.is_empty() {
            if !section.blocks.is_empty() {
                return Err(section.blocks[0]
                    .span
                    .error("run fence mixed with runnable descendants"));
            }
            if let Some(dep) = section.dependencies.first() {
                return Err(dep
                    .span
                    .error("structural group cannot declare dependencies"));
            }
        }
        for (target, span) in self.links[i].clone() {
            let upstream = self.expand(target, span)?;
            if upstream.is_empty() {
                return Err(span.error(format!(
                    "heading #{} is not selectable",
                    self.sections[target].id
                )));
            }
            jobs.extend(upstream);
        }
        if !section.blocks.is_empty() {
            self.edges.extend(jobs.iter().map(|&dep| (dep, i)));
            jobs = BTreeSet::from([i]);
        }
        self.visiting.remove(&i);
        self.expanded[i] = Some(jobs.clone());
        Ok(jobs)
    }
}

/// Validate the entire document, then select the target and its transitive prerequisites.
pub fn plan(book: &Runbook, fragment: Option<&str>, overrides: &Params) -> Result<Plan, Error> {
    let start = Span {
        bytes: 0..0,
        line: 1,
    };
    let mut params = book.params.clone();
    for (name, value) in overrides {
        *params
            .get_mut(name)
            .ok_or_else(|| start.error(format!("unknown parameter {name}")))? = value.clone();
    }
    let sections = &book.sections;
    let n = sections.len();
    let ids: BTreeMap<_, _> = sections
        .iter()
        .enumerate()
        .map(|(i, s)| (s.id.0.as_str(), i))
        .collect();
    let mut graph = Graph {
        sections,
        children: vec![vec![]; n],
        links: vec![vec![]; n],
        visiting: BTreeSet::new(),
        expanded: vec![None; n],
        edges: BTreeSet::new(),
    };
    let mut outputs: BTreeMap<PathBuf, &JobId> = BTreeMap::new();
    let mut jobs = vec![];
    for (i, section) in sections.iter().enumerate() {
        if let Some(parent) = section.parent {
            graph.children[parent].push(i);
        }
        for dep in &section.dependencies {
            let &target = ids
                .get(dep.value.as_str())
                .ok_or_else(|| dep.span.error(format!("unknown heading #{}", dep.value)))?;
            let mut ancestor = section.parent;
            while let Some(parent) = ancestor {
                if parent == target {
                    return Err(dep.span.error("dependency on enclosing group"));
                }
                ancestor = sections[parent].parent;
            }
            graph.links[i].push((target, &dep.span));
        }
        let mut paths = vec![];
        for decl in &section.outputs {
            if section.blocks.is_empty() {
                return Err(decl.span.error("Produces: requires a run fence"));
            }
            let path = output(decl, &params)?;
            if let Some((other, owner)) = outputs
                .iter()
                .find(|(other, _)| path.starts_with(other) || other.starts_with(&path))
            {
                return Err(decl.span.error(format!(
                    "output {} conflicts with {} already declared by #{owner}",
                    path.display(),
                    other.display()
                )));
            }
            outputs.insert(path.clone(), &section.id);
            paths.push(path);
        }
        if !section.blocks.is_empty() {
            jobs.push((
                i,
                Job {
                    id: section.id.clone(),
                    span: section.span.clone(),
                    blocks: section.blocks.clone(),
                    outputs: paths,
                },
            ));
        }
    }
    let mut selectable = vec![];
    for (i, s) in sections.iter().enumerate() {
        if !graph.expand(i, &s.span)?.is_empty() {
            selectable.push(s.id.clone());
        }
    }
    let mut selected = BTreeSet::new();
    if let Some(id) = fragment {
        let &i = ids
            .get(id)
            .ok_or_else(|| start.error(format!("unknown heading #{id}")))?;
        let mut todo: Vec<_> = graph.expand(i, &sections[i].span)?.into_iter().collect();
        if todo.is_empty() {
            return Err(sections[i].span.error("heading is not selectable"));
        }
        while let Some(i) = todo.pop() {
            if selected.insert(i) {
                todo.extend(
                    graph
                        .edges
                        .iter()
                        .filter(|(_, to)| *to == i)
                        .map(|(from, _)| *from),
                );
            }
        }
    } else {
        selected.extend(jobs.iter().map(|(i, _)| i));
    }
    let edges = graph
        .edges
        .into_iter()
        .filter(|(_, to)| selected.contains(to))
        .map(|(from, to)| (sections[from].id.clone(), sections[to].id.clone()))
        .collect();
    Ok(Plan {
        params,
        edges,
        selectable,
        jobs: jobs
            .into_iter()
            .filter(|(i, _)| selected.contains(i))
            .map(|(_, job)| job)
            .collect(),
    })
}
