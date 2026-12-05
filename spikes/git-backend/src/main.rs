//! Times status, diff, blame and log of one repository with gix, git2 and the git CLI.
//! Usage: git-backend-spike <repository> <modified file> <blame file>

use std::error::Error;
use std::path::Path;
use std::process::Command;
use std::time::Instant;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const LOG_LIMIT: usize = 200;
const RUNS: usize = 5;

/// Median of several runs in milliseconds, with what the last run found.
fn time(name: &str, runs: usize, mut work: impl FnMut() -> Result<usize>) {
    let mut times = Vec::new();
    let mut found = Ok(0);
    for _ in 0..runs {
        let start = Instant::now();
        found = work();
        times.push(start.elapsed().as_secs_f64() * 1000.0);
        if found.is_err() {
            break;
        }
    }
    times.sort_by(f64::total_cmp);
    match found {
        Ok(count) => println!("{name:<14} {:>10.1} ms  ({count})", times[times.len() / 2]),
        Err(err) => println!("{name:<14} failed: {err}"),
    }
}

fn cli(repo: &Path, args: &[&str]) -> Result<usize> {
    let output = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .output()?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned().into());
    }
    Ok(output
        .stdout
        .split(|&b| b == b'\n')
        .filter(|l| !l.is_empty())
        .count())
}

fn git2_status(path: &Path) -> Result<usize> {
    let repo = git2::Repository::open(path)?;
    let mut options = git2::StatusOptions::new();
    options.include_untracked(true).recurse_untracked_dirs(true);
    Ok(repo.statuses(Some(&mut options))?.len())
}

fn gix_status(path: &Path) -> Result<usize> {
    let repo = gix::open(path)?;
    let items = repo
        .status(gix::progress::Discard)?
        .untracked_files(gix::status::UntrackedFiles::Files)
        .into_iter(None)?;
    let mut count = 0;
    for item in items {
        item?;
        count += 1;
    }
    Ok(count)
}

fn git2_diff(path: &Path, file: &str) -> Result<usize> {
    let repo = git2::Repository::open(path)?;
    let mut options = git2::DiffOptions::new();
    options.pathspec(file);
    let diff = repo.diff_index_to_workdir(None, Some(&mut options))?;
    let mut lines = 0;
    diff.print(git2::DiffFormat::Patch, |_, _, _| {
        lines += 1;
        true
    })?;
    Ok(lines)
}

/// Reads the staged and the working text and compares them line by line.
fn gix_diff(path: &Path, file: &str) -> Result<usize> {
    let repo = gix::open(path)?;
    let index = repo.index_or_empty()?;
    let entry = index
        .entry_by_path(file.into())
        .ok_or("file is not tracked")?;
    let before = repo.find_object(entry.id)?.data.clone();
    let after = std::fs::read(path.join(file))?;
    let input = gix::diff::blob::InternedInput::new(before.as_slice(), after.as_slice());
    let diff = gix::diff::blob::Diff::compute(gix::diff::blob::Algorithm::Histogram, &input);
    Ok(diff.hunks().count())
}

fn git2_blame(path: &Path, file: &str) -> Result<usize> {
    let repo = git2::Repository::open(path)?;
    Ok(repo.blame_file(Path::new(file), None)?.len())
}

fn gix_blame(path: &Path, file: &str) -> Result<usize> {
    let mut repo = gix::open(path)?;
    repo.object_cache_size_if_unset(64 * 1024 * 1024);
    let head = repo.head_id()?.detach();
    let outcome = repo.blame_file(file.into(), head, Default::default())?;
    Ok(outcome.entries.len())
}

fn git2_log(path: &Path) -> Result<usize> {
    let repo = git2::Repository::open(path)?;
    let mut walk = repo.revwalk()?;
    walk.set_sorting(git2::Sort::NONE)?;
    walk.push_head()?;
    let mut count = 0;
    for id in walk.take(LOG_LIMIT) {
        repo.find_commit(id?)?.summary_bytes();
        count += 1;
    }
    Ok(count)
}

fn gix_log(path: &Path) -> Result<usize> {
    let repo = gix::open(path)?;
    let walk = repo
        .head_id()?
        .ancestors()
        .sorting(gix::revision::walk::Sorting::ByCommitTime(
            Default::default(),
        ))
        .all()?;
    let mut count = 0;
    for info in walk.take(LOG_LIMIT) {
        info?.object()?.message()?.summary();
        count += 1;
    }
    Ok(count)
}

/// Whether a commit made with each backend runs the `pre-commit` hook, in a fresh repository.
fn hooks(dir: &Path) -> Result<()> {
    let repo_dir = dir.join("hooks");
    let _ = std::fs::remove_dir_all(&repo_dir);
    std::fs::create_dir_all(&repo_dir)?;
    cli(&repo_dir, &["init", "-q"])?;
    cli(&repo_dir, &["config", "user.name", "spike"])?;
    cli(
        &repo_dir,
        &["config", "user.email", "spike@example.invalid"],
    )?;
    let marker = repo_dir.join(".git").join("hook-ran");
    std::fs::write(
        repo_dir.join(".git/hooks/pre-commit"),
        "#!/bin/sh\ntouch .git/hook-ran\n",
    )?;
    let report = |name: &str| {
        println!("{name:<14} pre-commit hook ran: {}", marker.exists());
        let _ = std::fs::remove_file(&marker);
    };

    std::fs::write(repo_dir.join("a.txt"), "a\n")?;
    cli(&repo_dir, &["add", "a.txt"])?;
    cli(&repo_dir, &["commit", "-qm", "cli"])?;
    report("git CLI");

    let repo = git2::Repository::open(&repo_dir)?;
    let mut index = repo.index()?;
    let tree = repo.find_tree(index.write_tree()?)?;
    let who = repo.signature()?;
    let parent = repo.head()?.peel_to_commit()?;
    repo.commit(Some("HEAD"), &who, &who, "git2", &tree, &[&parent])?;
    report("git2");

    let repo = gix::open(&repo_dir)?;
    let head = repo.head_id()?;
    let tree = repo.head_commit()?.tree_id()?;
    repo.commit("HEAD", "gix", tree, [head.detach()])?;
    report("gix");
    Ok(())
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let usage = "usage: <repository> <modified file> <blame file>";
    let repo = std::path::PathBuf::from(args.next().ok_or(usage)?);
    let changed = args.next().ok_or(usage)?;
    let blamed = args.next().ok_or(usage)?;

    println!("-- status (worktree, index, untracked)");
    time("git CLI", RUNS, || {
        cli(
            &repo,
            &["status", "--porcelain=v2", "--untracked-files=all"],
        )
    });
    time("git2", RUNS, || git2_status(&repo));
    time("gix", RUNS, || gix_status(&repo));
    println!("-- diff of one modified file");
    time("git CLI", RUNS, || cli(&repo, &["diff", "--", &changed]));
    time("git2", RUNS, || git2_diff(&repo, &changed));
    time("gix", RUNS, || gix_diff(&repo, &changed));
    // Over a network share only status, diff and log are of interest.
    if std::env::var_os("SPIKE_SHORT").is_some() {
        println!("-- log, {LOG_LIMIT} commits");
        time("git CLI", 3, || {
            cli(&repo, &["log", "-200", "--format=%H %s"])
        });
        time("git2", 3, || git2_log(&repo));
        time("gix", 3, || gix_log(&repo));
        return Ok(());
    }
    println!("-- blame {blamed}");
    time("git CLI", 3, || {
        cli(&repo, &["blame", "--porcelain", "--", &blamed])
    });
    time("git2", 3, || git2_blame(&repo, &blamed));
    time("gix", 3, || gix_blame(&repo, &blamed));
    println!("-- log, {LOG_LIMIT} commits");
    time("git CLI", RUNS, || {
        cli(&repo, &["log", "-200", "--format=%H %s"])
    });
    time("git2", RUNS, || git2_log(&repo));
    time("gix", RUNS, || gix_log(&repo));
    println!("-- hooks");
    if let Some(parent) = repo.parent() {
        hooks(parent)?;
    }
    Ok(())
}
