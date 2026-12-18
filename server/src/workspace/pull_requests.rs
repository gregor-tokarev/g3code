use super::*;
use crate::protocol::PullAction;

const FIELDS: &str = "number,url,state,title,author,headRefName,headRefOid,baseRefName,updatedAt,additions,deletions,isDraft,statusCheckRollup,isCrossRepository,mergeable";

pub(super) fn lookup(cwd: &Path, repo: &str, number: u64) -> Result<LinkedPull> {
    let url = format!("https://github.com/{repo}/pull/{number}");
    let raw = run_with_timeout(
        cwd,
        "gh",
        &["pr", "view", &url, "--json", FIELDS],
        Some(2 << 20),
        18,
    )?
    .context("Pull request data too large")?;
    let pull = LinkedPull::from_github(&serde_json::from_str(&raw)?)?;
    ensure!(
        pull.url.eq_ignore_ascii_case(&url) && pull.number == number,
        "Unexpected pull request URL"
    );
    Ok(pull)
}

// Discovery never writes a thread link. A fork can have the very same branch
// name, so use the checkout's origin and reject cross-repository matches.
pub(super) fn branch(cwd: &Path) -> Result<Option<LinkedPull>> {
    let Some(repo) = github_repo(cwd) else {
        return Ok(None);
    };
    let head = run(cwd, "git", &["branch", "--show-current"])?;
    let head = head.trim();
    if head.is_empty() {
        return Ok(None);
    }
    let raw = run_with_timeout(
        cwd,
        "gh",
        &[
            "pr",
            "list",
            "--repo",
            &format!("github.com/{repo}"),
            "--state",
            "open",
            "--head",
            head,
            "--limit",
            "10",
            "--json",
            FIELDS,
        ],
        Some(2 << 20),
        8,
    )?
    .context("Pull request data too large")?;
    for data in serde_json::from_str::<Vec<serde_json::Value>>(&raw)? {
        if data["isCrossRepository"] != false || data["headRefName"] != head {
            continue;
        }
        let pull = LinkedPull::from_github(&data)?;
        if pull.state == "OPEN"
            && pull
                .url
                .eq_ignore_ascii_case(&format!("https://github.com/{repo}/pull/{}", pull.number))
        {
            return Ok(Some(pull));
        }
    }
    Ok(None)
}

pub(super) fn change(cwd: &Path, input: &str, head: &str, action: PullAction) -> Result<R> {
    use PullAction::*;
    let (repo, number) = LinkedPull::reference(input, None).map_err(anyhow::Error::msg)?;
    let url = format!("https://github.com/{repo}/pull/{number}");
    ensure!(
        input.eq_ignore_ascii_case(&url),
        "Use a canonical GitHub pull request URL"
    );
    let checked = |s: &str| -> Result<()> {
        ensure!(
            !s.trim().is_empty()
                && s.len() <= 128
                && !s.starts_with('-')
                && !s.contains([',', '\n', '\r']),
            "Enter a single name"
        );
        Ok(())
    };
    let args = match &action {
        Merge | Squash | Rebase => {
            ensure!(
                head.len() == 40 && head.bytes().all(|c| c.is_ascii_hexdigit()),
                "Refresh this pull request to confirm its latest commit."
            );
            let method = match action {
                Squash => "--squash",
                Rebase => "--rebase",
                _ => "--merge",
            };
            vec!["merge", url.as_str(), method, "--match-head-commit", head]
        }
        Close => vec!["close", &url],
        Reopen => vec!["reopen", &url],
        Draft => vec!["ready", &url, "--undo"],
        Ready => vec!["ready", &url],
        AddLabel(s) | RemoveLabel(s) | RequestReview(s) | RemoveReviewer(s) => {
            checked(s)?;
            let flag = match action {
                AddLabel(_) => "--add-label",
                RemoveLabel(_) => "--remove-label",
                RequestReview(_) => "--add-reviewer",
                _ => "--remove-reviewer",
            };
            vec!["edit", &url, flag, s.as_str()]
        }
    };
    run(cwd, "gh", &[&["pr"][..], &args].concat())?;
    Ok(R::PullChanged(url))
}

pub(crate) fn checkout(
    cwd: &Path,
    home: &Path,
    url: &str,
    head: &str,
    separate: bool,
    id: Id,
) -> Result<(LinkedPull, PathBuf, String)> {
    let (repo, number) = LinkedPull::reference(url, None).map_err(anyhow::Error::msg)?;
    ensure!(
        github_repo(cwd).is_some_and(|r| r.eq_ignore_ascii_case(&repo)),
        "The project remote changed. Refresh pull requests."
    );
    let data = pull_detail(cwd, url)?;
    ensure!(
        head.len() == 40
            && head.bytes().all(|c| c.is_ascii_hexdigit())
            && data["headRefOid"] == head,
        "The PR changed. Refresh and check the latest commit."
    );
    let pull = LinkedPull::from_github(&data)?;
    let git = |args: &[&str]| run(cwd, "git", args);
    if !separate {
        ensure!(
            git(&["status", "--porcelain", "--untracked-files=normal"])?.is_empty(),
            "Commit or stash your changes, or use a separate worktree."
        );
    }
    let names = git(&["remote"])?;
    let remote = branches::primary(&names).context("No project remote")?;
    ensure!(
        !remote.starts_with('-')
            && github_remote(&git(&["remote", "get-url", remote])?)
                .is_some_and(|r| r.eq_ignore_ascii_case(&repo)),
        "Invalid GitHub remote"
    );
    // Fetch only the advertised PR head. Never force-update a local branch.
    git(&[
        "-c",
        "credential.https://github.com.helper=!gh auth git-credential",
        "fetch",
        "--no-tags",
        "--no-recurse-submodules",
        remote,
        &format!("refs/pull/{number}/head"),
    ])?;
    ensure!(
        git(&["rev-parse", "--verify", "FETCH_HEAD^{commit}"])?.trim() == head,
        "The PR changed during checkout. Refresh and try again."
    );
    let branch = if separate || data["isCrossRepository"] == true {
        pull.review_branch(id)
    } else {
        pull.head_ref_name.clone()
    };
    ensure!(
        git(&["check-ref-format", "--branch", &branch])?.trim_end() == branch,
        "Invalid PR branch"
    );
    let path = if separate {
        let parent = home.join("worktrees");
        fs::create_dir_all(&parent)?;
        let path = parent.canonicalize()?.join(id.to_string());
        git(&[
            "worktree",
            "add",
            "-b",
            &branch,
            path.to_str().context("Non-UTF8 path")?,
            head,
        ])?;
        path
    } else {
        let reference = format!("refs/heads/{branch}");
        let local = git(&["for-each-ref", "--format=%(objectname)", &reference])?;
        if local.trim().is_empty() {
            git(&[
                "checkout",
                "--no-overwrite-ignore",
                "-b",
                &branch,
                head,
                "--",
            ])?;
        } else {
            ensure!(
                local.trim() == head,
                "The local branch points to another commit. Use a separate worktree."
            );
            git(&["checkout", "--no-overwrite-ignore", &branch, "--"])?;
        }
        cwd.to_path_buf()
    };
    super::invalidate_repo_cache(cwd);
    Ok((pull, path, branch))
}
