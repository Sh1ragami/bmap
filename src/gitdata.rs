use std::collections::{HashMap, HashSet};

use anyhow::Result;
use chrono::{DateTime, TimeZone, Utc};
use git2::{BranchType, Oid, Repository, Sort};
use globset::{Glob, GlobSet, GlobSetBuilder};

use crate::util::parse_since;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NodeId(pub usize);

#[derive(Clone, Debug)]
pub struct Node {
    pub oid: Oid,
    pub time: DateTime<Utc>,
    pub parents: Vec<Oid>,
    pub lane: usize,
    pub subject: String,
    pub author: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RefKind {
    LocalBranch,
    RemoteBranch,
    Tag,
}

#[derive(Clone, Debug)]
pub struct RefLabel {
    pub name: String,
    pub target: Oid,
    pub kind: RefKind,
    pub head: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Data {
    pub nodes: Vec<Node>,
    pub index_by_oid: HashMap<Oid, NodeId>,
    pub children: HashMap<Oid, Vec<Oid>>, // child edges for quick navigation
    pub labels_by_oid: HashMap<Oid, Vec<RefLabel>>,
    // max lanes can be recomputed; not stored to avoid unused field
}

#[derive(Clone, Debug, Default)]
pub struct Filters {
    pub since: Option<DateTime<Utc>>,
    pub author_globset: Option<GlobSet>,
    pub branch_globset: Option<GlobSet>,
    pub limit: usize,
}

pub fn compile_globset(pat: &str) -> Result<GlobSet> {
    let mut b = GlobSetBuilder::new();
    b.add(Glob::new(pat)?);
    Ok(b.build()?)
}

pub fn load(path: &str, since: Option<&str>, author: Option<&str>, branch: Option<&str>, limit: usize, _stale_days: u32) -> Result<(Data, Filters)> {
    let repo = Repository::discover(path)?;
    let head = repo.head().ok();
    let head_target = head
        .as_ref()
        .and_then(|h| h.target())
        .or_else(|| head.as_ref().and_then(|h| h.peel_to_commit().ok()).map(|c| c.id()));

    let since_dt = match since { Some(s) => Some(parse_since(s)?), None => None };

    let filters = Filters {
        since: since_dt,
        author_globset: author.map(|a| compile_globset(a)).transpose()?,
        branch_globset: branch.map(|b| compile_globset(b)).transpose()?,
        limit,
    };

    // Gather refs
    let mut labels_by_oid: HashMap<Oid, Vec<RefLabel>> = HashMap::new();
    let mut start_points: HashSet<Oid> = HashSet::new();

    // Local branches
    for br in repo.branches(Some(BranchType::Local))? {
        let (branch, _ty) = br?;
        let name = branch
            .name()
            .ok()
            .flatten()
            .map(|s| s.to_string())
            .unwrap_or_else(|| String::from("(invalid)"));
        if let Some(gs) = &filters.branch_globset {
            if !gs.is_match(&name) {
                continue;
            }
        }
        if let Some(oid) = branch.get().target() {
            start_points.insert(oid);
            let head = head_target.map(|h| h == oid).unwrap_or(false);
            labels_by_oid
                .entry(oid)
                .or_default()
                .push(RefLabel { name, target: oid, kind: RefKind::LocalBranch, head });
        }
    }

    // Remote branches (淡色扱い、start pointsには含めるがフィルタ適用)
    for br in repo.branches(Some(BranchType::Remote))? {
        let (branch, _ty) = br?;
        let name = branch
            .name()
            .ok()
            .flatten()
            .map(|s| s.to_string())
            .unwrap_or_else(|| String::from("(invalid)"));
        if let Some(gs) = &filters.branch_globset {
            if !gs.is_match(&name) {
                continue;
            }
        }
        if let Some(oid) = branch.get().target() {
            start_points.insert(oid);
            labels_by_oid
                .entry(oid)
                .or_default()
                .push(RefLabel { name, target: oid, kind: RefKind::RemoteBranch, head: false });
        }
    }

    // Tags
    for name in repo.tag_names(None)?.iter().flatten() {
        if let Ok(reference) = repo.find_reference(&format!("refs/tags/{}", name)) {
            if let Ok(obj) = reference.peel(git2::ObjectType::Commit) {
                let oid = obj.id();
            labels_by_oid
                .entry(oid)
                .or_default()
                .push(RefLabel { name: name.to_string(), target: oid, kind: RefKind::Tag, head: false });
            }
        }
    }

    // If no start points, default to HEAD
    if start_points.is_empty() {
        if let Some(oid) = head_target {
            start_points.insert(oid);
        }
    }

    // Revwalk with topo + time order
    let mut walk = repo.revwalk()?;
    walk.set_sorting(Sort::TOPOLOGICAL | Sort::TIME)?;
    for oid in start_points { walk.push(oid)?; }

    let mut nodes: Vec<Node> = Vec::new();
    let mut index_by_oid: HashMap<Oid, NodeId> = HashMap::new();
    let mut children: HashMap<Oid, Vec<Oid>> = HashMap::new();

    let mut count = 0usize;
    for oid_res in walk {
        if count >= filters.limit { break; }
        let oid = oid_res?;
        let commit = match repo.find_commit(oid) {
            Ok(c) => c,
            Err(_) => continue,
        };

        // since filter
        let ctime = commit.time();
        let ctime_utc = Utc.timestamp_opt(ctime.seconds(), 0).single().unwrap();
        if let Some(since_dt) = filters.since {
            if ctime_utc < since_dt { continue; }
        }
        // author filter
        if let Some(gs) = &filters.author_globset {
            let author = commit.author();
            let name = author.name().unwrap_or("");
            let email = author.email().unwrap_or("");
            let who = format!("{} <{}>", name, email);
            if !gs.is_match(&who) && !gs.is_match(name) {
                continue;
            }
        }

        let parents: Vec<Oid> = commit.parent_ids().collect();
        for p in &parents { children.entry(*p).or_default().push(oid); }
        let subject = commit.summary().unwrap_or("").to_string();
        let author = commit.author().name().unwrap_or("").to_string();

        index_by_oid.insert(oid, NodeId(nodes.len()));
        nodes.push(Node {
            oid,
            time: ctime_utc,
            parents,
            lane: 0,
            subject,
            author,
        });
        count += 1;
    }

    // Assign lanes
    let _ = crate::graph::assign_lanes(&mut nodes);

    Ok((Data { nodes, index_by_oid, children, labels_by_oid }, filters))
}

// stale判定はUI側の閾値に合わせて動的に行うため、ここでは保持しない。
