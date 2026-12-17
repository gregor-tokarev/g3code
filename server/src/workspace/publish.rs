use super::*;
use crate::protocol::PublishRepository;

/// Only reached by an explicit Publish request. A failed creation must never
/// fall through to a push to a repository that already existed.
pub(super) fn github(root: &Path, home: &Path, plan: PublishRepository) -> Result<R> {
    let git = |args: &[&str]| run(root, "git", args);
    let gh = |args: &[&str]| run(home, "gh", args);
    let PublishRepository {
        account,
        branch,
        repository,
        private,
        remote,
        ssh,
    } = plan;
    ensure!(
        LinkedPull::reference("#1", Some(&repository)).is_ok()
            && !repository.to_ascii_lowercase().ends_with(".git"),
        "Enter a repository as owner/name without the .git extension."
    );
    let (owner, name) = repository
        .split_once('/')
        .context("Missing repository owner")?;
    ensure!(
        github_login(home).as_deref() == Some(&account),
        "GitHub account changed. Reopen Publish repository."
    );
    ensure!(
        !remote.is_empty()
            && !remote.starts_with(['-', '.'])
            && remote
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-._".contains(&c)),
        "Enter a valid remote name."
    );
    git(&["check-ref-format", &format!("refs/remotes/{remote}/HEAD")])?;
    ensure!(
        !git(&["remote"])?.lines().any(|s| s == remote),
        "Remote {remote} already exists."
    );
    let reference = format!("refs/heads/{branch}");
    ensure!(
        git(&["symbolic-ref", "HEAD"])?.trim() == reference,
        "Branch changed. Reopen Publish repository."
    );
    let commit = git(&[
        "for-each-ref",
        "--format=%(refname) %(objectname)",
        &reference,
    ])?;
    let head = commit
        .lines()
        .find_map(|s| s.strip_prefix(&format!("{reference} ")));
    let login = gh(&["api", "--hostname", "github.com", "user", "--jq", ".login"])?;
    ensure!(
        login.trim().eq_ignore_ascii_case(&account),
        "GitHub account changed. Reopen Publish repository."
    );
    let target = if owner.eq_ignore_ascii_case(&account) {
        "user/repos".to_string()
    } else {
        format!("orgs/{owner}/repos")
    };
    let created = gh(&[
        "api",
        "--hostname",
        "github.com",
        "--method",
        "POST",
        &target,
        "-f",
        &format!("name={name}"),
        "-F",
        &format!("private={private}"),
        "--jq",
        ".full_name",
    ])?;
    ensure!(
        created.trim().eq_ignore_ascii_case(&repository),
        "GitHub returned a different repository. Check GitHub before trying again."
    );
    let url = if ssh {
        format!("git@github.com:{repository}.git")
    } else {
        format!("https://github.com/{repository}.git")
    };
    git(&["remote", "add", &remote, &url]).with_context(|| {
        format!("Created {repository} on GitHub. Could not add the remote {remote}.")
    })?;
    let Some(head) = head else {
        return Ok(R::Output("Repository created".into(), repository));
    };
    let push_urls = git(&["remote", "get-url", "--all", "--push", &remote])?;
    ensure!(
        push_urls.trim() == url && git(&["rev-parse", "--verify", &reference])?.trim() == head,
        "Created {repository} on GitHub. The push URL or branch changed, so nothing was pushed."
    );
    git(&["push", "--set-upstream", "--", &remote, &format!("{reference}:{reference}")])
        .with_context(||format!("Created {repository} on GitHub. Push failed. Check {remote} and push {branch} manually."))?;
    Ok(R::Output("Repository published".into(), repository))
}
