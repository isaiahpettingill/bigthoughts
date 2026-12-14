//! Explicit desktop Git sync. Only a dedicated map.records repository is managed.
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
