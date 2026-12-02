//! Path classes: the copies of one file in many places, counted as one path. §FS-analysis.8

use crate::validation;
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// One `PATTERN=NAME`: the leading components the pattern matches are counted as NAME.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Class {
    pattern: String,
    name: String,
}

impl Class {
    /// Refuse anything but a component glob and a literal repository-relative name.
    pub fn parse(spec: &str) -> Result<Self> {
        let (pattern, name) = spec
            .split_once('=')
            .with_context(|| format!("path class {spec:?} is not PATTERN=NAME"))?;
        validation::relative_path(pattern)
            .with_context(|| format!("path class pattern {pattern:?}"))?;
        ensure!(
            !pattern.contains("**") && !pattern.contains(['[', ']', '{', '}']),
            "path class pattern {pattern:?}: only * and ? within one component are supported"
        );
        validation::relative_path(name).with_context(|| format!("path class name {name:?}"))?;
        ensure!(
            !name.contains(['*', '?']),
            "path class name {name:?} must be a literal path"
        );
        Ok(Self {
            pattern: pattern.into(),
            name: name.into(),
        })
    }

    /// The path as counted when the pattern matches its leading components.
    fn fold(&self, path: &str) -> Option<String> {
        let mut parts = path.split('/');
        for glob in self.pattern.split('/') {
            if !matches(glob, parts.next()?) {
                return None;
            }
        }
        let rest: Vec<_> = parts.collect();
        Some(if rest.is_empty() {
            self.name.clone()
        } else {
            format!("{}/{}", self.name, rest.join("/"))
        })
    }
}

/// `*` matches any run of characters and `?` any one, within one component.
fn matches(glob: &str, text: &str) -> bool {
    let (glob, text): (Vec<char>, Vec<char>) = (glob.chars().collect(), text.chars().collect());
    let (mut g, mut t) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        match glob.get(g) {
            Some('*') => {
                star = Some((g, t));
                g += 1;
            }
            Some(c) if *c == '?' || *c == text[t] => {
                g += 1;
                t += 1;
            }
            _ => match star {
                Some((at, from)) => {
                    g = at + 1;
                    t = from + 1;
                    star = Some((at, from + 1));
                }
                None => return false,
            },
        }
    }
    glob[g..].iter().all(|c| *c == '*')
}

/// The classes a view counts with, in the order given; the first match wins.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Classes(Vec<Class>);

impl Classes {
    pub fn new(classes: Vec<Class>) -> Self {
        Self(classes)
    }

    pub fn parse(specs: &[String]) -> Result<Self> {
        specs
            .iter()
            .map(|spec| Class::parse(spec))
            .collect::<Result<_>>()
            .map(Self)
    }

    /// A tally of what each class folds, for one view.
    pub fn counter(&self) -> Counter<'_> {
        Counter {
            classes: self,
            folded: BTreeMap::new(),
        }
    }
}

/// Folds counted reads and remembers what each class folded. §FS-analysis.8
pub struct Counter<'c> {
    classes: &'c Classes,
    folded: BTreeMap<usize, (BTreeSet<String>, u64)>,
}

impl Counter<'_> {
    /// The path as counted: the first matching class's spelling, else the path. The
    /// spelling is never matched again.
    pub fn fold(&mut self, path: &str) -> String {
        for (index, class) in self.classes.0.iter().enumerate() {
            if let Some(counted) = class.fold(path) {
                let (paths, reads) = self.folded.entry(index).or_default();
                paths.insert(path.into());
                *reads += 1;
                return counted;
            }
        }
        path.into()
    }

    /// The output's `path_classes`: every class given, folded or not.
    pub fn report(&self) -> Vec<Folded> {
        let classes = self.classes.0.iter().enumerate();
        classes
            .map(|(index, class)| {
                let (paths, reads) = self
                    .folded
                    .get(&index)
                    .map_or((0, 0), |(paths, reads)| (paths.len(), *reads));
                Folded {
                    pattern: class.pattern.clone(),
                    name: class.name.clone(),
                    paths,
                    reads,
                }
            })
            .collect()
    }
}

/// One class in a view's output: the distinct paths and counted reads it folded.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Folded {
    pub pattern: String,
    pub name: String,
    pub paths: usize,
    pub reads: u64,
}
