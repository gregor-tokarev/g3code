use crate::{Edit, Request, WorkspaceAction};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Scope {
    View,
    Operate,
    Settings,
    Providers,
    Diagnostics,
    TerminalRead,
    TerminalUse,
    Git,
    Read,
    Write,
}

impl Scope {
    pub const STANDARD: [Self; 10] = [
        Self::View,
        Self::Operate,
        Self::Settings,
        Self::Providers,
        Self::Diagnostics,
        Self::TerminalRead,
        Self::TerminalUse,
        Self::Git,
        Self::Read,
        Self::Write,
    ];
    pub const READ_ONLY: [Self; 4] = [
        Self::View,
        Self::Diagnostics,
        Self::TerminalRead,
        Self::Read,
    ];
}

/// Enforce each capability before a command can reach the engine or its work queue.
/// Viewing the environment is mandatory for the desktop's broadcast subscription.
pub(crate) fn permits(scopes: &[Scope], req: &Request) -> bool {
    use Scope::*;
    use WorkspaceAction as W;
    let has = |s| scopes.contains(&s);
    if !has(View) {
        return false;
    }
    match req {
        Request::Workflow(action) => {
            use crate::WorkflowRequest::*;
            match action {
                Configure { .. } => has(Settings) && has(TerminalUse),
                Save { .. } | Delete { .. } | Store { .. } | Start { .. } => has(TerminalUse),
                List | Read(_) => has(Scope::Read),
                Cancel(..) | Resume(_) | Signal { .. } => has(Operate),
            }
        }
        Request::ListUnusedWorktrees
        | Request::Link(_)
        | Request::Generator(_)
        | Request::SetCleanup(..)
        | Request::SetAutoPull(..)
        | Request::AddQuotaSource { .. }
        | Request::RemoveQuotaSource(..)
        | Request::RefreshQuotas
        | Request::RemoveUnusedWorktree(_)
        | Request::ProviderEnvironment(_)
        | Request::ResetProvider(_)
        | Request::SetProviderRuntime { .. }
        | Request::SetProviderVariable { .. } => false,
        Request::Snapshot
        | Request::History(_)
        | Request::Search(_)
        | Request::SearchMessages(_) => true,
        Request::HostResources => has(Diagnostics),
        Request::Terminals(_) | Request::Scrollback(..) => has(TerminalRead),
        Request::Terminal(..) => has(TerminalUse) && has(TerminalRead),
        Request::Settings(_) => has(Settings),
        Request::SetActions { .. } => has(Settings) && has(TerminalRead) && has(TerminalUse),
        Request::AddAgent {
            driver,
            variables,
            runtime,
            ..
        } => has(Providers) && driver.is_none() && variables.is_empty() && runtime.is_empty(),
        Request::RemoveAgent(_) | Request::RefreshProviders => has(Providers),
        Request::CheckoutPull { .. } => false,
        Request::PullDetail(_) | Request::PullDiff(_) => has(Operate) && has(Read),
        Request::GithubRepository(_)
        | Request::Inbox { .. }
        | Request::ProjectSources
        | Request::SourceTools
        | Request::RefreshProjectFile(_)
        | Request::BrowseFolders(_)
        | Request::Repository(..) => has(Read),
        Request::TrackFolder { .. } => has(Operate) && has(Read),
        Request::DesktopTree(..) | Request::DesktopRead(..) => false,
        Request::ProjectFile(_, _, action) => {
            has(Read) && matches!(action, W::Files(_) | W::Read(_))
        }
        Request::Workspace(_, action) => match action {
            W::Status
            | W::BranchSummary { .. }
            | W::Files(_)
            | W::RecentFiles
            | W::MentionPaths
            | W::Find(_)
            | W::SearchContents(..)
            | W::Compare(..)
            | W::ShowCommit(_)
            | W::TurnDiff(..)
            | W::Uncommitted(_)
            | W::DiffIgnoringSpace(_)
            | W::Read(_)
            | W::Diff(_)
            | W::Review { .. }
            | W::Branches
            | W::History
            | W::CommitList
            | W::CommitsSince(_)
            | W::ComparisonRefs
            | W::BranchPull
            | W::PullRequests
            | W::Issues
            | W::Scripts
            | W::Skills
            | W::SkillCatalog => has(Read),
            // Paired viewers can read project files, never provider home files.
            W::ProviderSkills { .. } => false,
            W::Save(..) => has(Write),
            W::LinkPull(_) | W::UseCheckout(_) | W::UsePreviousCheckout(_) => {
                has(Operate) && has(Read)
            }
            W::ChangePull { .. } => has(Git) && has(Read) && has(Operate),
            W::Switch(_)
            | W::SwitchRemote(_)
            | W::Branch(_)
            | W::Commit(_)
            | W::CommitChanges { .. }
            | W::Stage(_)
            | W::Unstage(_)
            | W::Pull
            | W::Push
            | W::PushReviewed(_)
            | W::Publish(_)
            | W::NewPullRequest(..)
            | W::Worktree(_)
            | W::Init => has(Git),
        },
        Request::OpenProjectFolder {
            origin: Some(source),
            ..
        } if crate::workspace::local_clone_path(source) => {
            has(Operate) && has(Write) && has(Git) && has(Read)
        }
        Request::CreateProject { .. }
        | Request::OpenProjectFolder { .. }
        | Request::Edit(_, Edit::Promote(_)) => has(Operate) && has(Write) && has(Git),
        Request::RemoveProjectAndThreads(_) => has(Operate) && has(Settings),
        Request::ScanHistory(_)
        | Request::ImportHistory { .. }
        | Request::AddProject(_)
        | Request::Import { .. } => has(Operate) && has(Read),
        Request::New {
            checkout_from: Some(_),
            ..
        } => has(Operate) && has(Read),
        Request::New {
            planned_worktree: Some(_),
            ..
        }
        | Request::CancelWorktree(..)
        | Request::SubmitInWorktree(..) => has(Operate) && has(Git),
        Request::Edit(
            _,
            Edit::RewindWithFiles {
                rollback_files: true,
                ..
            },
        ) => has(Operate) && has(Write),
        Request::Edit(..)
        | Request::New { .. }
        | Request::Fork(..)
        | Request::SideChat(..)
        | Request::RenameProject(..)
        | Request::RemoveProject(_)
        | Request::Send(..)
        | Request::SubmitDraft(..)
        | Request::Redirect(..)
        | Request::Steer(..)
        | Request::SteerQueued(..)
        | Request::Interrupt(_)
        | Request::Answer(..)
        | Request::Stash(..)
        | Request::RestoreStash(..)
        | Request::RemoveStash(_)
        | Request::Task(..) => has(Operate),
    }
}
