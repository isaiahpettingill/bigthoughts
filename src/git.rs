//! Explicit desktop Git operations: scoped commits and dedicated map sync.
use crate::{
    document::{self, Result},
    records::{
        self,
        merge::{self, Conflict},
    },
};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
};
const MAP: &str = crate::project::RECORDS;
fn git(dir: &Path, args: &[&str]) -> Result<String> {
    let o = crate::background_command("git")
        .current_dir(dir)
        .arg("--literal-pathspecs")
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if !o.status.success() {
        return Err(String::from_utf8_lossy(&o.stderr)
            .trim()
            .chars()
            .take(1200)
            .collect());
    }
    String::from_utf8(o.stdout).map_err(|e| e.to_string())
}
pub fn in_worktree(path: &Path) -> bool {
    path.parent()
        .is_some_and(|p| p.ancestors().any(|d| d.join(".git").exists()))
}

/// Change only this document, leaving any unrelated index entries alone.
pub fn commit_document(path: &Path, include_sidecars: bool, push: bool) -> Result<State> {
    let path = path.canonicalize().map_err(|e| e.to_string())?;
    let dir = path
        .parent()
        .ok_or("Document has no containing directory")?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("The document filename must be UTF-8")?;
    let root = git(dir, &["rev-parse", "--show-toplevel"])?;
    let root = PathBuf::from(root.trim_end_matches(['\r', '\n']));
    let scope = dir
        .strip_prefix(root.canonicalize().map_err(|e| e.to_string())?)
        .map_err(|_| "Document is outside the worktree")?;
    let prefix = scope
        .iter()
        .map(|p| p.to_str().ok_or("The document folder must be UTF-8"))
        .collect::<std::result::Result<Vec<_>, _>>()?
        .join("/");
    let repo_path = |p: &str| {
        if prefix.is_empty() {
            p.to_owned()
        } else {
            format!("{prefix}/{p}")
        }
    };
    let file_path = repo_path(name);
    let media = document::media_name(&path);
    let media_path = repo_path(&media);
    let has_media = include_sidecars
        && (dir.join(&media).is_dir() || !git(dir, &["ls-files", "-z", "--", &media])?.is_empty());
    let allows = |p: &str| {
        p == file_path
            || (has_media
                && p.strip_prefix(&media_path)
                    .is_some_and(|suffix| suffix.starts_with('/')))
    };
    let gitdir = git(dir, &["rev-parse", "--absolute-git-dir"])?;
    let gitdir = Path::new(gitdir.trim_end_matches(['\r', '\n']));
    if [
        "MERGE_HEAD",
        "CHERRY_PICK_HEAD",
        "REVERT_HEAD",
        "rebase-merge",
        "rebase-apply",
        "sequencer",
    ]
    .iter()
    .any(|f| gitdir.join(f).exists())
    {
        return Err("Finish the current Git operation first".into());
    }
    let old_head = head(dir, "HEAD").ok();
    let check_push_scope = |local: Option<&str>, remote: Option<&str>| -> Result<()> {
        let Some(local) = local else {
            return if remote.is_none() {
                Ok(())
            } else {
                Err("The remote branch already exists; update the local branch first".into())
            };
        };
        if remote == Some(local) {
            return Ok(());
        }
        let range = if let Some(remote) = remote {
            git(dir, &["merge-base", "--is-ancestor", remote, local]).map_err(
                |_| "The remote branch is ahead or diverged; update the local branch first",
            )?;
            format!("{remote}..{local}")
        } else {
            local.to_owned()
        };
        let commits = git(dir, &["rev-list", "--max-count=102", &range])?;
        if commits.lines().count() > 100 {
            return Err(
                "Too many unpublished commits; push this branch outside BigThoughts first".into(),
            );
        }
        for commit in commits.lines() {
            let changed = git(
                dir,
                &[
                    "diff-tree",
                    "--root",
                    "-m",
                    "-r",
                    "--no-relative",
                    "--no-renames",
                    "--name-only",
                    "--no-commit-id",
                    "-z",
                    commit,
                ],
            )?;
            if changed.split_terminator('\0').any(|p| !allows(p)) {
                return Err("Push would include unpublished changes to other files; push those separately first".into());
            }
        }
        Ok(())
    };
    let remote = if push {
        let branch = git(dir, &["symbolic-ref", "--short", "HEAD"])?;
        let branch = branch.trim_end_matches(['\r', '\n']);
        let config = |key| {
            git(dir, &["config", "--get", &format!("branch.{branch}.{key}")])
                .ok()
                .map(|s| s.trim_end_matches(['\r', '\n']).to_owned())
        };
        let remote = config("remote").unwrap_or_else(|| "origin".to_owned());
        let reference = config("merge").unwrap_or_else(|| format!("refs/heads/{branch}"));
        if remote == "." || !reference.starts_with("refs/heads/") {
            return Err("Configure a branch on a push remote first".into());
        }
        // Inspect the push URL, which may differ from the remote's fetch URL.
        let urls = git(
            dir,
            &["remote", "get-url", "--push", "--all", "--", &remote],
        )?;
        let url = urls.trim_end_matches(['\r', '\n']);
        if url.is_empty() || url.contains(['\r', '\n']) {
            return Err("Configure exactly one Git push URL".into());
        }
        let advertised = git(dir, &["ls-remote", "--heads", "--", url, &reference])?;
        let expected = advertised
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .find(|(_, name)| *name == reference)
            .map(|(hash, _)| hash.to_owned());
        check_push_scope(old_head.as_deref(), expected.as_deref())?;
        Some((remote, reference, expected))
    } else {
        None
    };
    let mut paths = vec![name];
    if has_media {
        paths.push(&media);
    }
    // --only takes current worktree changes for these paths, without including
    // unrelated staged paths. Intent-to-add makes untracked map assets eligible.
    let add = ["add", "-N", "--"];
    let args = [add.as_slice(), paths.as_slice()].concat();
    git(dir, &args)?;
    let diff = [
        "diff",
        "--name-only",
        "-z",
        old_head.as_deref().unwrap_or("--cached"),
        "--",
    ];
    let changed =
        old_head.is_none() || !git(dir, &[diff.as_slice(), paths.as_slice()].concat())?.is_empty();
    if changed {
        let commit = ["commit", "--only", "-m", "Update mind map", "--"];
        git(dir, &[commit.as_slice(), paths.as_slice()].concat())?;
    }
    if let Some((remote, reference, expected)) = remote {
        let local = head(dir, "HEAD")?;
        check_push_scope(Some(&local), expected.as_deref())?;
        // Never overwrite a branch that moved since the fast-forward check.
        let lease = format!(
            "--force-with-lease={reference}:{}",
            expected.as_deref().unwrap_or("")
        );
        let refspec = format!("{local}:{reference}");
        git(
            dir,
            &[
                "-c",
                &format!("remote.{remote}.mirror=false"),
                "push",
                "--no-follow-tags",
                "--recurse-submodules=no",
                &lease,
                "--",
                &remote,
                &refspec,
            ],
        )?;
        Ok(State::Done("Pushed".into()))
    } else {
        Ok(State::Done(
            if changed {
                "Committed"
            } else {
                "No document changes"
            }
            .into(),
        ))
    }
}

pub fn init(dir: &Path) -> Result<()> {
    if dir.read_dir().map_err(|e| e.to_string())?.next().is_some() {
        return Err("Choose an empty folder for the Git map".into());
    }
    git(dir, &["init", "-b", "main"])?;
    Ok(())
}
fn check(dir: &Path) -> Result<()> {
    if !dir.join(".git").is_dir()
        || dir.join(".git/MERGE_HEAD").exists()
        || !git(dir, &["diff", "--cached", "--name-only"])?.is_empty()
    {
        return Err(
            "Expected a dedicated repository without staged changes or a pending merge".into(),
        );
    }
    Ok(())
}
pub fn commit(dir: &Path) -> Result<()> {
    check(dir)?;
    let mut args = vec!["add", "--", MAP];
    if dir.join("map.media").is_dir() {
        args.push("map.media");
    }
    git(dir, &args)?;
    if !git(dir, &["diff", "--cached", "--name-only"])?.is_empty()
        && let Err(e) = git(dir, &["commit", "-m", "Update mind map"])
    {
        // Only undo staging of paths this operation added, including an unborn branch.
        let mut reset = vec!["reset", "--"];
        reset.extend_from_slice(&args[2..]);
        git(dir, &reset)?;
        return Err(e);
    }
    Ok(())
}
pub fn connect(dir: &Path, url: &str) -> Result<()> {
    check(dir)?;
    let url = url.trim();
    if url.contains(['\n', '\r', '\0'])
        || !(url.starts_with("https://") && !url.contains('@')
            || url.starts_with("git@")
            || url.starts_with("ssh://")
            || Path::new(url).is_absolute())
    {
        return Err("Expected an HTTPS or SSH repository address, or absolute path".into());
    }
    git(dir, &["remote", "add", "origin", url])?;
    Ok(())
}
pub fn history(dir: &Path) -> Result<Vec<(String, String)>> {
    let log = git(
        dir,
        &[
            "log",
            "-40",
            "--format=%H %ad  %s",
            "--date=short",
            "--",
            MAP,
        ],
    )?;
    Ok(log
        .lines()
        .filter_map(|s| s.split_once(' '))
        .map(|(hash, label)| (hash.to_owned(), format!("{}  {label}", &hash[..7])))
        .collect())
}
pub fn revision(dir: &Path, hash: &str) -> Result<document::Document> {
    records::parse(&snapshot(dir, hash)?)
}
fn clean(dir: &Path) -> Result<()> {
    check(dir)?;
    if !git(dir, &["status", "--porcelain"])?.is_empty() {
        return Err("The working folder changed; commit or move other files first".into());
    }
    Ok(())
}
fn head(dir: &Path, rev: &str) -> Result<String> {
    Ok(git(dir, &["rev-parse", "--verify", rev])?.trim().to_owned())
}
fn snapshot(dir: &Path, rev: &str) -> Result<String> {
    let spec = format!("{rev}:{MAP}");
    if git(dir, &["cat-file", "-s", &spec])?
        .trim()
        .parse::<u64>()
        .unwrap_or(u64::MAX)
        > 16 * 1024 * 1024
    {
        return Err("Map revision too large".into());
    }
    git(dir, &["show", &spec])
}
fn validate(dir: &Path, rev: &str) -> Result<()> {
    let tree = git(dir, &["ls-tree", "-rz", rev])?;
    let mut count = 0;
    for entry in tree.split_terminator('\0') {
        count += 1;
        let (info, path) = entry.split_once('\t').ok_or("Invalid Git tree")?;
        if count > 10000
            || !info.starts_with("100644 blob ")
            || !(path == MAP || path.starts_with("map.media/"))
        {
            return Err(
                "Sync requires a repository containing only map.records and map.media".into(),
            );
        }
    }
    records::parse(&snapshot(dir, rev)?)?;
    Ok(())
}
pub struct Review {
    pub dir: PathBuf,
    local: String,
    remote: String,
    base: String,
    pub conflicts: Vec<Conflict>,
    pub choices: Vec<Option<bool>>,
    pub rescued: usize,
}
pub enum State {
    Review(Review),
    Done(String),
}
fn push(dir: &Path) -> Result<State> {
    git(dir, &["push", "-u", "origin", "HEAD:refs/heads/main"])?;
    Ok(State::Done("Synced".into()))
}
pub fn sync(dir: &Path) -> Result<State> {
    clean(dir)?;
    let local = head(dir, "HEAD")?;
    validate(dir, &local)?;
    if git(dir, &["branch", "--show-current"])?.trim() != "main" {
        return Err("Sync expects the main branch".into());
    }
    if git(dir, &["ls-remote", "--heads", "origin", "refs/heads/main"])?.is_empty() {
        return push(dir);
    }
    git(dir, &["fetch", "--no-tags", "origin", "refs/heads/main"])?;
    let remote = head(dir, "FETCH_HEAD")?;
    validate(dir, &remote)?;
    let base = git(dir, &["merge-base", &local, &remote])?
        .trim()
        .to_owned();
    if remote == base {
        return push(dir);
    }
    if local == base {
        clean(dir)?;
        git(dir, &["merge", "--ff-only", &remote])?;
        return Ok(State::Done("Updated".into()));
    }
    let m = merge::three_way(
        &snapshot(dir, &base)?,
        &snapshot(dir, &local)?,
        &snapshot(dir, &remote)?,
        &[],
    )?;
    let review = Review {
        dir: dir.into(),
        local,
        remote,
        base,
        choices: vec![None; m.conflicts.len()],
        conflicts: m.conflicts,
        rescued: m.rescued,
    };
    if review.conflicts.is_empty() && review.rescued == 0 {
        finish(review)
    } else {
        Ok(State::Review(review))
    }
}
pub fn finish(review: Review) -> Result<State> {
    let Review {
        dir,
        local,
        remote,
        base,
        choices,
        ..
    } = review;
    let d = &dir;
    clean(d)?;
    if head(d, "HEAD")? != local {
        return Err("Local revision changed. Sync again.".into());
    }
    let picks = choices
        .into_iter()
        .collect::<Option<Vec<_>>>()
        .ok_or("Choose a version for each field")?;
    let m = merge::three_way(
        &snapshot(d, &base)?,
        &snapshot(d, &local)?,
        &snapshot(d, &remote)?,
        &picks,
    )?;
    let text = records::encode_project(&m.doc, m.project.as_ref())?;
    let result = git(d, &["merge", "--no-commit", "--no-ff", &remote]);
    if !d.join(".git/MERGE_HEAD").exists() {
        result?;
        return Err("Merge did not start".into());
    }
    let apply = || -> Result<()> {
        let unresolved = git(d, &["diff", "--name-only", "--diff-filter=U"])?;
        if unresolved.lines().any(|p| p != MAP) {
            return Err("Media conflict; both commits retained".into());
        }
        if unresolved.is_empty() {
            result?;
        }
        document::save(&d.join(MAP), &text).map_err(|e| e.to_string())?;
        git(d, &["add", "--", MAP])?;
        git(d, &["commit", "-m", "Merge mind map by topic and field"])?;
        Ok(())
    };
    if let Err(e) = apply() {
        git(d, &["merge", "--abort"])?;
        return Err(e);
    }
    push(d)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Document;
    fn identity(p: &Path) {
        git(p, &["config", "user.name", "Test"]).unwrap();
        git(p, &["config", "user.email", "test@example.invalid"]).unwrap();
    }
    fn write(p: &Path, d: &Document) {
        std::fs::write(p.join(MAP), records::encode(d).unwrap()).unwrap();
        commit(p).unwrap();
    }
    #[test]
    fn scoped_push_in_a_shared_repo_preserves_the_rest_of_the_index() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path();
        git(root, &["init", "--bare", "-b", "main", "remote"]).unwrap();
        let repo = root.join("shared");
        std::fs::create_dir(&repo).unwrap();
        git(&repo, &["init", "-b", "main"]).unwrap();
        identity(&repo);
        connect(&repo, root.join("remote").to_str().unwrap()).unwrap();
        let folder = repo.join("Maps");
        std::fs::create_dir(&folder).unwrap();
        let map = folder.join("Q[1].bts");
        let other = repo.join("README.md");
        std::fs::write(&map, "original").unwrap();
        std::fs::write(&other, "initial").unwrap();
        git(&repo, &["add", "."]).unwrap();
        git(&repo, &["commit", "-m", "Initial"]).unwrap();
        git(&repo, &["push", "-u", "origin", "main"]).unwrap();
        std::fs::write(&other, "staged separately").unwrap();
        git(&repo, &["add", "README.md"]).unwrap();
        std::fs::write(&map, "revised").unwrap();
        assert!(
            matches!(commit_document(&map, false, true).unwrap(), State::Done(s) if s == "Pushed")
        );
        assert_eq!(
            git(&repo, &["show", "origin/main:Maps/Q[1].bts"]).unwrap(),
            "revised"
        );
        assert_eq!(
            git(&repo, &["show", "origin/main:README.md"]).unwrap(),
            "initial"
        );
        assert_eq!(
            git(&repo, &["show", ":README.md"]).unwrap(),
            "staged separately"
        );
        git(&repo, &["commit", "-m", "Unpublished other work"]).unwrap();
        std::fs::write(&map, "another change").unwrap();
        assert!(matches!(commit_document(&map, false, true), Err(e) if e.contains("other files")));
        assert_ne!(
            head(&repo, "origin/main").unwrap(),
            head(&repo, "HEAD").unwrap()
        );
    }
    #[test]
    fn new_scoped_document_leaves_staged_sibling_uncommitted_on_an_unborn_branch() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path();
        init(p).unwrap();
        identity(p);
        let map = p.join("x.bts");
        std::fs::write(&map, "doc").unwrap();
        std::fs::write(p.join("other"), "staged").unwrap();
        git(p, &["add", "other"]).unwrap();
        assert!(commit_document(&map, false, false).is_ok());
        assert_eq!(
            git(p, &["ls-tree", "--name-only", "HEAD"]).unwrap(),
            "x.bts\n"
        );
        assert_eq!(
            git(p, &["diff", "--cached", "--name-only"]).unwrap(),
            "other\n"
        );
    }
    #[test]
    fn two_clones() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path();
        git(dir, &["init", "--bare", "-b", "main", "remote"]).unwrap();
        let a = dir.join("a");
        let b = dir.join("b");
        std::fs::create_dir(&a).unwrap();
        init(&a).unwrap();
        identity(&a);
        connect(&a, dir.join("remote").to_str().unwrap()).unwrap();
        let mut d = Document::new();
        d.insert(1, 1, "Item");
        write(&a, &d);
        sync(&a).unwrap();
        git(dir, &["clone", "remote", "b"]).unwrap();
        identity(&b);
        let mut other = d.clone();
        d.topics[1].title = "Local".into();
        other.topics[1].checked = Some(true);
        write(&a, &d);
        write(&b, &other);
        sync(&a).unwrap();
        sync(&b).unwrap();
        sync(&a).unwrap();
        let mut d = records::parse(&snapshot(&a, "HEAD").unwrap()).unwrap();
        assert_eq!(d.topics[1].title, "Local");
        assert_eq!(d.topics[1].checked, Some(true));
        other = d.clone();
        other.topics[1].title = "B".into();
        d.topics[1].title = "A".into();
        write(&a, &d);
        write(&b, &other);
        sync(&a).unwrap();
        let versions = history(&b).unwrap();
        assert!(versions.len() >= 3);
        assert_eq!(revision(&b, &versions[0].0).unwrap().topics[1].title, "B");
        let State::Review(mut r) = sync(&b).unwrap() else {
            panic!()
        };
        assert_eq!(r.conflicts.len(), 1);
        r.choices[0] = Some(true);
        finish(r).unwrap();
        assert_eq!(
            records::parse(&snapshot(&b, "HEAD").unwrap())
                .unwrap()
                .topics[1]
                .title,
            "A"
        );
    }
}
