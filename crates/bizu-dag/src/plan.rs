use crate::{
    HeadingId,
    config::{Layer, Override, Resolved, resolve},
    error::{Error, ErrorKind},
    runbook::{Block, Line, Params, Runbook, Section},
};
use bizu_exec::{Cmd, Env, Step};
use dagr::{Dag, Node, WouldCycle};
use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroU32,
    path::{Path, PathBuf},
};

/// Where `bizu run` writes each job's resolved config, from the document directory.
pub const CONFIG_DIR: &str = ".bizu/config";

/// The position of a job in the [`Plan`] that issued it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct JobIndex(Node);

#[derive(Clone, Debug)]
pub struct Job {
    pub id: HeadingId,
    pub line: Line,
    pub blocks: Vec<Block>,
    /// CPUs the job reserves: the most that any of its fences asks for.
    pub cpus: NonZeroU32,
    /// The `Config:` fences of the job's section and its ancestors, outermost first.
    pub layers: Vec<Layer>,
}

impl Job {
    fn new(sections: &[Section], index: usize) -> Self {
        let section = &sections[index];
        let mut layers: Vec<Layer> =
            std::iter::successors(Some(section), |s| s.parent.map(|p| &sections[p]))
                .filter_map(|s| s.config.clone())
                .collect();
        layers.reverse();
        let mut blocks: Vec<Block> = vec![];
        for block in &section.blocks {
            if !blocks.last_mut().is_some_and(|last| last.join(block)) {
                blocks.push(block.clone());
            }
        }
        Self {
            id: section.id.clone(),
            line: section.line,
            cpus: blocks
                .iter()
                .map(|b| b.cpus)
                .max()
                .unwrap_or(NonZeroU32::MIN),
            blocks,
            layers,
        }
    }

    /// The file that holds the job's resolved config when it runs from `dir`, if it has one.
    pub fn config_path(&self, dir: &Path) -> Option<PathBuf> {
        let format = self.layers.last()?.format;
        Some(
            dir.join(CONFIG_DIR)
                .join(format!("{}.{}", self.id, format.extension())),
        )
    }
}

/// Selected jobs that include every prerequisite. Only [`plan`] builds one.
#[derive(Debug)]
pub struct Plan {
    params: Params,
    requires: Vec<String>,
    jobs: Vec<Job>,
    dag: Dag,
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
        self.jobs
            .iter()
            .enumerate()
            .map(|(i, j)| (JobIndex(Node::new(i)), j))
    }

    /// The job at an index that this plan issued.
    ///
    /// # Panics
    ///
    /// May panic for an index from another plan.
    pub fn job(&self, index: JobIndex) -> &Job {
        &self.jobs[index.0.index()]
    }

    /// Prerequisites of a job in this plan, expanded to executable sections, in plan order.
    ///
    /// # Panics
    ///
    /// May panic for an index from another plan.
    pub fn dependencies(&self, index: JobIndex) -> impl Iterator<Item = JobIndex> + '_ {
        self.dag.parents(index.0).map(JobIndex)
    }

    /// Prerequisite and consumer pairs, sorted by heading.
    pub fn edges(&self) -> Vec<(&HeadingId, &HeadingId)> {
        let mut edges: Vec<_> = self
            .jobs()
            .flat_map(|(index, job)| {
                self.dependencies(index)
                    .map(move |dep| (&self.job(dep).id, &job.id))
            })
            .collect();
        edges.sort();
        edges
    }

    /// The job's layers merged, then `overrides` over them, with references resolved against
    /// the parameters and the process environment. `None` when the job has no `Config:` layer.
    ///
    /// # Panics
    ///
    /// May panic for an index from another plan.
    pub fn config(
        &self,
        index: JobIndex,
        overrides: &[Override],
    ) -> Result<Option<Resolved>, Error> {
        let job = self.job(index);
        resolve(&job.layers, overrides, &self.params).map_err(|source| Error::Config {
            id: job.id.clone(),
            source,
        })
    }

    /// One step per job, in the order of [`jobs`](Self::jobs), and the graph of prerequisites
    /// whose node `i` is step `i`. Each fence runs in `dir` with the parameters set over the
    /// inherited environment, and `KNF_CONFIG_PATH` set to [`Job::config_path`] when the job
    /// has a config.
    pub fn steps(&self, dir: &Path) -> (Vec<Step>, &Dag) {
        let env: Vec<_> = self
            .params
            .iter()
            .map(|(k, v)| (k.into(), v.into()))
            .collect();
        let steps = self
            .jobs
            .iter()
            .map(|job| {
                let mut env = env.clone();
                if let Some(path) = job.config_path(dir) {
                    env.push(("KNF_CONFIG_PATH".into(), path.into()));
                }
                job.blocks
                    .iter()
                    .fold(Step::new(dir).env(Env::Inherit(env)), |step, block| {
                        step.command(Cmd::Script {
                            interpreter: block.language.interpreter(),
                            body: block.script.clone(),
                            name: block.name(),
                        })
                    })
            })
            .collect();
        (steps, &self.dag)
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
    let cycle = |WouldCycle { child, .. }: WouldCycle| {
        let section = &sections[child.index()];
        section.line.error(ErrorKind::Cycle(section.id.clone()))
    };
    let all = Dag::from_edges(
        n,
        graph
            .edges
            .iter()
            .map(|&(a, b)| (Node::new(a), Node::new(b))),
    )
    .map_err(cycle)?;
    let selected: BTreeSet<Node> = if let Some(id) = fragment {
        let &i = ids
            .get(id)
            .ok_or_else(|| Error::UnknownTarget(id.to_owned()))?;
        let targets = graph.expand(i, sections[i].line)?;
        if targets.is_empty() {
            return Err(sections[i]
                .line
                .error(ErrorKind::NotSelectable(sections[i].id.clone())));
        }
        all.ancestors(targets.into_iter().map(Node::new))
    } else {
        sections
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.blocks.is_empty())
            .map(|(i, _)| Node::new(i))
            .collect()
    };
    let (dag, positions) = all.subgraph(selected);
    let jobs = positions
        .iter()
        .map(|node| Job::new(sections, node.index()))
        .collect();
    Ok(Plan {
        params,
        requires: book.requires.clone(),
        jobs,
        dag,
        selectable,
    })
}
