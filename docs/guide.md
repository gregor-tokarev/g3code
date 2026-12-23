<img src="../assets/icon.svg" width="64" height="64" alt="G3 Code icon">

# G3 Code User Guide

An independent, unofficial Rust desktop client and local server for coding agents, based on [T3 Code](https://github.com/pingdotgg/t3code). The desktop uses GPUI Kit. The server and desktop communicate in process or over an authenticated WebSocket. Both use the same Rust engine.

**This is a partial port.** It has its own storage and wire protocol. Existing T3 clients, accounts, and server databases cannot be used interchangeably with G3. See [coverage and known differences](coverage.md) for what is available and what differs.

## Install

On Apple Silicon macOS, install with Homebrew:

```sh
brew install --cask gregor-tokarev/tap/g3code
```

Or download a signed and notarized Apple Silicon `.dmg` / `.app.zip`, or Linux `x86_64` `.AppImage`, `.deb`, `.rpm`, or tarball from [Releases](https://github.com/gregor-tokarev/g3code/releases/latest).

## Build from source

Use a current stable Rust toolchain, Git, and an installed agent such as Codex or Claude Code. Sign in with the agent's own CLI. On Linux, use an X11 display, a Vulkan driver, and the GPUI system libraries. On Debian or Ubuntu these include `build-essential`, `pkg-config`, `libxkbcommon-x11-dev`, `libxcb1-dev`, `libx11-dev`, `libfontconfig1-dev`, `libfreetype-dev`, `libvulkan-dev`, `libasound2-dev`, `libssl-dev` and `libclang-dev`. On macOS, install Xcode Command Line Tools.

```sh
cargo build --locked --profile dist --workspace
./target/dist/g3code
# Or open a project directly
./target/dist/g3code /absolute/path/to/project
```

Click **Start** on the welcome screen or choose **Start without an agent** to explore. Once an agent is ready, choose **Add project** or **Start without a project**, type a message and press Enter. The app starts in Supervised mode. Agent CLIs control their own permissions and sandboxing. Only use agents and workspaces you trust.

Release artifacts are built by the [release workflow](../.github/workflows/release.yml): Apple Silicon macOS packages (`.dmg`, `.app.zip`, and CLI tarball) are Developer ID signed and Apple notarized when Apple signing secrets are configured (local unsigned builds fall back to ad-hoc signing), and Linux x86_64 packages (`.AppImage`, `.deb`, `.rpm`, and tarball) are built on Debian 12 (`bookworm`, glibc 2.36) for broad distribution portability. See [packaging/windows/README.md](../packaging/windows/README.md) for current Windows port requirements.

## Keyboard shortcuts

| Action | Shortcut on Linux |
| --- | --- |
| New thread / same project / scratch | Ctrl+N / Ctrl+Shift+N / Ctrl+Alt+N |
| Toggle sidebar / settings | Ctrl+B / Ctrl+, |
| Open command palette / usage | Ctrl+K / Ctrl+U |
| Thread details / right panel / maximize panel | Ctrl+Shift+B / Ctrl+Alt+B / Ctrl+Alt+E |
| Open surface menu in panel / toggle diff | Ctrl+T / Ctrl+D outside a terminal |
| Find in thread or displayed diff | Ctrl+F |
| Find file / search project text | Ctrl+P / Ctrl+Shift+F |
| Open or hide terminal / new terminal with terminal focus | Ctrl+J / Ctrl+N |
| Toggle browser preview | Ctrl+Shift+J |
| Model / effort / permissions | Ctrl+Shift+M / E / A |
| Decrease / increase effort | Ctrl+Shift+, / Ctrl+Shift+. |
| Next / previous thread | Ctrl+Tab / Ctrl+Shift+Tab |
| Split terminal / split vertically | Ctrl+D / Ctrl+Shift+D in a terminal |
| Insert newline / recall previous prompt | Shift+Enter / Up in an empty composer |
| Stash or restore draft / save open document | Ctrl+S |
| Rename thread | F2 |
| Settle or reopen thread | Ctrl+Shift+S |
| Workspace mode / branch / previous worktree | Ctrl+Shift+X / Ctrl+Shift+G / Ctrl+Shift+L |

Use Cmd for the main shortcut modifier on macOS. Thread switching with Tab and the effort shortcuts above still use Control. Bind **Recent Threads** in Settings to switch in visit order. Change shortcuts under Settings → Keybindings. Click a binding to record new keys and save the change. The action menu also offers Unassign and Reset to default. With a local desktop, **Open keybindings.json** opens the overrides in the system editor. The desktop reloads saved changes and flags invalid entries.

On macOS, press **Cmd+Q** once to quit. On Linux, hold **Ctrl+Q**. Change this under **Settings → General → Confirmations → Quit shortcut**. A saved choice takes precedence over the default. G3 still warns about unsaved files and agents that could be interrupted.

If you have an unfinished answer, **Save answers and quit** adds edited text and completed attachments to the conversation’s draft. It leaves out private inputs, approvals, selected options and unchanged suggestions. Finish any upload first. Check the draft before sending it when you return.

## Navigation and threads

Click **Search** in the sidebar to filter conversations by title, thread ID, project, known branch, linked pull request or message text. Select an excerpt to open the conversation with Find on that message. Press Escape to clear a search. With the field empty, the history button recalls up to ten recent queries. **Clear search history** removes the saved list on this desktop. **Ctrl+K** opens the command palette. Search across connected machines, including message text, or paste a conversation link. Opening a result reveals the conversation even if the old project filter hid it. In Settings, **Ctrl+F** selects the search field.

Right-click a conversation and choose **Copy** for its ID or link. Open `g3code://threads/<uuid>` to jump to the thread, or run `g3code 'g3code://threads/<uuid>'`. A shared prompt link such as `g3code://new?prompt=Review%20the%20README` opens a draft for review. Nothing is sent automatically.

Use **@**, paste a thread link or drag a thread into another draft to reference it. Click the reference to read the conversation alongside the draft. **Sending the draft can give the agent access to the referenced messages.** Agents with the thread reader can request pages of conversation text for references in the prompt. Access across machines also requires a permitted link. Dropping a conversation from another machine can copy its visible transcript to the destination as a JSONL attachment, up to 8 MiB. Check the destination before sharing.

In the sidebar, Ctrl-click or Command-click selects individual conversation cards and Shift-click selects a range. Right-click the selection for group actions. Drag a card to reorder it or move it between sections. Press Escape during a drag to cancel. The sidebar keeps a reopened draft’s original preview while you type. Leaving the draft updates its preview.

Under **Settings → Labs**, **Thread groups** lets you name, pin, reorder, snooze and settle related conversations. **Thread pop-out windows** lets you open a thread in its own window and bring it back. **Broadcast mode** masks detected addresses, keys and prices on screen. It can miss sensitive content. Copied and sent text stays unchanged.

Use **Ctrl+N** to choose a project when several are available. Type a name to narrow the list. Click the pin or use Ctrl+Shift+P to keep a project near the top. The project name above a fresh draft opens a compact menu. **Add project → Local folder** lets you browse directories, complete a path with Tab, or type an absolute path. Use **Add** to open the selected folder. **Create & Add** creates the folder first.

Under **Settings → Threads**, select **All projects**, a particular project, or **No project**. Use the model button to choose a model and the adjacent button to set its reasoning and speed. Changing the default applies to new conversations. Use **Text generation model** to opt into additional agent requests for titles. A title request sends up to 4,000 characters of the prompt and the title instructions to the chosen provider, which may differ from the conversation provider. It can incur usage charges. Without a title model G3 uses words from the prompt.

The Codex model picker reads the catalog from the installed CLI. Switching to a different model uses the provider's advertised speed default. Check the lightning icon and the Fast hint before sending. Some models default to Fast and can use more of your allowance.

## Environments, SSH and delegation

**Settings → Environments** opens the machine map and list. Choose **Add environment → SSH** and enter a host or OpenSSH alias. Username and SSH port are optional. First establish trust in the host key and set up key or agent authentication with OpenSSH. On connection the app can copy the matching bundled Rust server into `~/.g3code/runtime` on the destination and start it over SSH. It reuses an active compatible local server when available. The package includes servers for x86-64 Linux and Apple Silicon macOS. Linux hosts need compatible system libraries.

SSH sessions stay in the same window when you close Settings. **Open** switches to that machine. Select a conversation in the sidebar to visit its host. G3 retries saved SSH connections at launch and reconnects after temporary interruptions. On an updated host the engine can run independently of SSH. An agent or Git job can keep working through a lost connection. When G3 reconnects it checks the workspace identity and restores pending questions.

If a connection breaks during Send, check the conversation, queue and **Stash** before retrying. G3 keeps a local recovery copy of an unconfirmed message and checks the host for it. It never resends that message automatically. An older host may require an update before G3 can reconnect automatically.

For a new conversation, choose a project or **No project**. Click the machine below the unsent draft or press **Cmd+Shift+H** on Mac or **Ctrl+Shift+H** on Linux. In **Run on**, choose the other host. If it lacks the repository, use **Add project** to open or clone it there. Existing attachment paths belong to their source machine. **Settings → Environments → Load balancing** can choose a compatible host for a new draft. Set a host to **Manual only** to keep it out of automatic choices.

To move an eligible conversation, choose **Continue on another machine…** and review the destination. This requires linked G3 machines. G3 transfers up to 2,000 messages and 4 MiB of text, with up to 50 MiB for the Git pack and local files. Git projects arrive in a separate worktree. Check for secrets in Git history, edits and untracked files. Scratch moves skip ignored files, `.env` files and `node_modules`. The old conversation keeps a record of the move. The destination starts a fresh agent session.

To compare models on a new Git thread, Shift-click models in the picker. Sending starts work in separate worktrees. Each model can incur its own charges. Review any failures before retrying.

To try delegation, enable and sign into Codex and Claude on the chosen machine. Ask Codex to run an Opus subagent and say hi. In Supervised mode approve the launch when prompted. Click the subagent card to open the child conversation beside the parent. The child receives the assigned task and cannot request a higher permission mode. Delegation supports both shared checkouts and separate Git worktrees (`isolation: "worktree"`), as well as cross-host delegation to linked G3 environments (`environmentId`). Subagent cards display the worktree branch or remote host badge.

Turning off **Local environment** stops the local desktop engine. With no other host open the desktop shows the environment picker. The choice persists. Enable the switch there to reopen local projects. A CLI command can still launch an independent local engine when the desktop engine is off.

**Settings → Sharing & access** shows the current connection and its permissions. Choose **Create link**, enter an optional name and select permissions. A new link replaces the last unused link. Paste the copied link into **Remote link → Host** within five minutes. Each link works once. Use it locally or through a private tunnel that forwards the same loopback port. Temporary connections end when the client exits normally. For optional reconnect, the invitation must allow it and the recipient must choose **Remember in the system credential store if allowed**. This uses the macOS Keychain or Linux Secret Service. A direct desktop grant requires the same running listener and expires 30 days after its last connection. Revoke a session on its host to end access. A read-only connection keeps new drafts on the viewing desktop and cannot send messages or run a terminal. MCP configurations copied here are read-only. G3 Connect is unavailable in this build. G3 uses its own protocol and cannot pair with the upstream service.

Only grant access to people you trust. Even read-only clients can see conversations and drafts. Agent, provider, Git, terminal and file operations can act with the server account’s privileges. App permissions do not sandbox a shell or a full-access agent.

## Chat, diffs, files and Git

In **Settings → Threads → Auto-settle**, choose how long inactive conversations stay in the sidebar. A new desktop profile starts with seven days. Enter a number from 1 to 90, use the arrow keys to adjust it, and press Enter to save or Escape to undo an edit. Turning the setting back on or clicking its reset arrow restores seven days. Turn on **Keep threads with a PR** to exclude linked pull requests. Older profiles retain their previous choices. Auto-settle merged threads watches open linked GitHub pull requests on eligible idle threads through the GitHub CLI. Closed requests also qualify. The server skips active work, drafts and open terminals.

In Settings → Appearance, choose **Customize** beside **Sidebar thread rows**. Move items by dragging or by pressing Tab and the arrow keys. Drop a field in Hidden to hide it or drop a spacer there to remove it. Use the arrow beside **Thread title** for two-line titles. The preview uses sample conversations. Reset restores the original layout.

**Settings → Appearance** saves the color scheme, light and dark themes, custom themes, contrast and glass opacity on this desktop. The first launch picks up the local environment’s colors. Switching threads or connecting to another host keeps the desktop’s choices.

Right-click the Thread details card or open its picker in Appearance to choose among 14 items. Drag a row by its left edge to move it. **Machine load** shows CPU, memory and disk usage for the connected server. Severe resource pressure can also display a warning in the sidebar. Click the warning to see details and dismissal options. **Context window** shows the last token count reported by Codex. Rows with no data stay hidden. Under Typography → Advanced, enable **Separate fonts** to set different fonts for prompts, code and terminals.

Use **Ctrl+T → Side chat** for a separate conversation beside the current one. The first message sends a shortened transcript of the parent conversation to the selected agent when both share the same folder. The new chat starts with the parent's agent settings. Change its model, effort and permissions in its own composer. Each conversation keeps a separate draft. **Add to chat** puts a clickable conversation reference into the parent draft. Sending that draft shares a shortened text history of the side chat with the parent’s agent. Click the side chat title to open it in the main view. You can return to the parent and reopen a side chat from Thread details.

For agent questions, use the answer box and review any attachments before submitting. If you stop a run or the provider exits while you type, G3 returns ordinary unfinished answers to the draft. Pi supports interactive input, editor prompts, suggested text and timed questions. When a request expires, its buttons disappear. Choosing **Set up** for an unavailable provider opens that machine’s setup page. You can go back to the draft.

Codex can ask for extra file or network access and for approval to call an MCP tool. Check the requesting agent, paths and duration before allowing access. An **Always allow this session** choice applies to the current Codex session. G3 keeps private form answers out of chat and draft recovery. The tool still receives the values you submit.

Claude shows retry progress after a temporary provider error. When Claude proposes a plan, review the plan card and request changes or implementation in a later message. Saving the proposal does not authorize work.

**Background** means the agent has replied and still has work running. You can send another message to Claude or Codex with the same settings. **Changes** keeps tracking edits. If a command spans several messages, a later edit appears under the turn in progress when the file changed.

Use **Stop background work** in the empty composer before changing the model, permissions or plan mode. Escape interrupts a reply but leaves background work running. Changing the connected tools can also stop a command on the next message. After background work finishes or stops, you can fork or rewind the conversation. Turns that overlap background work support message rewind only. Stop cannot undo a completed action or reliably end a program that detached itself.

By default, Enter steers an active Codex turn with a text follow-up. Ctrl+Enter queues it for the next turn. Settings → Chat lets you change that behavior. When an approval offers **Decline**, sending a replacement instruction declines the request and queues the new instruction first. Use Ctrl+Enter to queue without answering the approval. Check conversation history before retrying a send if the connection drops.

Search for **Response streaming** in the command palette. The desktop shows completed paragraphs and fenced code blocks by default. Choose **Wait for the full response** or **Show as it arrives** to change this. The server still streams the original text, and the desktop shows the context needed for approvals.

Click a changed line in a diff or the comment icon in the file editor to add feedback to the current draft. The text includes a file name, line number and quote. You can edit it before sending. The Changes panel separates staged and unstaged edits. Expand folded lines to see surrounding code when available. Large patches may have limited context.

Click **Changes** in Thread details to review the **Current turn** while it runs or the **Latest turn** after it finishes. The comparison starts with the files as they were when the turn began. Simultaneous edits to the same checkout can appear together. Use separate worktrees for independent work. Older servers can show saved turns only.

Choose **Edit from here** on a prompt to rewind the conversation and put the prompt and its attachments back in the composer. **Rewind messages only** leaves the files alone. **Rewind and restore files** can overwrite later edits to affected files. It requires write access, complete checkpoints and an isolated scratch folder or a separate Git worktree on the recorded branch. Shared folders, a project’s main checkout, turns that overlap background work and older Git checkpoints without a branch support message rewind only.

When you continue after a fork or rewind, G3 can reopen Codex or Claude history through the selected point, including earlier tool results. This needs the same provider and folder, a recorded point and the original session on that machine. If G3 has to use a shortened copy of the conversation, it shows a notice. That copy leaves out past tool output and attachments.

Open the source menu in **Diff** to choose an earlier **Turn**, the full branch comparison under **Changes**, **Uncommitted** edits or individual **Commits**. Use the flask button to hide or show test files. The totals still cover every file. The folder button opens the file tree.

Click a diff header’s file name to open its source. Open another file to keep both in tabs. In a Markdown file, click the eye to preview it and the code icon to return to source. Relative links open project files in the same panel. Text edits save 500 ms after you stop typing. Ctrl+S saves immediately. Opening or closing a tab flushes pending changes first. If someone else changed the file, the editor keeps your text so you can review the conflict.

In **Files**, CSV and TSV files open as tables. Drag across cells to select text and copy it. Select All copies the original file when you use Copy. Switch to source to edit the data. The table displays up to 1,024 columns and uses the text editor’s file size limit.

HTML and HTM files open in an interactive preview with Chrome or Chromium installed. Use the code icon to edit the file or the globe to open a separate preview tab. The preview runs scripts in an isolated frame. It blocks network requests and cannot load neighboring files. The browser tab uses the contents from the moment you opened it. Reopen it after editing the file.

Mermaid files (`.mmd` and `.mermaid`) open as diagrams. Click the drawing to enlarge it or switch to source to edit it. The desktop remembers this choice separately from other previews. Rendering uses the bundled Pele and DOMPurify libraries in an offline Chrome or Chromium process. Files containing resource links, markup or custom configuration open with a warning. The renderer accepts up to 512,000 bytes of source and fits its image within 2,400 × 2,400 pixels.

Under **Settings → Projects**, select a project to manage its name, icon, folders, actions and checkouts. Checkouts with the same Git remote can share a sidebar entry. Use the repository selector in the diff panel to inspect a tracked folder. Removing a checkout here deletes its conversations from the G3 database and keeps the files on disk. Review the selected checkouts and thread count before confirming.

Open **Settings → Projects** to add another project or choose **Import projects and their threads**. Discovery follows enabled Codex, Claude and Pi instances on the selected machine. It reads JSONL files and compressed Codex `.jsonl.zst` files. Review the suggested folders and change the checkboxes before continuing. Recent Git projects with at least three sessions can be preselected. Expand **Other folders** for non-Git directories. The import opens a new draft and puts imported conversations under **Settled**. Starting without an agent also imports the checked projects. Clear all selections to skip the import.

For GitHub projects, install and authenticate the GitHub CLI (`gh`). The sidebar opens pull requests and issues. Filter the list or save the view. To attach a pull request to a thread, open the command palette and choose **Link pull request to thread**. Use its URL or a number for the current repository. G3 saves the metadata at link time and can refresh open requests in the background. Linking and unlinking change the G3 conversation only.

In a new Git draft, click **Current checkout** to choose **New worktree**. The same choices appear in **Thread details**. A previous worktree may be available if another conversation used it. Click the branch name to find a starting branch. The list includes locally known remote branches. The first send creates the worktree before the agent begins.

In the current checkout, choosing an unused remote branch creates a local tracking branch. Typing a new name offers to create and switch to it immediately. Choosing a branch that is already checked out in another worktree opens that checkout for this draft. Right-click a branch to copy its name. Right-click the machine row in Thread details to copy the path of an existing checkout.

G3 allows up to ten minutes per Git command for slow steps such as commits with hooks, pushes, clones and worktree creation. On a compatible server, **Cancel operation** in the commit dialog asks Git and its hooks to stop. Check the repository and remote before retrying. Cancellation cannot undo a commit or push that already finished.

In a terminal, use **Ctrl+F** (**Cmd+F** on macOS) to search the retained scrollback. Select text, right-click and choose **Add to chat**. Open the excerpt in the composer to review the selected lines before sending. The excerpt includes the selected output. Check it for private information.

**Ctrl+U** opens Usage. Press **T** for tokens, **C** for estimated costs or **L** for available provider limits. Choose a period and filter by machine or provider. Costs use provider reports, the bundled offline rates or custom model prices. Missing prices and quotas can leave totals incomplete. Estimated API costs can differ from a subscription bill.

**Include other sessions** is off by default. On the owning machine, enable it separately for each supported built-in agent to count local Codex, Claude or Pi history outside G3. This reads session files on that host and caches usage counters for up to 92 days. The usage cache excludes chat text. Turning the option off clears the extra counters. Imported conversations and G3’s own records remain. Changing the agent history folder requires a new opt-in.

Place project defaults, actions and repository exclusions in `g3.json` at the checkout root. G3 reads `t3.json` only when `g3.json` is absent. It does not merge the files.

Set `G3CODE_TERMINAL_SHELL` to choose a shell for new terminals. G3 also accepts `G3_TERMINAL_SHELL` and `T3CODE_TERMINAL_SHELL`, in that order. Project terminals export `G3CODE_PROJECT_ROOT` and, in a separate worktree, `G3CODE_WORKTREE_PATH`. Existing scripts can keep using the corresponding `T3CODE_` variables.

In **Settings → Worktrees**, choose a destination and branch prefix. Under **Advanced**, choose whether to initialize Git submodules. G3 defaults to Skip. Initialization can download other repositories. **Create worktree** previews the branch and folder before moving the current conversation. **Start from remote** uses the tracked branch or a branch with the same name on origin. It uses the local commit if that branch is absent. A connection error stops creation.

Automatic cleanup keeps a retained conversation tied to its original worktree and branch. Opening the conversation leaves the folder alone. Sending a message, resuming a queue or opening a terminal can recreate a removed G3 worktree with source-control write access. The branch must still exist and be free, and the original path must be available. G3 checks the repository and stops if it cannot safely restore the checkout. A terminal can open before setup runs. The next agent launch runs any pending setup, including a retry after a failed setup.

**Settings → Scheduled tasks → New task** opens an editor with its own prompt. Choose a single date, selected weekdays at a fixed time, or an interval. One-time dates use the desktop’s time zone. Repeating clock times use the server’s time zone. **Enabled** controls automatic runs. The three-dot menu lets you edit, run now or delete a task. Running a paused task manually leaves it paused.

Each task belongs to a thread. It can continue that conversation, start with a fresh agent session in the same thread, or create a new thread on each run. In the last mode the schedule moves to the latest thread. New schedules use Supervised permissions. The separate **Schedule current draft** command uses the draft’s current permissions and attachments. Check which agent and permission level you have chosen before scheduling.

In **Settings → Maintenance**, background activity controls how often G3 checks local providers. **Keep awake while agents work** requires an OS power management service. When enabled, a local background command such as a development server can keep the computer awake until it stops.

Use **Settings → About** or the sidebar update button to check the latest release. G3 verifies the download’s SHA-256 digest and checks the signing team on macOS. For in-app updates, the installer keeps the previous build until the new desktop opens a window. If startup fails or takes more than two minutes, the installer attempts to restore the previous build. **About → View licenses** includes searchable notices for direct dependencies and bundled assets.

Use the paperclip for file and folder paths. In a local thread, paste an image and click its thumbnail to open or annotate it. Codex receives supported local images directly. Other agents receive paths. Large text pastes can become text attachments. Open supported ZIP and audio attachments to inspect their contents or play them.

When you attach a desktop file to a remote draft, G3 uploads a copy to that machine before you send the message. Compatible hosts support streamed files up to 2 GiB. Buffered pastes and older upload paths have a 50 MiB ceiling. Folders are never uploaded as a tree. Only attach files you intend to share.

Type `@` for files, projects, threads or models, `/` for actions and `$` for skills. Ordinary drafts and attachment paths are saved on the server. Read-only drafts stay on this desktop. File contents are read from those paths when used. To add a local ACP agent, open Settings → Providers → Add local ACP command and use a name followed by an equals sign and the command, for example `My agent = /opt/agent/bin/agent acp`. Arguments are split with shell quoting and passed directly to the program. Keep credentials out of arguments.

## More desktop tools

- Open **Settings → Environments** to add a server using a pairing link or SSH. SSH suggestions come from local configuration and unhidden entries in the local known-hosts file. Search by alias or hostname. Selecting a suggestion starts the connection. The SSH route uses your SSH identity. No separate application password is required.
- To let a second G3 desktop see a machine, use **Settings → Sharing & access** on the machine you want to share. Create a link, choose its permissions and paste it into the other desktop. Keep pairing links private. To grant an agent access across machines, enable **Linked environments** under Labs on both hosts and choose the access level on the map. Use **Forget** to remove the link. This uses G3’s own protocol.
- Under **Settings → General**, configure system notifications separately from in-app banners. **Only when a thread needs you** filters system alerts. **Open thread** on a banner switches to the conversation that needs attention.
- Under **Settings → Chat**, **Hide successful** keeps pending and failed calls visible. Search can reveal intermediate responses hidden by Zen mode.
- Host terminals run inside detached PTY holder processes with bounded scrollback, so active shells survive `g3-server` restarts and desktop relaunches.
- [Workflows](workflows.md) explains how to run trusted TypeScript programs, inspect a run, pause for input and resume. Loading workflow modules can execute code on the host. Use a private directory with programs you trust.
- The browser panel runs Chrome or Chromium in a separate process. On macOS, when G3 finds Chrome for Testing and no custom profile is set as the default, it opens Incognito tabs to avoid a Keychain prompt. To keep cookies and logins, choose a profile from the Browser submenu. HTML replies run in an isolated offline page. Neither shares cookies with your everyday browser.

## Persistent server

By default, the desktop owns the engine and stops it on exit. To share a workspace with other clients or run scheduled prompts when the desktop closes, start the standalone server. The server and embedded mode each require exclusive ownership of their data directory. The default is `~/.g3code`. Set `G3_HOME` to choose another. Use a private directory, separate from your source code and any upstream app data. Conversation history, paths and drafts are stored on disk in plain text.

G3 creates its data directory with mode `0700`. If you supply an existing directory, your user must own it and neither the group nor other users may have write access. Otherwise the desktop cannot open `desktop.sock` and a local CLI may report that the workspace is already in use.

```sh
export G3_TOKEN="$(openssl rand -hex 32)"
export G3_URL=ws://127.0.0.1:3775/ws
./target/dist/g3-server &
server_pid=$!
./target/dist/g3code status
./target/dist/g3code send 'What is 2 + 2?' --provider Codex --wait
./target/dist/g3code
kill "$server_pid"
```

The full token grants command execution, terminal access and access to the server account's files. Keep it private. The listener requires a loopback address. For another machine use an SSH tunnel, such as `ssh -N -L 3775:127.0.0.1:3775 host`, and provide the token to that client securely. Use server-side paths. Restart the client after a connection loss. Choose **Save recovery files and quit** to keep unsent work in the client’s local recovery folder.

The same port accepts MCP JSON-RPC POSTs at `/mcp` with bearer authorization. Optionally set a distinct `G3_READ_TOKEN` of at least 32 characters on the server before launch to allow listing, reading and waiting on conversations. This exposes private conversation data. It grants no access to the native WebSocket. The unauthenticated `/health` endpoint returns `ok`.

## CLI and data

**Settings → About → g3 command** can install an optional `g3` link to the current G3 desktop executable in `~/.local/bin` or `~/bin`. It runs the G3 commands below. Existing `t3` links stay in place. If the directory is missing from your shell's PATH, **Add to PATH** can append a line to the startup file for Bash on Linux, Zsh or Fish. **Remove** deletes the link to this executable and leaves your PATH unchanged. The command uses G3's own data and protocol.

```sh
g3code --help
g3code project add /path/to/project
g3code status
g3code thread list --project /path/to/project --json
g3code thread start /path/to/project "Explain how to run this app" --wait
g3code thread show THREAD_UUID --messages 20 --json
g3code thread configure THREAD_UUID
g3code thread send THREAD_UUID "Continue" --wait
g3code usage tokens
g3code usage cost
g3code usage limits
g3code auth session list
g3code environment list
g3code triage --print
g3code send "Explain this folder" --project PROJECT_UUID --wait
g3code send "Continue" --thread THREAD_UUID --wait
g3code search "folder"
g3code show THREAD_UUID
g3code import /path/to/session.jsonl --project PROJECT_UUID
g3code stop THREAD_UUID
```

The `thread` commands use a running G3 host. Use `thread start --worktree HEAD --branch my-branch` with the project and prompt to start on a new branch. With `--wait`, a question that needs input returns exit code 2. Use `thread send` for ordinary questions. Approvals and private requests require an explicit response in the desktop. `triage --print` prints the troubleshooting guide without running an agent. Use each command’s `--help` for supported options.

These examples assume the distribution binaries are on PATH. The local CLI first checks for a desktop using the same data directory and user account. If the desktop owns the workspace, the CLI sends commands to its local socket. With a desktop or standalone server, omit `--wait` to return after acceptance. A CLI that starts its own engine waits for the turn. If another turn needs an answer, the CLI reports the queued message ID and exits. Answer the earlier question in its own thread. The queued message stays in place. Import reads visible text from Codex, Claude or Pi JSONL into a new conversation. It keeps the first prompt and up to 199 recent messages. The first new turn starts a fresh agent session using a shortened transcript. Review the imported context before sending. Folder discovery reads agent session files on the current server. G3 does not migrate an upstream database.

## Layout

- [Desktop](../src/ui) contains the native views, composer, terminal, file editor and keyboard handling.
- [Client](../src/client.rs) connects the desktop or CLI to the engine.
- [Server](../server/src/lib.rs) owns SQLite storage, agent sessions, scheduling, PTYs and workspace operations. The [protocol](../server/src/protocol.rs) describes requests and events.

## License and attribution

The original port referenced commit [4dc9050](https://github.com/pingdotgg/t3code/tree/4dc9050a32cbc5c67b8919e01593ed6aeee0be7b). G3 Code and upstream T3 Code are licensed under the [MIT license](../LICENSE). Inter is included under its [font license](../assets/Inter-LICENSE.txt). The file icons come from the upstream desktop and mobile assets. G3 applies light and dark colors in GPUI. See the [Pierre license](../assets/files/Pierre-LICENSE.md), [notice](../assets/files/Pierre-NOTICE.md) and [Lucide license](../assets/files/Lucide-LICENSE.txt). The bundled model prices come from [LiteLLM](../assets/files/LiteLLM-LICENSE.txt) and can be refreshed with `python3 scripts/refresh-usage-prices.py`.

This project is unofficial and is not affiliated with or endorsed by T3 Tools, Inc.
