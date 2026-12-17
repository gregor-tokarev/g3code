# Git in Thread details

I compared T3 Code 0.1.15 and G3 on separate Linux X11 displays. Both used signed-out, disposable profiles and the same temporary Willow checkout. Each app could reach only its own loopback network. Git could access a local bare repository through the file protocol. The 32 pairs listed in `target/pass4/details-summary/reviewed.txt` have matching filenames in `reference` and `native`. Four pairs use 800 × 780 and 28 use 1316 × 768. Suffix 0 marks the original build, 1 an intermediate build and 3 the final build for this review.

The branch `release/cedar` added three lines in a local commit on top of `origin/main`. A partly staged file added four more lines and an untracked file added one. The comparison spans eight additions. Five lines were available to commit.

| Captures under `summary-*` | What I saw |
| --- | --- |
| `narrow0`, `wide0`, `diffsettled0` | T3 showed “vs origin/main” and +8. G3 showed “Uncommitted” and +5 even though both Diff panels listed all three files and +8. |
| `narrow3`, `wide3`, `dropdown1` | Both cards showed “vs origin/main” and +8. T3 offered “Commit, push & PR” for the local file remote. G3 offered “Commit & push” with individual Commit and Push choices. |
| `compare1`, `snapshot1`, `return1`, `reopen1`, `automatic1` | Selecting the local `cedar-snapshot` branch in Diff changed both totals to +5. Reopening Changes kept that choice. Automatic restored +8. Both cards shortened the long branch name, with slightly different truncation. |
| `overlap*` | Replacing two committed lines with one new line produced +7 against origin/main and +6/−2 against the local snapshot. Both apps showed the same totals in Diff and Details. |
| `reset1`, `settled1`, `refresh1`, `fresh1` | After restoring the file, T3 initially retained +7 while G3 showed +8. Refreshing Diff brought both to +8. |
| `committed3`, `committeddiff3`, `clean*` | After a local commit both apps still showed +8 against origin/main. G3 offered Push. T3 offered Push & create PR. Selecting a comparison branch at the current commit gave both cards +0/−0. The ordering of local refs and the empty Diff headings differed. |

Five additional G3-only captures are in `checkpoints`. In `dialog1` the untracked file was incorrectly shown as +0. In `dialog3` Branch.md shows +4, River.md +1 and the selected total +5. I entered a local message in `message3` and committed only in the disposable checkout. G3 paused at “Push HEAD to origin?” in `confirm3`. I pressed Escape in `cancel3` and verified the bare remote still contained only its original main commit.

I did not run the T3 combined action, push a branch, publish a repository or open a pull request. The GitHub-specific continuation after a successful push remains unverified. The temporary checkout and profiles were removed.

## Git quick actions

I reviewed another 116 pairs from T3 Code 0.1.15 and G3 in separate disposable Linux profiles. Each line in `target/pass4/git-quick/reviewed.txt` names a PNG in both `reference` and `native`. There are 106 pairs at 1316 × 768 and 10 at 800 × 780. In `quick-diverged4-1`, for example, 4 identifies the G3 build and 1 the interaction. Build 0 shows the initial comparison. Builds 1 through 4 show successive changes.

| Captures under `quick-*` | What I saw |
| --- | --- |
| `willow0`, `pine3`, `dirty3*`, `aheadsettled4*` | Both apps hid Git actions on a clean draft with no local commits to push. Adding a file on main offered Commit & push. After a local commit, both offered Push and explained why Commit and Create PR were disabled. T3 took longer to refresh in `ahead4*`. |
| `localedit1*`, `local1*`, `named1*`, `feature3*` | With no remote, both offered Commit for edits and Publish repository for a clean checkout. T3 needed a restart after removing the remote. Both recognized the local remote named willow. G3 requires origin for Push. On a branch ahead of origin/main without an upstream, G3 offered Push and explained why the file remote could not create a PR. T3 offered Push & create PR. |
| `behind4*`, `namedbehind1*`, `pull1`, `pull2`, `pull4` | A clean branch one commit behind showed Pull and a warning in the menu. Both apps fast-forwarded to the same file contents from local bare repositories. G3 initially opened the output panel. In builds 2 and 4 it kept Details visible and displayed a success message. |
| `diverged0*`, `diverged4*`, `divergededit2*` | One local and one upstream commit disabled Sync ref. The hint explained how to proceed. The arrow no longer opened a menu of unavailable actions. Adding a file enabled standalone Commit and kept Push disabled. |
| `detached0*`, `detached2*`, `narrow*4` | Detached HEAD showed Select ref, a disabled primary Commit and a warning in the menu. The menu's Commit opened the dialog in both apps. T3 counted zero added lines for the untracked file. G3 counted its one line. After Escape, both floating cards stayed open. Only T3 showed a focus ring on the menu arrow. |

All Git remotes used local files. I checked that the four bare repositories retained their original refs. I did not push, publish, open a PR or send a provider request. GitHub accounts, restricted connections and macOS remain unverified in this pass.

## Returning to Git action options

I repeated the detached HEAD check at 800 × 780 with a one-line untracked file and no remotes. Eight additional pairs are included in the [Settings and keyboard review](settings.md#settings-search-and-keyboard-navigation). The captures are in `target/pass4/settings-routing/{reference,native}`.

Before the change, Escape from Commit returned focus to the composer in G3. Enter opened Providers. After the change both apps showed a blue outline and the Git action options hint on the arrow. Enter reopened the menu with Commit highlighted. Compare `route-gitback0`, `route-gitreopen0` and `route-git{menu,commit,back,reopen}1`. T3 showed +0 in the dialog and enabled Publish repository. G3 showed +1 and disabled publishing on detached HEAD. I canceled the dialog in both apps and left Publish untouched.

## Named remotes and default branch prompts

I created a separate Juniper checkout and two local bare repositories per app. Each checkout started on main tracking willow/main. No hosted repository was involved. These states appear in the gallery under NamedRemote and LocalProjectJuniper.

- With Season.md modified, the primary button read Commit in G3 and Commit & push in T3. After the change both buttons opened “Commit & push to default ref?” with Abort, the current branch and the feature branch option. I compared Tab, Shift+Tab and Escape. T3 tried to generate a commit message when I picked the current branch. The isolated local endpoint rejected the request with HTTP 400. There was no commit or push from that attempt. G3 retains a review form and separate confirmation. Compare `LocalProjectJuniperCommit201`, `NamedRemoteOpen202` and `NamedRemoteClose203`.
- I resized with the dialog open. Leaving the inline card for a narrow floating card closed the prompt. Reopening from the floating card at 460 × 513 showed a full-width bottom sheet. I resized to 639 and 640 and checked the move to a centered dialog. See `NamedRemoteSmall203` and `NamedRemote{NarrowMax,WideMin}203`. The blurred background in the narrow view omits some of the floating card in G3.
- I committed Add spring from the terminal. Earlier G3 builds left Commit & push visible until I closed and reopened Details. The visible card now rechecks the checkout while the app is active. The two apps can refresh at different times. Once both showed Push, I compared the clean-worktree warning, disabled feature branch button and Tab sequence. Compare `NamedRemote{PushConfirm203,Push204,PushClose204,PushMain204}`.
- With the confirmation open I changed the G3 destination to the second local repository. G3 rejected the stale action and neither bare branch changed. Restoring the first path while the client still had the previous target also caused a rejection. With an updated target both apps pushed to willow/main. See `NamedRemote{Changed204,LocalPush204,Fresh204}`.
- I set branch.main.pushRemote to publish and committed Add summer. The two apps pushed to publish/main. I checked that willow/main remained unchanged and that branch.main.remote was still willow. In build 204 the notification appeared at the bottom of the G3 window. I repeated the process with Add autumn on build 206. Both now displayed a green check and Pushed to publish/main inside the card. Both returned to Push and showed two additional lines against willow/main. Compare `NamedRemote{ForkResult204,InlinePush206,InlineExpired206}`.

The desktop uses a reviewed destination and rechecks the local tip and push URL configuration on the server. Git still performs the actual push and rejects non-fast-forwards. It is possible for another process to change a repository during a Git invocation. The local comparisons do not verify hosted authentication, automatic PR creation, branch protection or multi-repository publishing. The earlier file-remote PR and detached HEAD differences remain.

## Floating details and keyboard focus

I opened the floating Thread details card, chose Push and inspected the default-branch warning without confirming it. The first version hid the details behind the warning. The card now remains visible under the blurred layer. Escape closes the dialog, a second Escape closes the menu and returns focus to Toggle thread details. Reopening by mouse retains the Push choice. Compare `GitReviewMuted206`, `GitReviewAgain206`, `GitReviewMain209`, `GitReviewPush210`, `GitReviewCloseDialog210`, `GitReviewCloseMenu210` and `GitReviewAfterClick210`. The shadow, blur and text edges still differ.

## Commit dialog from thread details

I opened Commit from the split button on Juniper with two untracked files. Both branch summaries counted six added lines. The commit list showed zero added lines for these untracked files, matching the index comparison used by the original. With Edit on, Tab reached the file controls, Space changed the second selection and Shift+Tab returned to the previous control. After Done the list showed one of two files. See `CheckGitEdit214`, `CheckGitMixed214`, `CheckGitTab214`, `CheckGitEmpty214`, `CheckGitSelect214` and `CheckGitDone214`.

I dragged the input’s resize handle and compared 1300 × 780 with 468 × 595. At the smaller size the footer reverses into a vertical stack, the center scrolls, and Tab from the message reaches Cancel. Compare `CheckGitSmallDialog211` with `CheckGitSmallDialog216` and `CheckGitSmallScroll216`. Neither file was staged and I did not submit the message. The original closed the dialog on a switch from floating to inline details, including when the message had been edited. Build 216 closed the untouched dialog but kept an edited one open. See `CheckGitDraftResize216` and `CheckGitDraftReady216`. The original took longer to load the file list. Its background, border, text and focus outline still differ slightly.

### Commit message after resizing

I typed a message, resized across the floating details breakpoint and reopened the commit dialog. Both showed the empty message field. Undo in G3 recovered the text for the same thread, checkout and branch. T3 stayed empty. This difference preserves a way to recover text lost to resizing. See `CheckGitAfterResize217` and `CheckGitUndoResize217`.

At 468 × 409 I followed the keyboard order from the scroll area to the editable file list and back. I used Home and Page Down to move through the form and Tab and Shift+Tab to reach the first and last controls. See `CheckGitScrollHome224`, `CheckGitScrollPage224`, `CheckGitScrollForward225`, `CheckGitScrollEdit225` and `CheckGitScrollViewport225`. No commit was submitted in these checks. The focus ring and scroll thumb still differ.

### Quick actions with a local remote

In an isolated Willow checkout I opened Git action options on release/cedar. T3 offered Commit, push & PR while G3 offered Commit & push. In the menu, T3 enabled Create PR even with a purely local remote. In the reference app, clicking that command advanced the disposable local bare repository by one existing commit, from 70569e1 to 8421695. PR text generation then failed because the Codex CLI was missing. No external push or PR occurred. See `fresh-check11-form-git-options305` and `fresh-check11-form-git-error305`.

The native card now follows the branch state when it chooses the action, and checks the destination before a write. See `fresh-check11-form-retain-newgit310` and `newgit-hover310`. I clicked Create PR in G3. It showed Action failed with the actual missing GitHub remote, and I copied the reason and dismissed it. This avoids pushing before discovering the missing host. The combined commit action explains when the PR step is unavailable and keeps a separate push confirmation. The failure text and confirmation sequence differ from the reference. I did not test a live PR.

### Branch list and workspace menu in a narrow composer

I used the local Willow clone in a 1300 × 780 window. The current branch appeared first. G3 had sorted the two remote branches alphabetically. Both desktops now put origin/release/cedar before origin/feature/willow-picker. The server groups local and remote branches separately, orders them by descending commit time and resolves ties by name. I pressed Down twice, filtered for ced, typed a missing name and dismissed the create option without changing branches. See `fresh-check11-next-refs-recent`, `refs-old`, `build322-branches`, `build322-branch-filter` and `build322-branch-none`.

The same window can have a wide or compact composer. With Files docked on the right, Workspace had opened below Current checkout in G3. It now opens above the control when the composer is narrower than 576 pixels. Without Files the menu opens below it. Compare `worktree-emplacement`, `build322-narrow` and `build322-wide`. I selected New worktree, moved the highlight to the remote ref, toggled Start from remote off and back on, then returned to Current checkout. See `build322-from2`, `build322-fromlocal`, `build322-fromremote` and `build322-revert`. The permission labels reflect the accounts' real settings.
