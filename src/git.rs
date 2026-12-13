//! Read-only Git access built on `gix`.
//!
//! Everything here only reads the repository: branch/remote listing,
//! commit lookup, and expanding From-To ranges / merge commits into the
//! ordered list of commits to cherry-pick. All write operations stay with
//! the `git` CLI in later milestones, where hooks, credentials, signing,
//! and conflict continuation behave exactly like doing it by hand.

use std::collections::HashSet;
use std::fmt::Display;
use std::path::{Path, PathBuf};
use std::process::Command;

pub type GitResult<T> = Result<T, String>;

fn estr(e: impl Display) -> String {
    e.to_string()
}

/// One local or remote-tracking branch.
#[derive(Clone, Debug, PartialEq)]
pub struct BranchInfo {
    /// Short name: `test` for a local branch, `origin/test` for a remote one.
    pub name: String,
    /// Full ref name, e.g. `refs/heads/test` or `refs/remotes/origin/test`.
    pub full_name: String,
    pub remote: bool,
    /// Full tip commit id.
    pub tip: String,
    /// Short tip commit id.
    pub tip_short: String,
    /// Local branches only: full name of the remote-tracking ref, if any.
    pub upstream: Option<String>,
}

/// The information about one commit that the preview needs.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CommitInfo {
    pub id: String,
    pub short_id: String,
    pub subject: String,
    pub parents: Vec<String>,
}

/// One block of a cherry-pick operation. An operation is an ordered list of
/// items; each item is either a From-To range or a single merge commit.
#[derive(Clone, Debug, PartialEq)]
pub enum ItemSpec {
    FromTo {
        from: String,
        to: String,
    },
    Merge {
        commit: String,
        include_marker: bool,
    },
}

impl ItemSpec {
    /// Language-neutral one-line description using 7-char id prefixes.
    pub fn describe(&self) -> String {
        match self {
            ItemSpec::FromTo { from, to } => {
                format!("From-To {}..{}", short_prefix(from), short_prefix(to))
            }
            ItemSpec::Merge {
                commit,
                include_marker,
            } => {
                let marker = if *include_marker { " +Merge" } else { "" };
                format!("Merge {}{marker}", short_prefix(commit))
            }
        }
    }
}

/// A commit in the graph view: its info plus the branch names pointing
/// at it and whether HEAD is here.
#[derive(Clone, Debug, PartialEq)]
pub struct GraphCommit {
    pub info: CommitInfo,
    pub decorations: Vec<String>,
    pub is_head: bool,
}

/// One cell of a graph row's lane prefix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GraphLaneCell {
    /// The row's own commit.
    Commit,
    /// The row's own commit, also a merge/convergence point.
    Merge,
    /// A vertical line for another branch passing through.
    Lane,
    Empty,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GraphRow {
    pub commit_index: usize,
    pub lanes: Vec<GraphLaneCell>,
}

/// Assign lanes to commits given newest-first (children before parents).
///
/// Each lane tracks the commit id it is heading to. A commit takes the
/// first lane expecting it (or a free lane), its first parent continues
/// that lane, and extra parents claim a lane each (or join the lane
/// already heading to them). This is the simple lane layout used by
/// `git log --graph`-style views without diagonal edge routing.
pub fn graph_rows(commits: &[GraphCommit]) -> Vec<GraphRow> {
    let mut lanes: Vec<Option<String>> = Vec::new();
    let mut rows = Vec::with_capacity(commits.len());
    for (index, commit) in commits.iter().enumerate() {
        let id = &commit.info.id;
        let matching: Vec<usize> = lanes
            .iter()
            .enumerate()
            .filter(|(_, expected)| expected.as_deref() == Some(id.as_str()))
            .map(|(i, _)| i)
            .collect();
        let col = match matching.first() {
            Some(&first) => first,
            None => match lanes.iter().position(|lane| lane.is_none()) {
                Some(pos) => pos,
                None => {
                    lanes.push(None);
                    lanes.len() - 1
                }
            },
        };
        let converging = matching.len() > 1;
        let is_merge = commit.info.parents.len() > 1 || converging;

        // Display width: up to the last occupied lane (or this column).
        let last_occupied = lanes
            .iter()
            .rposition(|lane| lane.is_some())
            .unwrap_or(col)
            .max(col);
        let mut cells: Vec<GraphLaneCell> = (0..=last_occupied)
            .map(|i| {
                if i == col {
                    if is_merge {
                        GraphLaneCell::Merge
                    } else {
                        GraphLaneCell::Commit
                    }
                } else if lanes.get(i).is_some_and(|lane| lane.is_some()) {
                    GraphLaneCell::Lane
                } else {
                    GraphLaneCell::Empty
                }
            })
            .collect();
        while cells.len() > col + 1 && cells.last() == Some(&GraphLaneCell::Empty) {
            cells.pop();
        }
        rows.push(GraphRow {
            commit_index: index,
            lanes: cells,
        });

        // Lanes that also expected this commit terminate here.
        for &lane in matching.iter().skip(1) {
            lanes[lane] = None;
        }
        if lanes.len() <= col {
            lanes.resize(col + 1, None);
        }
        lanes[col] = commit.info.parents.first().cloned();
        for parent in commit.info.parents.iter().skip(1) {
            if lanes
                .iter()
                .any(|lane| lane.as_deref() == Some(parent.as_str()))
            {
                continue;
            }
            match lanes.iter().position(|lane| lane.is_none()) {
                Some(pos) => lanes[pos] = Some(parent.clone()),
                None => lanes.push(Some(parent.clone())),
            }
        }
    }
    rows
}

fn short_prefix(id: &str) -> String {
    id.chars().take(7).collect()
}

/// Branch-name validation mirroring `git check-ref-format` refname rules
/// (plus rejecting a leading `-`, which the CLI would parse as an option).
pub fn is_valid_branch_name(name: &str) -> bool {
    if name.is_empty() || name == "@" || name.starts_with('-') {
        return false;
    }
    if name.starts_with('/') || name.ends_with('/') || name.ends_with('.') {
        return false;
    }
    if name.contains("..") || name.contains("@{") || name.contains("//") || name.contains('\\') {
        return false;
    }
    if name
        .chars()
        .any(|c| c.is_control() || matches!(c, ' ' | '~' | '^' | ':' | '?' | '*' | '['))
    {
        return false;
    }
    name.split('/').all(|component| {
        !component.is_empty() && !component.starts_with('.') && !component.ends_with(".lock")
    })
}

#[derive(Clone)]
pub struct Repo {
    inner: gix::Repository,
    /// Directory passed to `git -C` for write operations.
    workdir: PathBuf,
}

impl Repo {
    pub fn open(path: &Path) -> GitResult<Repo> {
        let mut inner = gix::open(path).map_err(estr)?;
        inner.object_cache_size_if_unset(1024 * 1024);
        let workdir = if path.is_file() {
            path.parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| PathBuf::from("."))
        } else {
            path.to_path_buf()
        };
        Ok(Repo { inner, workdir })
    }

    /// Local branches first (alphabetical), then remote-tracking branches.
    pub fn branches(&self, include_remote: bool) -> GitResult<Vec<BranchInfo>> {
        let mut out = Vec::new();
        let refs = self.inner.references().map_err(estr)?;
        for reference in refs.local_branches().map_err(estr)? {
            let mut reference = reference.map_err(estr)?;
            let full_name = reference.name().as_bstr().to_string();
            let name = full_name
                .strip_prefix("refs/heads/")
                .unwrap_or(&full_name)
                .to_string();
            let upstream = reference
                .remote_tracking_ref_name(gix::remote::Direction::Fetch)
                .and_then(Result::ok)
                .map(|n| n.as_bstr().to_string());
            if let Ok(commit) = reference.peel_to_commit() {
                out.push(BranchInfo {
                    name,
                    full_name,
                    remote: false,
                    tip: commit.id.to_string(),
                    tip_short: self.short_id_of(&commit),
                    upstream,
                });
            }
        }
        if include_remote {
            let refs = self.inner.references().map_err(estr)?;
            for reference in refs.remote_branches().map_err(estr)? {
                let mut reference = reference.map_err(estr)?;
                let full_name = reference.name().as_bstr().to_string();
                let name = full_name
                    .strip_prefix("refs/remotes/")
                    .unwrap_or(&full_name)
                    .to_string();
                if let Ok(commit) = reference.peel_to_commit() {
                    out.push(BranchInfo {
                        name,
                        full_name,
                        remote: true,
                        tip: commit.id.to_string(),
                        tip_short: self.short_id_of(&commit),
                        upstream: None,
                    });
                }
            }
        }
        out.sort_by(|a, b| a.remote.cmp(&b.remote).then_with(|| a.name.cmp(&b.name)));
        Ok(out)
    }

    pub fn remotes(&self) -> Vec<String> {
        self.inner
            .remote_names()
            .into_iter()
            .map(|name| name.to_string())
            .collect()
    }

    /// Resolve any revision spec (branch name, full/short hash, `HEAD~2`, ...)
    /// to the commit it points at.
    pub fn resolve_commit(&self, spec: &str) -> GitResult<CommitInfo> {
        let oid = self.resolve_oid(spec)?;
        self.commit_info_by_oid(oid)
    }

    /// Commits reachable from `to` but not from `from` — Git's `from..to`
    /// range — in cherry-pick order (oldest first).
    pub fn expand_range(&self, from: &str, to: &str) -> GitResult<Vec<CommitInfo>> {
        let from_oid = self.resolve_oid(from)?;
        let to_oid = self.resolve_oid(to)?;
        let ids = self.walk_ids(&[to_oid], &[from_oid])?;
        self.infos(&ids)
    }

    /// The commits a merge commit carried from its other parents:
    /// reachable from every parent except the first, minus everything
    /// reachable from the first parent, oldest first.
    ///
    /// Returns the merge commit itself plus the carried commits.
    /// Errors when `spec` does not resolve to a merge commit.
    pub fn expand_merge(&self, spec: &str) -> GitResult<(CommitInfo, Vec<CommitInfo>)> {
        let merge = self.resolve_commit(spec)?;
        if merge.parents.len() < 2 {
            return Err(format!(
                "'{spec}' is not a merge commit ({} parent(s))",
                merge.parents.len()
            ));
        }
        let parents: Vec<gix::ObjectId> = merge
            .parents
            .iter()
            .map(|p| p.parse::<gix::ObjectId>())
            .collect::<Result<_, _>>()
            .map_err(estr)?;
        let ids = self.walk_ids(&parents[1..], &parents[..1])?;
        Ok((merge, self.infos(&ids)?))
    }

    /// All commit ids reachable from `spec` (inclusive), for deciding which
    /// expanded commits are already present on the base branch.
    pub fn ancestors_of(&self, spec: &str) -> GitResult<HashSet<String>> {
        let oid = self.resolve_oid(spec)?;
        let ids = self.walk_ids(&[oid], &[])?;
        Ok(ids.into_iter().map(|id| id.to_string()).collect())
    }

    // --- Write operations, via the `git` CLI -------------------------
    // Sequences such as cherry-pick go through the real `git` binary so
    // hooks, signing, credential helpers, and conflict state files behave
    // exactly as when run by hand. Output on failure is the combined
    // stderr/stdout text, trimmed.

    fn git_cli(&self, args: &[&str]) -> GitResult<String> {
        let output = Command::new("git")
            .arg("-C")
            .arg(&self.workdir)
            .args(args)
            .env("GIT_TERMINAL_PROMPT", "0")
            .output()
            .map_err(estr)?;
        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        if output.status.success() {
            Ok(stdout)
        } else {
            let detail = [stderr.trim(), stdout.trim()]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("\n");
            Err(format!("git {} failed: {detail}", args.join(" ")))
        }
    }

    /// Short name of the checked-out branch, or `None` when HEAD is detached.
    pub fn current_branch(&self) -> GitResult<Option<String>> {
        let output = Command::new("git")
            .arg("-C")
            .arg(&self.workdir)
            .args(["symbolic-ref", "--quiet", "--short", "HEAD"])
            .env("GIT_TERMINAL_PROMPT", "0")
            .output()
            .map_err(estr)?;
        if output.status.success() {
            let name = String::from_utf8_lossy(&output.stdout).trim().to_string();
            Ok(Some(name))
        } else {
            Ok(None)
        }
    }

    /// True when there are no staged, unstaged, or untracked changes.
    #[allow(dead_code)] // used by tests; execution preflight uses tracked_dirty_files
    pub fn is_clean(&self) -> GitResult<bool> {
        let out = self.git_cli(&["status", "--porcelain"])?;
        Ok(out.trim().is_empty())
    }

    pub fn branch_exists(&self, name: &str) -> GitResult<bool> {
        let full = format!("refs/heads/{name}");
        self.inner
            .try_find_reference(full.as_str())
            .map(|found| found.is_some())
            .map_err(estr)
    }

    pub fn create_branch(&self, name: &str, start: &str) -> GitResult<()> {
        self.git_cli(&["checkout", "-b", name, start])?;
        Ok(())
    }

    pub fn checkout_branch(&self, name: &str) -> GitResult<()> {
        self.git_cli(&["checkout", name])?;
        Ok(())
    }

    pub fn delete_branch(&self, name: &str) -> GitResult<()> {
        self.git_cli(&["branch", "-D", name])?;
        Ok(())
    }

    pub fn cherry_pick(&self, commit: &str) -> GitResult<()> {
        self.git_cli(&["cherry-pick", commit])?;
        Ok(())
    }

    pub fn cherry_pick_abort(&self) -> GitResult<()> {
        self.git_cli(&["cherry-pick", "--abort"])?;
        Ok(())
    }

    /// `git status --short` output (for AI prompt context).
    pub fn status_porcelain(&self) -> GitResult<String> {
        self.git_cli(&["status", "--short"])
    }

    /// `git diff` output for the current conflict state (for AI prompts).
    pub fn conflict_diff(&self) -> GitResult<String> {
        self.git_cli(&["diff"])
    }

    /// Files with unmerged paths in the current conflict state.
    pub fn conflict_files(&self) -> GitResult<Vec<String>> {
        let out = self.git_cli(&["diff", "--name-only", "--diff-filter=U"])?;
        Ok(out
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(str::to_string)
            .collect())
    }

    pub fn checkout_theirs(&self, files: &[String]) -> GitResult<()> {
        let refs: Vec<&str> = files.iter().map(String::as_str).collect();
        let mut args = vec!["checkout", "--theirs", "--"];
        args.extend(refs);
        self.git_cli(&args)?;
        Ok(())
    }

    pub fn checkout_ours(&self, files: &[String]) -> GitResult<()> {
        let refs: Vec<&str> = files.iter().map(String::as_str).collect();
        let mut args = vec!["checkout", "--ours", "--"];
        args.extend(refs);
        self.git_cli(&args)?;
        Ok(())
    }

    pub fn add_files(&self, files: &[String]) -> GitResult<()> {
        let refs: Vec<&str> = files.iter().map(String::as_str).collect();
        let mut args = vec!["add", "--"];
        args.extend(refs);
        self.git_cli(&args)?;
        Ok(())
    }

    /// Continue an in-progress cherry-pick without opening an editor
    /// (the original commit message is kept as-is).
    pub fn cherry_pick_continue(&self) -> GitResult<()> {
        let output = Command::new("git")
            .arg("-C")
            .arg(&self.workdir)
            .args(["cherry-pick", "--continue"])
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_EDITOR", "true")
            .env("EDITOR", "true")
            .output()
            .map_err(estr)?;
        if output.status.success() {
            Ok(())
        } else {
            let stdout = String::from_utf8_lossy(&output.stdout).to_string();
            let stderr = String::from_utf8_lossy(&output.stderr).to_string();
            let detail = [stderr.trim(), stdout.trim()]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("\n");
            Err(format!("git cherry-pick --continue failed: {detail}"))
        }
    }

    pub fn cherry_pick_skip(&self) -> GitResult<()> {
        self.git_cli(&["cherry-pick", "--skip"])?;
        Ok(())
    }

    /// Create an empty commit with the given subject and body paragraphs.
    pub fn commit_empty(&self, subject: &str, body: &str) -> GitResult<()> {
        self.git_cli(&["commit", "--allow-empty", "-m", subject, "-m", body])?;
        Ok(())
    }

    /// Full commit message (subject + body) of the resolved commit.
    #[allow(dead_code)] // used by tests; marker inspection UI comes later
    pub fn commit_message(&self, spec: &str) -> GitResult<String> {
        let oid = self.resolve_oid(spec)?;
        let commit = self.inner.find_commit(oid).map_err(estr)?;
        Ok(commit.message_raw().map_err(estr)?.to_string())
    }

    pub fn workdir(&self) -> &Path {
        &self.workdir
    }

    /// `remote/branch` tracking spec configured for a local branch
    /// (e.g. `origin/test`), from `branch.<name>.remote/merge` config.
    pub fn upstream_spec_for(&self, branch: &str) -> Option<String> {
        let reference = self.inner.try_find_reference(branch).ok()??;
        let tracking = reference
            .remote_tracking_ref_name(gix::remote::Direction::Fetch)
            .and_then(Result::ok)?;
        let full = tracking.as_bstr().to_string();
        full.strip_prefix("refs/remotes/")
            .map(str::to_string)
            .or(Some(full))
    }

    pub fn is_ancestor(&self, ancestor: &str, descendant: &str) -> GitResult<bool> {
        let ancestor_oid = self.resolve_oid(ancestor)?;
        let descendant_oid = self.resolve_oid(descendant)?;
        self.inner
            .is_ancestor(ancestor_oid, descendant_oid)
            .map_err(estr)
    }

    /// Porcelain status lines for tracked changes only (untracked entries,
    /// shown as `??`, are excluded: they cannot be swept into a cherry-pick
    /// commit and rarely block a checkout).
    pub fn tracked_dirty_files(&self) -> GitResult<Vec<String>> {
        let out = self.git_cli(&["status", "--porcelain"])?;
        Ok(out
            .lines()
            .filter(|line| !line.starts_with("??"))
            .map(str::to_string)
            .collect())
    }

    pub fn fetch(&self, remote: &str) -> GitResult<()> {
        self.git_cli(&["fetch", remote])?;
        Ok(())
    }

    pub fn pull_ff_only(&self, remote: &str, branch: &str) -> GitResult<()> {
        self.git_cli(&["pull", "--ff-only", remote, branch])?;
        Ok(())
    }

    pub fn pull_rebase_autostash(&self, remote: &str, branch: &str) -> GitResult<()> {
        self.git_cli(&["pull", "--rebase", "--autostash", remote, branch])?;
        Ok(())
    }

    pub fn rebase_abort(&self) -> GitResult<()> {
        self.git_cli(&["rebase", "--abort"])?;
        Ok(())
    }

    /// Push `local` to `remote_branch` on `remote`, setting upstream.
    pub fn push(&self, remote: &str, local: &str, remote_branch: &str) -> GitResult<()> {
        let spec = format!("{local}:{remote_branch}");
        self.git_cli(&["push", "-u", remote, &spec])?;
        Ok(())
    }

    /// Recent commits reachable from every branch tip (local and remote),
    /// children before parents, with branch decorations. Used by the
    /// Graph tab to pick commits without typing hashes.
    pub fn graph_commits(&self, limit: usize) -> GitResult<Vec<GraphCommit>> {
        let branches = self.branches(true)?;
        if branches.is_empty() {
            return Ok(Vec::new());
        }
        let mut decorations: std::collections::HashMap<String, Vec<String>> =
            std::collections::HashMap::new();
        let mut tips: Vec<gix::ObjectId> = Vec::new();
        for branch in &branches {
            if let Ok(oid) = branch.tip.parse::<gix::ObjectId>() {
                decorations
                    .entry(branch.tip.clone())
                    .or_default()
                    .push(branch.name.clone());
                tips.push(oid);
            }
        }
        let head_branch = self.inner.head_name().ok().flatten().map(|name| {
            let full = name.as_bstr().to_string();
            full.strip_prefix("refs/heads/")
                .unwrap_or(&full)
                .to_string()
        });
        let head_id = if head_branch.is_none() {
            self.inner.head_id().ok().map(|id| id.detach().to_string())
        } else {
            None
        };

        let walk = self
            .inner
            .rev_walk(tips.iter().copied())
            .sorting(gix::revision::walk::Sorting::TopoOrder)
            .all()
            .map_err(estr)?;
        let mut out = Vec::new();
        for info in walk.take(limit) {
            let info = info.map_err(estr)?;
            let commit = self.commit_info_by_oid(info.id)?;
            let names = decorations.get(&commit.id).cloned().unwrap_or_default();
            let is_head = match &head_branch {
                Some(head) => names.iter().any(|n| n == head),
                None => head_id.as_deref() == Some(commit.id.as_str()),
            };
            out.push(GraphCommit {
                info: commit,
                decorations: names,
                is_head,
            });
        }
        Ok(out)
    }

    fn resolve_oid(&self, spec: &str) -> GitResult<gix::ObjectId> {
        let id = self
            .inner
            .rev_parse_single(spec)
            .map_err(|e| format!("unknown revision '{spec}': {e}"))?;
        let object = id.object().map_err(estr)?;
        let commit = object
            .try_into_commit()
            .map_err(|_| format!("'{spec}' is not a commit"))?;
        Ok(commit.id)
    }

    /// Topological walk from `tips` excluding everything reachable from
    /// `hidden`, reversed into cherry-pick order (oldest first).
    fn walk_ids(
        &self,
        tips: &[gix::ObjectId],
        hidden: &[gix::ObjectId],
    ) -> GitResult<Vec<gix::ObjectId>> {
        let walk = self
            .inner
            .rev_walk(tips.iter().copied())
            .with_hidden(hidden.iter().copied())
            .sorting(gix::revision::walk::Sorting::TopoOrder)
            .all()
            .map_err(estr)?;
        let mut ids = Vec::new();
        for info in walk {
            ids.push(info.map_err(estr)?.id);
        }
        ids.reverse();
        Ok(ids)
    }

    fn infos(&self, ids: &[gix::ObjectId]) -> GitResult<Vec<CommitInfo>> {
        ids.iter().map(|id| self.commit_info_by_oid(*id)).collect()
    }

    fn commit_info_by_oid(&self, oid: gix::ObjectId) -> GitResult<CommitInfo> {
        let commit = self.inner.find_commit(oid).map_err(estr)?;
        Ok(self.commit_info(&commit))
    }

    fn commit_info(&self, commit: &gix::Commit) -> CommitInfo {
        let subject = commit
            .message_raw()
            .map(|raw| {
                let text = raw.to_string();
                text.lines().next().unwrap_or("").trim().to_string()
            })
            .unwrap_or_default();
        CommitInfo {
            id: commit.id.to_string(),
            short_id: self.short_id_of(commit),
            subject,
            parents: commit
                .parent_ids()
                .map(|id| id.detach().to_string())
                .collect(),
        }
    }

    fn short_id_of(&self, commit: &gix::Commit) -> String {
        match commit.short_id() {
            Ok(prefix) => prefix.to_string(),
            Err(_) => commit.id.to_string().chars().take(7).collect(),
        }
    }
}

#[cfg(test)]
pub(crate) mod test_fixture {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::atomic::{AtomicUsize, Ordering};

    pub struct Fixture {
        pub dir: PathBuf,
        pub staging: String,
        pub test_tip: String,
        pub merge: String,
        pub test_pre: String,
        pub temp_tip: String,
        pub a: String,
        pub b: String,
        pub c: String,
    }

    pub(crate) fn run_git(dir: &Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .args([
                "-c",
                "user.name=Test User",
                "-c",
                "user.email=test@example.com",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .expect("run git");
        assert!(
            output.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }

    pub(crate) fn write_commit(dir: &Path, file: &str, content: &str, message: &str) {
        fs::write(dir.join(file), content).expect("write fixture file");
        run_git(dir, &["add", file]);
        run_git(dir, &["commit", "-m", message]);
    }

    /// Build a repo shaped like the real workflow:
    ///
    /// ```text
    /// staging: base ── staging-only
    /// test:    base ── test-pre ── Merge (temp)   <- a ─ b ─ c
    /// ```
    pub fn build() -> Fixture {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "gpk-tui-fixture-{}-{stamp}-{unique}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("create fixture dir");

        run_git(&dir, &["init", "-b", "staging"]);
        // Local identity so commits created by the app's own `git`
        // subprocesses (cherry-pick, marker) also work in the fixture.
        run_git(&dir, &["config", "user.name", "Test User"]);
        run_git(&dir, &["config", "user.email", "test@example.com"]);
        run_git(&dir, &["config", "commit.gpgsign", "false"]);
        write_commit(&dir, "base.txt", "base\n", "base");
        run_git(&dir, &["checkout", "-b", "test"]);
        write_commit(&dir, "test.txt", "test\n", "test-pre");
        run_git(&dir, &["checkout", "-b", "temp"]);
        write_commit(&dir, "a.txt", "a\n", "a");
        write_commit(&dir, "b.txt", "b\n", "b");
        write_commit(&dir, "c.txt", "c\n", "c");
        run_git(&dir, &["checkout", "test"]);
        run_git(
            &dir,
            &[
                "merge",
                "--no-ff",
                "temp",
                "-m",
                "Merge branch 'temp' into 'test'",
            ],
        );
        run_git(&dir, &["checkout", "staging"]);
        write_commit(&dir, "staging.txt", "staging\n", "staging-only");

        let rev = |spec: &str| run_git(&dir, &["rev-parse", spec]);
        Fixture {
            staging: rev("staging"),
            test_tip: rev("test"),
            merge: rev("test"),
            test_pre: rev("test^1"),
            temp_tip: rev("temp"),
            a: rev("temp~2"),
            b: rev("temp~1"),
            c: rev("temp"),
            dir,
        }
    }

    /// Add a bare `origin` remote to the fixture repo, push `staging`
    /// (setting its upstream), then advance `origin/staging` by one commit
    /// from a second clone. Returns `(remote_path, clone_path)`; the main
    /// repo still has to `fetch` to see the advance. The caller owns
    /// cleanup of all three directories.
    pub(crate) fn make_origin(fx: &Fixture) -> (PathBuf, PathBuf) {
        let remote = PathBuf::from(format!("{}-remote.git", fx.dir.display()));
        let clone = PathBuf::from(format!("{}-clone", fx.dir.display()));
        run_git(
            &fx.dir,
            &["remote", "add", "origin", remote.to_str().unwrap()],
        );
        run_git(&fx.dir, &["init", "--bare", remote.to_str().unwrap()]);
        run_git(&remote, &["symbolic-ref", "HEAD", "refs/heads/staging"]);
        run_git(&fx.dir, &["push", "-u", "origin", "staging"]);
        let parent = fx
            .dir
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        run_git(
            &parent,
            &["clone", remote.to_str().unwrap(), clone.to_str().unwrap()],
        );
        run_git(&clone, &["config", "user.name", "Test User"]);
        run_git(&clone, &["config", "user.email", "test@example.com"]);
        run_git(&clone, &["config", "commit.gpgsign", "false"]);
        write_commit(&clone, "advance.txt", "advance\n", "remote-advance");
        run_git(&clone, &["push", "origin", "staging"]);
        (remote, clone)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn subjects(infos: &[CommitInfo]) -> Vec<&str> {
        infos.iter().map(|c| c.subject.as_str()).collect()
    }

    #[test]
    fn branch_name_validation() {
        assert!(is_valid_branch_name("staging"));
        assert!(is_valid_branch_name("feature/x-1"));
        assert!(!is_valid_branch_name(""));
        assert!(!is_valid_branch_name("-bad"));
        assert!(!is_valid_branch_name("a..b"));
        assert!(!is_valid_branch_name("a b"));
        assert!(!is_valid_branch_name("x.lock"));
        assert!(!is_valid_branch_name("x/"));
        assert!(!is_valid_branch_name("a//b"));
        assert!(!is_valid_branch_name("foo/.bar"));
        assert!(!is_valid_branch_name("foo/bar.lock"));
        assert!(!is_valid_branch_name("foo?bar"));
        assert!(!is_valid_branch_name("foo\\bar"));
        assert!(!is_valid_branch_name("@"));
        assert!(!is_valid_branch_name("a@{b"));
        assert!(!is_valid_branch_name("foo."));
        assert!(!is_valid_branch_name("foo~1"));
        assert!(is_valid_branch_name("release-1.2.x"));
    }

    #[test]
    fn branch_name_validation_matches_git_check_ref_format_on_generated_names() {
        // Seeded generator over branch-ish fragments; the oracle is the
        // real `git check-ref-format` run on `refs/heads/<candidate>`.
        let fragments = [
            "feature", "a", "x1", "-", "_", "/", ".", "..", ".lock", "~", "^", ":", "?", "*", "[",
            " ", "\\", "@{", "\t", "é", "staging", "",
        ];
        let mut state: u64 = 0x8537_41ab_9d21_3f57;
        let mut next = move || {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 33) as usize
        };
        let mut checked = 0;
        // 150 subprocess invocations keep this oracle test fast enough on
        // Windows (~0.15s per git spawn) while covering the fragment space.
        for _ in 0..150 {
            let parts = 1 + next() % 5;
            let mut candidate = String::new();
            for _ in 0..parts {
                candidate.push_str(fragments[next() % fragments.len()]);
            }
            // Our validator is deliberately stricter than bare refname
            // rules for a leading '-' (CLI option safety) and for "@".
            if candidate.is_empty() || candidate.starts_with('-') || candidate == "@" {
                continue;
            }
            let ours = is_valid_branch_name(&candidate);
            let oracle = std::process::Command::new("git")
                .args(["check-ref-format", &format!("refs/heads/{candidate}")])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .expect("run git check-ref-format")
                .success();
            assert_eq!(
                ours, oracle,
                "mismatch for {candidate:?}: ours={ours} git={oracle}"
            );
            checked += 1;
        }
        assert!(checked > 100, "generator produced too few cases: {checked}");
    }

    #[test]
    fn reads_branches_and_tip_subjects() {
        let fx = test_fixture::build();
        let repo = Repo::open(&fx.dir).expect("open fixture repo");
        let branches = repo.branches(true).expect("list branches");
        let names: Vec<&str> = branches.iter().map(|b| b.name.as_str()).collect();
        assert!(names.contains(&"staging"), "branches: {names:?}");
        assert!(names.contains(&"test"), "branches: {names:?}");
        assert!(names.contains(&"temp"), "branches: {names:?}");
        let staging = branches.iter().find(|b| b.name == "staging").unwrap();
        assert_eq!(
            repo.resolve_commit(&staging.tip)
                .expect("staging tip")
                .subject,
            "staging-only"
        );
        let _ = fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn expands_merge_commit_to_carried_commits() {
        let fx = test_fixture::build();
        let repo = Repo::open(&fx.dir).expect("open fixture repo");
        let (merge, carried) = repo.expand_merge(&fx.merge).expect("expand merge");
        assert_eq!(merge.id, fx.merge);
        assert_eq!(merge.parents.len(), 2);
        assert_eq!(subjects(&carried), ["a", "b", "c"]);
        assert_eq!(carried[0].id, fx.a);
        assert_eq!(carried[1].id, fx.b);
        assert_eq!(carried[2].id, fx.c);
        let _ = fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn expands_range_excluding_from() {
        let fx = test_fixture::build();
        let repo = Repo::open(&fx.dir).expect("open fixture repo");
        let carried = repo
            .expand_range(&fx.test_pre, &fx.temp_tip)
            .expect("expand range");
        assert_eq!(subjects(&carried), ["a", "b", "c"]);
        // Short hashes resolve too.
        let short = &fx.c[..7];
        let resolved = repo.resolve_commit(short).expect("resolve short");
        assert_eq!(resolved.id, fx.c);
        let _ = fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn expand_range_handles_divergent_and_empty_ranges() {
        let fx = test_fixture::build();
        let repo = Repo::open(&fx.dir).expect("open fixture repo");
        // staging and temp diverged after `base`: staging..temp is every
        // commit reachable from temp but not from staging, oldest first.
        let divergent = repo
            .expand_range(&fx.staging, &fx.temp_tip)
            .expect("divergent range");
        assert_eq!(subjects(&divergent), ["test-pre", "a", "b", "c"]);
        // The reverse direction yields only staging's own commit.
        let reverse = repo
            .expand_range(&fx.temp_tip, &fx.staging)
            .expect("reverse range");
        assert_eq!(subjects(&reverse), ["staging-only"]);
        // Identical endpoints and an ancestor `to` are both empty.
        assert!(
            repo.expand_range(&fx.temp_tip, &fx.temp_tip)
                .expect("empty range")
                .is_empty()
        );
        assert!(
            repo.expand_range(&fx.temp_tip, &fx.test_pre)
                .expect("backwards range")
                .is_empty()
        );
        let _ = fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn expand_octopus_merge_carries_all_extra_parents() {
        let fx = test_fixture::build();
        let run = |args: &[&str]| test_fixture::run_git(&fx.dir, args);
        run(&["checkout", "-b", "oct1", &fx.staging]);
        test_fixture::write_commit(&fx.dir, "oct1.txt", "one\n", "oct1 commit");
        run(&["checkout", "-b", "oct2", &fx.staging]);
        test_fixture::write_commit(&fx.dir, "oct2.txt", "two\n", "oct2 commit");
        run(&["checkout", "staging"]);
        // Staging's own commit makes it a merge parent alongside oct1/oct2;
        // without it git just fast-forwards to oct1 and merges oct2 normally.
        test_fixture::write_commit(
            &fx.dir,
            "staging-advance.txt",
            "advance\n",
            "staging advance",
        );
        run(&["merge", "oct1", "oct2", "-m", "octopus merge"]);
        let octopus = run(&["rev-parse", "staging"]);

        let repo = Repo::open(&fx.dir).expect("open fixture repo");
        let (merge, carried) = repo.expand_merge(&octopus).expect("expand octopus");
        assert_eq!(merge.parents.len(), 3);
        let mut carried_subjects = subjects(&carried);
        carried_subjects.sort();
        assert_eq!(carried_subjects, ["oct1 commit", "oct2 commit"]);
        let _ = fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn non_merge_commit_is_rejected_for_merge_expansion() {
        let fx = test_fixture::build();
        let repo = Repo::open(&fx.dir).expect("open fixture repo");
        let err = repo.expand_merge(&fx.a).expect_err("a is not a merge");
        assert!(err.contains("not a merge"), "error: {err}");
        let _ = fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn ancestors_reflect_base_branch_reachability() {
        let fx = test_fixture::build();
        let repo = Repo::open(&fx.dir).expect("open fixture repo");
        let staging_ancestors = repo.ancestors_of(&fx.staging).expect("ancestors");
        assert!(!staging_ancestors.contains(&fx.c));
        assert!(staging_ancestors.contains(&fx.staging));
        let test_ancestors = repo.ancestors_of(&fx.test_tip).expect("ancestors");
        assert!(test_ancestors.contains(&fx.c));
        let _ = fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn git_cli_branch_cherry_pick_and_empty_commit() {
        let fx = test_fixture::build();
        let repo = Repo::open(&fx.dir).expect("open fixture repo");
        assert_eq!(
            repo.current_branch().expect("current branch").as_deref(),
            Some("staging")
        );
        assert!(repo.is_clean().expect("clean check"));
        assert!(!repo.branch_exists("feature/cli").expect("branch lookup"));

        repo.create_branch("feature/cli", &fx.staging)
            .expect("create branch");
        assert!(repo.branch_exists("feature/cli").expect("branch lookup"));
        repo.cherry_pick(&fx.a)
            .expect("cherry-pick a onto staging base");

        let body = format!(
            "Original merge commit: {}\n\nCarried commits:\n- {} a",
            fx.merge,
            &fx.a[..7]
        );
        repo.commit_empty("Merge branch 'temp' into 'test'", &body)
            .expect("empty marker commit");

        let message = repo.commit_message("HEAD").expect("marker message");
        assert!(
            message.starts_with("Merge branch 'temp' into 'test'"),
            "{message}"
        );
        assert!(message.contains(&format!("Original merge commit: {}", fx.merge)));
        assert!(message.contains(&format!("- {} a", &fx.a[..7])));
        assert!(repo.is_clean().expect("clean after commits"));

        repo.checkout_branch("staging").expect("back to staging");
        repo.delete_branch("feature/cli").expect("delete branch");
        assert!(!repo.branch_exists("feature/cli").expect("branch lookup"));
        let _ = fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn fetch_and_pull_ff_only_with_real_remote() {
        let fx = test_fixture::build();
        let (remote, clone) = test_fixture::make_origin(&fx);
        let repo = Repo::open(&fx.dir).expect("open fixture repo");

        // `push -u` in make_origin recorded the upstream for staging.
        assert_eq!(repo.remotes(), ["origin"]);
        assert_eq!(
            repo.upstream_spec_for("staging").as_deref(),
            Some("origin/staging")
        );
        assert_eq!(
            repo.current_branch().expect("branch").as_deref(),
            Some("staging")
        );

        // The clone advanced origin/staging; fetch brings the tracking ref.
        repo.fetch("origin").expect("fetch origin");
        assert_eq!(
            repo.resolve_commit("origin/staging")
                .expect("remote tip")
                .subject,
            "remote-advance"
        );
        assert!(
            repo.is_ancestor("staging", "origin/staging")
                .expect("ancestor check")
        );
        assert!(
            !repo
                .is_ancestor("origin/staging", "staging")
                .expect("ancestor check")
        );

        repo.pull_ff_only("origin", "staging").expect("ff pull");
        assert_eq!(
            repo.resolve_commit("staging").expect("local tip").subject,
            "remote-advance"
        );

        // Diverge locally, then rebase onto the remote.
        test_fixture::write_commit(&fx.dir, "local.txt", "local\n", "local-diverge");
        test_fixture::write_commit(&clone, "advance2.txt", "advance2\n", "remote-advance-2");
        test_fixture::run_git(&clone, &["push", "origin", "staging"]);
        repo.fetch("origin").expect("fetch again");
        assert!(
            !repo
                .is_ancestor("staging", "origin/staging")
                .expect("diverged check")
        );
        repo.pull_rebase_autostash("origin", "staging")
            .expect("rebase pull");
        let ancestors = repo.ancestors_of("staging").expect("ancestors");
        let history = repo
            .expand_range("origin/staging", "staging")
            .expect("local only");
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].subject, "local-diverge");
        let _ = ancestors;

        let _ = fs::remove_dir_all(&clone);
        let _ = fs::remove_dir_all(&remote);
        let _ = fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn tracked_dirty_excludes_untracked_files() {
        let fx = test_fixture::build();
        let repo = Repo::open(&fx.dir).expect("open fixture repo");
        assert!(repo.tracked_dirty_files().expect("status").is_empty());
        fs::write(fx.dir.join("untracked.txt"), "x\n").unwrap();
        assert!(
            repo.tracked_dirty_files().expect("status").is_empty(),
            "untracked files are not tracked-dirty"
        );
        fs::write(fx.dir.join("base.txt"), "modified\n").unwrap();
        let dirty = repo.tracked_dirty_files().expect("status");
        assert_eq!(dirty.len(), 1, "dirty: {dirty:?}");
        assert!(dirty[0].contains("base.txt"), "dirty: {dirty:?}");
        let _ = fs::remove_dir_all(&fx.dir);
    }

    fn graph_commit(subject: &str, parents: &[&str]) -> GraphCommit {
        GraphCommit {
            info: CommitInfo {
                id: subject.to_string(),
                short_id: subject.to_string(),
                subject: subject.to_string(),
                parents: parents.iter().map(|p| p.to_string()).collect(),
            },
            decorations: Vec::new(),
            is_head: false,
        }
    }

    #[test]
    fn graph_rows_linear_chain() {
        let commits = vec![
            graph_commit("c3", &["c2"]),
            graph_commit("c2", &["c1"]),
            graph_commit("c1", &[]),
        ];
        let rows = graph_rows(&commits);
        assert_eq!(rows.len(), 3);
        for row in &rows {
            assert_eq!(row.lanes, [GraphLaneCell::Commit]);
        }
    }

    #[test]
    fn graph_rows_branch_and_merge() {
        let commits = vec![
            graph_commit("merge", &["a", "t"]),
            graph_commit("a", &["base"]),
            graph_commit("t", &["base"]),
            graph_commit("base", &[]),
        ];
        let rows = graph_rows(&commits);
        assert_eq!(rows[0].lanes, [GraphLaneCell::Merge]);
        assert_eq!(rows[1].lanes, [GraphLaneCell::Commit, GraphLaneCell::Lane]);
        assert_eq!(rows[2].lanes, [GraphLaneCell::Lane, GraphLaneCell::Commit]);
        assert_eq!(rows[3].lanes[0], GraphLaneCell::Merge);
    }

    #[test]
    fn graph_rows_invariants_on_generated_dag() {
        // Deterministic pseudo-random DAG (LCG): commit i (0 = oldest) may
        // point at up to two earlier commits. The input list is newest
        // first, like a topo-order walk.
        let mut state: u64 = 0x1234_5678_9abc_def0;
        let mut next = move || {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 33) as usize
        };
        let n = 60;
        let mut parents_of: Vec<Vec<String>> = Vec::new();
        for i in 0..n {
            let mut parents = Vec::new();
            if i > 0 {
                parents.push(format!("c{}", i - 1));
                if i > 2 && next() % 3 == 0 {
                    let other = format!("c{}", next() % i);
                    if !parents.contains(&other) {
                        parents.push(other);
                    }
                }
            }
            parents_of.push(parents);
        }
        let commits: Vec<GraphCommit> = (0..n)
            .rev()
            .map(|i| {
                graph_commit(
                    &format!("c{i}"),
                    &parents_of[i].iter().map(String::as_str).collect::<Vec<_>>(),
                )
            })
            .collect();
        let rows = graph_rows(&commits);
        assert_eq!(rows.len(), n);
        for (row, commit) in rows.iter().zip(commits.iter()) {
            let special = row
                .lanes
                .iter()
                .filter(|c| matches!(c, GraphLaneCell::Commit | GraphLaneCell::Merge))
                .count();
            assert_eq!(
                special, 1,
                "row for {} must have exactly one commit cell",
                commit.info.id
            );
            if commit.info.parents.len() > 1 {
                assert!(
                    row.lanes.contains(&GraphLaneCell::Merge),
                    "merge commit {} must render as Merge cell",
                    commit.info.id
                );
            }
        }
    }

    #[test]
    fn graph_rows_survive_malformed_parent_references() {
        // Parents may be missing (shallow clones), self-referential,
        // duplicated, or form cycles in malformed inputs. Lane assignment
        // is a finite pass over the list and must never panic or hang.
        let commits = vec![
            graph_commit("c0", &["c1", "c1", "missing", "c0"]),
            graph_commit("c1", &["c0"]),
            graph_commit("c2", &["c2", "c1", "missing"]),
            graph_commit("c3", &["gone"]),
        ];
        let rows = graph_rows(&commits);
        assert_eq!(rows.len(), commits.len());
        for row in &rows {
            let special = row
                .lanes
                .iter()
                .filter(|c| matches!(c, GraphLaneCell::Commit | GraphLaneCell::Merge))
                .count();
            assert_eq!(special, 1, "row {:?}", row.lanes);
        }
    }

    #[test]
    fn graph_commits_from_fixture_have_decorations() {
        let fx = test_fixture::build();
        let repo = Repo::open(&fx.dir).expect("open fixture repo");
        let graph = repo.graph_commits(200).expect("graph commits");
        let subjects: Vec<&str> = graph.iter().map(|g| g.info.subject.as_str()).collect();
        for expected in ["staging-only", "a", "b", "c", "test-pre", "base"] {
            assert!(
                subjects.contains(&expected),
                "missing {expected}: {subjects:?}"
            );
        }
        let merge = graph
            .iter()
            .find(|g| g.info.id == fx.merge)
            .expect("merge commit in graph");
        assert!(merge.decorations.iter().any(|d| d == "test"));
        let merge_pos = graph.iter().position(|g| g.info.id == fx.merge).unwrap();
        let a_pos = graph.iter().position(|g| g.info.id == fx.a).unwrap();
        assert!(merge_pos < a_pos, "children before parents");
        let staging_tip = graph
            .iter()
            .find(|g| g.info.id == fx.staging)
            .expect("staging tip");
        assert!(staging_tip.is_head, "fixture ends on staging");

        let rows = graph_rows(&graph);
        assert_eq!(rows.len(), graph.len());
        assert!(rows[merge_pos].lanes.contains(&GraphLaneCell::Merge));

        assert_eq!(repo.graph_commits(2).expect("limited graph").len(), 2);
        let _ = fs::remove_dir_all(&fx.dir);
    }
}
