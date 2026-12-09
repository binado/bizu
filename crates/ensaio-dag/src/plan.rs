use crate::{
    HeadingId,
    error::{Error, ErrorKind},
    runbook::{Block, Line, Params, Runbook, Section},
};
use ensaio_exec::{Cmd, Env, Step};
use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroU32,
    path::Path,
};

/// The position of a job in the [`Plan`] that issued it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct JobIndex(usize);

#[derive(Clone, Debug)]
pub struct Job {
    pub id: HeadingId,
    pub line: Line,
    pub blocks: Vec<Block>,
    /// CPUs the job reserves: the most that any of its fences asks for.
    pub cpus: NonZeroU32,
    /// Prerequisites in the same plan, expanded to executable sections.
    pub dependencies: Vec<JobIndex>,
}

/// Selected jobs that include every prerequisite. Only [`plan`] builds one.
#[derive(Debug)]
pub struct Plan {
    params: Params,
    requires: Vec<String>,
    jobs: Vec<Job>,
    selectable: Vec<HeadingId>,
}

impl Plan {
    pub fn params(&self) -> &Params {
        &self.params
    }

    /// Commands the document needs on `PATH` before any job runs.
    pub fn requires(&self) -> &[String] {
        &self.requires
    }

    /// Selected jobs in document order.
    pub fn jobs(&self) -> impl Iterator<Item = (JobIndex, &Job)> {
        self.jobs.iter().enumerate().map(|(i, j)| (JobIndex(i), j))
    }

    /// The job at an index that this plan issued.
    ///
    /// # Panics
    ///
    /// May panic for an index from another plan.
    pub fn job(&self, index: JobIndex) -> &Job {
        &self.jobs[index.0]
    }

    /// Prerequisite and consumer pairs, sorted by heading.
    pub fn edges(&self) -> Vec<(&HeadingId, &HeadingId)> {
        let mut edges: Vec<_> = self
            .jobs
            .iter()
            .flat_map(|job| {
                job.dependencies
                    .iter()
                    .map(|&dep| (&self.job(dep).id, &job.id))
            })
            .collect();
        edges.sort();
        edges
    }

    /// One step per job, in the order of [`jobs`](Self::jobs), and the `(prerequisite,
    /// consumer)` pairs between them. Each fence runs in `dir` with the parameters set over the
    /// inherited environment.
    pub fn steps(&self, dir: &Path) -> (Vec<Step>, Vec<(usize, usize)>) {
        let env: Vec<_> = self
            .params
            .iter()
            .map(|(k, v)| (k.into(), v.into()))
            .collect();
        let steps = self
            .jobs
            .iter()
            .map(|job| {
                job.blocks.iter().fold(
                    Step::new(dir).env(Env::Inherit(env.clone())),
                    |step, block| {
                        step.command(Cmd::Script {
                            interpreter: block.interpreter.clone(),
                            body: block.script.clone(),
                            name: format!("fence at {}", block.line),
                        })
                    },
                )
            })
            .collect();
        let edges = self
            .jobs
            .iter()
            .enumerate()
            .flat_map(|(i, job)| job.dependencies.iter().map(move |dep| (dep.0, i)))
            .collect();
        (steps, edges)
    }

    /// Every heading in the document that can be a target.
    pub fn selectable(&self) -> &[HeadingId] {
        &self.selectable
    }
}

struct Graph<'a> {
    sections: &'a [Section],
    children: Vec<Vec<usize>>,
    links: Vec<Vec<(usize, Line)>>,
    visiting: BTreeSet<usize>,
    // Each target expands to the executable jobs that a consumer must wait for.
    expanded: Vec<Option<BTreeSet<usize>>>,
    edges: BTreeSet<(usize, usize)>,
}

impl Graph<'_> {
    fn expand(&mut self, i: usize, source: Line) -> Result<BTreeSet<usize>, Error> {
        if let Some(jobs) = &self.expanded[i] {
            return Ok(jobs.clone());
        }
        let section = &self.sections[i];
        if !self.visiting.insert(i) {
            return Err(source.error(ErrorKind::Cycle(section.id.clone())));
        }
        let mut jobs = BTreeSet::new();
        for child in self.children[i].clone() {
            jobs.extend(self.expand(child, section.line)?);
        }
        if !jobs.is_empty() {
            if !section.blocks.is_empty() {
                return Err(section.blocks[0].line.error(ErrorKind::MixedRunFence));
            }
            if let Some(dep) = section.dependencies.first() {
                return Err(dep.line.error(ErrorKind::GroupWithDependencies));
            }
        }
        for (target, line) in self.links[i].clone() {
            let upstream = self.expand(target, line)?;
            if upstream.is_empty() {
                return Err(line.error(ErrorKind::NotSelectable(self.sections[target].id.clone())));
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
#[allow(clippy::too_many_lines)] // splitting the selection walk is a larger refactor
#[allow(clippy::assigning_clones)] // the override replaces the stored string; `clone_from` only changes allocation
pub fn plan(book: &Runbook, fragment: Option<&str>, overrides: &Params) -> Result<Plan, Error> {
    let mut params = book.params.clone();
    for (name, value) in overrides {
        *params
            .get_mut(name)
            .ok_or_else(|| Error::UnknownOverride(name.clone()))? = value.clone();
    }
    let sections = &book.sections;
    let n = sections.len();
    let ids: BTreeMap<_, _> = sections
        .iter()
        .enumerate()
        .map(|(i, s)| (s.id.as_str(), i))
        .collect();
    let mut graph = Graph {
        sections,
        children: vec![vec![]; n],
        links: vec![vec![]; n],
        visiting: BTreeSet::new(),
        expanded: vec![None; n],
        edges: BTreeSet::new(),
    };
    for (i, section) in sections.iter().enumerate() {
        if let Some(parent) = section.parent {
            graph.children[parent].push(i);
        }
        for dep in &section.dependencies {
            let &target = ids.get(dep.target.as_str()).ok_or_else(|| {
                dep.line
                    .error(ErrorKind::UnknownHeading(dep.target.clone()))
            })?;
            let mut ancestor = section.parent;
            while let Some(parent) = ancestor {
                if parent == target {
                    return Err(dep.line.error(ErrorKind::EnclosingGroup));
                }
                ancestor = sections[parent].parent;
            }
            graph.links[i].push((target, dep.line));
        }
    }
    let mut selectable = vec![];
    for (i, s) in sections.iter().enumerate() {
        if !graph.expand(i, s.line)?.is_empty() {
            selectable.push(s.id.clone());
        }
    }
    let mut selected = BTreeSet::new();
    if let Some(id) = fragment {
        let &i = ids
            .get(id)
            .ok_or_else(|| Error::UnknownTarget(id.to_owned()))?;
        let mut todo: Vec<_> = graph.expand(i, sections[i].line)?.into_iter().collect();
        if todo.is_empty() {
            return Err(sections[i]
                .line
                .error(ErrorKind::NotSelectable(sections[i].id.clone())));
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
        selected.extend(
            sections
                .iter()
                .enumerate()
                .filter(|(_, s)| !s.blocks.is_empty())
                .map(|(i, _)| i),
        );
    }
    // Selection is closed over prerequisites, so every edge into it starts inside it.
    let positions: BTreeMap<usize, JobIndex> = selected
        .iter()
        .enumerate()
        .map(|(position, &i)| (i, JobIndex(position)))
        .collect();
    let mut dependencies: BTreeMap<usize, Vec<JobIndex>> = BTreeMap::new();
    for (from, to) in &graph.edges {
        if selected.contains(to) {
            dependencies.entry(*to).or_default().push(positions[from]);
        }
    }
    let jobs = selected
        .iter()
        .map(|&i| Job {
            id: sections[i].id.clone(),
            line: sections[i].line,
            blocks: sections[i].blocks.clone(),
            cpus: sections[i]
                .blocks
                .iter()
                .map(|b| b.cpus)
                .max()
                .unwrap_or(NonZeroU32::MIN),
            dependencies: dependencies.remove(&i).unwrap_or_default(),
        })
        .collect();
    Ok(Plan {
        params,
        requires: book.requires.clone(),
        jobs,
        selectable,
    })
}
