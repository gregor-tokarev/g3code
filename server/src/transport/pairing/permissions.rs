use crate::{Edit, Request, WorkspaceAction};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
pub enum Scope {
    #[value(name = "orchestration:read")]
    View,
    #[value(name = "orchestration:operate")]
    Operate,
    #[value(name = "settings:write")]
    Settings,
    #[value(name = "providers:manage")]
    Providers,
    #[value(name = "diagnostics:read")]
    Diagnostics,
    #[value(name = "terminal:read")]
    TerminalRead,
    #[value(name = "terminal:operate")]
    TerminalUse,
    #[value(name = "source-control:write")]
    Git,
    #[value(name = "filesystem:read")]
    Read,
    #[value(name = "filesystem:write")]
    Write,
}

impl Scope {
    pub fn name(&self) -> String {
        use clap::ValueEnum;
        self.to_possible_value()
            .expect("scope has a CLI name")
            .get_name()
            .to_owned()
    }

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
pub fn permits(scopes: &[Scope], req: &Request) -> bool {
    use Scope::*;
    use WorkspaceAction as W;
    let has = |s| scopes.contains(&s);
    if !has(View) {
        return false;
    }
    // A direct desktop connection can already read this server's history.
    // Its agents must never use this server's outgoing machine links to
    // obtain a second hop. Apply the same rule to queued replacements.
    let references = match req {
        Request::Send(_, p)
        | Request::SubmitDraft(_, p)
        | Request::SubmitInWorktree(_, _, p)
        | Request::Redirect(_, _, p)
        | Request::Stash(_, p)
        | Request::Task(_, crate::TaskAction::Create(_, p)) => &p.readable_threads[..],
        Request::Task(_, crate::TaskAction::Save(task)) => &task.prompt.readable_threads,
        Request::Edit(_, Edit::UpdateQueued { replacement, .. }) => &replacement.readable_threads,
        Request::SubmitModels(_, batch) => &batch.readable_threads,
        _ => &[],
    };
    if references.iter().any(|r| r.environment.is_some()) {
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
        | Request::SetUsageHistory { .. }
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
        | Request::InspectThread(_)
        | Request::ThreadActivity(_)
        | Request::History(_)
        | Request::ReadTranscript(_)
        | Request::Search(_)
        | Request::SearchMessages(_) => true,
        Request::PrepareTriage
        | Request::AttachTranscript { .. }
        | Request::StageAttachment(_)
        | Request::CancelUpload(_) => has(Operate) && has(Write),
        Request::ReadAttachment(..) => has(Read),
        Request::HostResources => has(Diagnostics),
        Request::ReadUsageHistory => has(Diagnostics) && has(Read),
        Request::Terminals(_) | Request::Scrollback(..) => has(TerminalRead),
        Request::Terminal(..) => has(TerminalUse) && has(TerminalRead),
        Request::Settings(_) => has(Settings),
        Request::SetModelPrices { .. } => has(Settings) && has(Diagnostics),
        Request::SetActions { .. } => has(Settings) && has(TerminalRead) && has(TerminalUse),
        Request::AddAgent {
            activate_builtin,
            driver,
            variables,
            runtime,
            ..
        } => {
            has(Providers)
                && !activate_builtin
                && driver.is_none()
                && variables.is_empty()
                && runtime.is_empty()
        }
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
        Request::ViewProject(_, _, action) => has(Read) && action.can_view_project(),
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
        // Opening an existing directory performs the same operation as
        // AddProject. Never permit creation or a clone through this branch.
        Request::OpenProjectFolder {
            create: false,
            origin: None,
            ..
        } => has(Operate) && has(Read),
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
        Request::RecoverWorkspace { project, .. } => {
            has(Operate) && has(Read) && (project.is_none() || has(Settings))
        }
        Request::Edit(_, Edit::LeaveMissing(_)) => has(Operate) && has(Read),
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
        | Request::CancelGit(_)
        | Request::CancelWorktree(..)
        | Request::SubmitModels(..)
        | Request::SubmitInWorktree(..) => has(Operate) && has(Git),
        Request::Edit(
            _,
            Edit::RewindWithFiles {
                rollback_files: true,
                ..
            },
        ) => has(Operate) && has(Write),
        Request::AnswerWithFiles { .. } => has(Operate) && has(Write),
        Request::Edit(_, Edit::AdoptThread) => Scope::STANDARD.into_iter().all(has),
        Request::Edit(..)
        | Request::SetThreadGroup { .. }
        | Request::PlaceThreads(_)
        | Request::New { .. }
        | Request::Fork(..)
        | Request::SideChat(..)
        | Request::RenameProject(..)
        | Request::RemoveProject(_)
        | Request::Send(..)
        | Request::PostMessage { .. }
        | Request::SubmitDraft(..)
        | Request::Redirect(..)
        | Request::Steer(..)
        | Request::SteerQueued(..)
        | Request::Interrupt(_)
        | Request::Answer(..)
        | Request::AnswerText(..)
        | Request::Stash(..)
        | Request::RestoreStash(..)
        | Request::RemoveStash(_)
        | Request::Task(..) => has(Operate),
    }
}
