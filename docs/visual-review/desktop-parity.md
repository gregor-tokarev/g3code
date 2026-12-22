# Desktop comparison, December 22, 2026

I used the Apple Silicon versions of G3 Code 0.1.13 (development build based on `a322522`) and T3 Code Nightly `0.1.18-nightly.20261221.6587`. The source comparison used [c3e39ea](https://github.com/pingdotgg/t3code/tree/c3e39eab7636b3309a58c1a756e47d90c85b90fa). The nightly desktop and source are a few commits apart. I used separate profiles, local loopback servers and disposable Git repositories. No real accounts, hosted model requests or system credential storage were required.

The comparison covered specific paths through both desktops. It does not establish complete feature or pixel parity. Voice and SnapShots were deliberately removed from G3. Normal rewind, G3 branding, independent storage and protocol, Supervised as the initial permission mode and latest-release-only updates remain.

## Results from using the apps

| Area | What I did and saw |
| --- | --- |
| Navigation | Opened a conversation outside the current project filter through the command palette. T3 cleared the filter and revealed the row. G3 now does the same and leaves manual scrolling alone until the next navigation. Checked Back and Forward between machines and returning to edited drafts. |
| Sidebar | Selected several conversations, grouped them, changed the name and icon, pinned, settled, snoozed, woke and ungrouped them. Checked undo, collapsed project folders after restart, quoted search and selection across connected machines. |
| Separate windows | Opened a G3 thread in its own window and brought it back with its terminal. The main desktop and detached window share one editing owner. This feature is opt-in under Labs. |
| Project scope | Switched machines in New project, checked the selected scope and title, returned to the palette and used the create shortcut. Both products created the project on the intended machine. Git reported a clean main branch, one initial commit with the README and icon, and no remote. Checked defaults for all projects, one project and scratch work. |
| New work | Changed the target machine and checked manual routing and model compatibility. Selected multiple models and inspected the resulting separate Git worktrees. Checked a partial launch failure with the draft preserved. No hosted inference was used. |
| Moving work | Moved a disposable conversation in both apps. The destination had a new worktree with both staged and unstaged changes to the same README and an untracked notes file. The original main checkout was unchanged. T3’s follow-up agent run was unavailable offline. Also checked G3 scratch files, permissions, excluded paths and a manually selected destination. |
| Attachments | Tried large pastes, a ZIP with a nested Unicode name, and an audio clip. On G3, compared the received 51 MiB file byte for byte, checked mode 0600 and cancelled a 384 MiB transfer without a partial destination. The virtual audio output stalled in both apps. Checked G3’s timeout and Retry control. Audible playback is unverified. |
| Threads | Followed an explicit conversation reference, paged back through older messages and returned to the draft. Verified an unavailable reference did not grant wider access. Checked missing-folder recovery and the option to continue without a project. |
| Terminal | Used tabs, splits, selection, keyboard navigation and Find, including Unicode text. Scrollback is bounded. |
| Agent questions | Used Pi 1.11.0 with its official RPC, command list and timed dialog examples in both apps. Checked input, multiline editing, prefill, pending CLI requests and the path confirmation. Both desktops approved and declined the same request. G3 found a command added after provider discovery. The local inference endpoint was closed. Other tool status examples used synthetic activity records. |
| Timeout and redirect | G3 previously kept a finished Pi command waiting on a clickable approval. Verified that both a five-second timeout and a cancellation signal now clear it. G3 rejected late replies and an ordinary CLI message containing an approval label. Decline and redirect ran the replacement once. A command queued behind a ten-second selection started with its original ID when the selection expired. |
| Interruption and restart | Stopped the disposable Pi process while an answer was in progress. T3 reported the failure and kept the text. G3 now does the same on provider exit and Stop. Relaunch preserved the draft. Restarted a server with a pending question and a queued prompt, then resumed the same queued ID once. Checked that an unedited Pi suggestion stayed out of the draft. |
| Quit with an answer | Initially both desktops lost an unfinished answer on quit. T3 reopened a cancelled run with an empty question. In G3, **Save answers and quit** preserved the previous draft, the added text once and a completed ZIP that matched the original byte for byte after relaunch. |
| Worktree removal | Removed a clean Git worktree while keeping its branch. T3 recreated it on send. G3 now retains the path through automatic cleanup and can restore it on launch. Confirmed the agent’s working directory and the renamed branch. Opening a terminal deferred setup until send. A failed setup blocked the agent and retried successfully after restart. The project’s main checkout stayed clean. |
| Worktree safeguards | G3 refused a branch in use elsewhere, a substituted symlink, a request without Git access, an empty queue resume and an outdated model selection. Viewing a missing checkout left it alone. Staging through the substituted path was blocked. |
| Rewind | Both apps restricted file restore on the main checkout. T3 reported a provider rollback error for message rewind with the offline Pi session. G3 returned the prompt to the composer. Shared folders, a changed branch and a legacy checkpoint without branch metadata blocked file restore in G3. A new checkpoint on the same worktree restored the exact pre-turn bytes and kept prior uncommitted edits. |
| Notifications | Triggered Pi input requests in another conversation. Opened a banner, dismissed one and returned to an edited draft. G3 also opened a question from a read-only connection. OS delivery and clicking a system notification were not exercised. |
| Access | Used temporary links and read-only connections, including a local-only draft. Verified rejected operations, permissions and session removal on exit. The real Keychain was left untouched. Protected reconnect is unverified. |
| Project import | Opened Settings → Projects with existing projects and added three synthetic Codex logs in a configured history directory. Both desktops preselected the Git project, imported three settled conversations and opened a new draft. G3 displayed the reply stored in a second Zstandard frame. A duplicate plain/compressed pair counted once and a truncated archive failed without creating a thread. |
| Usage | Compared CLI totals and the desktop cost, token and limit views. Changed a model price and reset it. On G3, checked opt-in, a changed provider folder, cached counts after restart, duplicate native/imported sessions and clearing the optional cache. |

The same sample of Codex, Claude and Pi activity gave both products 15 usage records and 327,672 tokens, including auxiliary Pi work. Estimated cost was $0.7459924 and reported partial cache savings were $0.9151326. The G3 total combined the two isolated hosts. Importing the same sessions left the total unchanged. Unpriced activity can appear in token totals without contributing to the cost estimate. Prices and savings are estimates.

## Limits

- File rewind can overwrite later changes to affected paths. It needs a complete set of checkpoints and an isolated workspace. After recreating a removed worktree, earlier turns retain message rewind only. G3 requires the original local branch to exist and never claims a branch from another checkout. Recovery cannot bring back deleted uncommitted files.
- An edited answer can be saved on a normal quit or recovered when a provider stops while G3 is open. This does not protect unsaved answers from a sudden desktop crash. Approvals, private input, untouched prefills and unfinished file transfers are excluded. Queue recovery was exercised with a restart and an explicit resume.
- Desktop attachment uploads stream in 1 MiB chunks with a 2 GiB ceiling on compatible servers. Buffered uploads keep a 50 MiB cap. The upper bound and network interruptions over real SSH remain unverified in this pass.
- Conversation moves require a supported linked destination and an eligible idle thread. Git packs and files share 50 MiB, message text has 4 MiB and 2,000 messages, and the envelope allows another 2 MiB. Provider sessions, running tools and terminals stay on the old machine. Scratch moves omit ignored files, `.env` files and `node_modules`. A Git move can include private contents in history or local files.
- Usage history is opt-in per built-in provider and tied to the effective session directory. It scans recent files within limits on elapsed time, file count and bytes. Counts can be partial. A changed provider directory requires opting in again. Import confirmation and ongoing accounting are separate operations.
- Broadcast mode masks detected values visually. It does not sanitize input, the clipboard, accessibility data or every piece of rendered text.
- Cloud login, installation, real provider billing, long-running live agents, hardware audio, all media formats and Linux runtime behavior are outside this pass. G3 has its own connections and does not implement the official mobile or T3 Connect service.

## Refreshing the offline catalog

The bundled [price data](../../server/src/usage-prices.json) uses the [LiteLLM price list](https://raw.githubusercontent.com/BerriAI/litellm/main/model_prices_and_context_window.json) under its [MIT license](../../assets/files/LiteLLM-LICENSE.txt). The December 22 input was Git blob `671792596d877a7932523cc71a63116c7b4e8ca8`, SHA-256 `c16554ad3b03eee19b5e1e568947db30a28d8863d4a78c80c26e81e683e97a08`. It produced 6,865 model names and 1,880 distinct rate schedules. The app uses the local copy and never sends conversation data to a pricing service.

Download a reviewed version of the JSON file, then run the generator from the repository root.

```sh
python3 scripts/refresh-usage-prices.py /path/to/model_prices_and_context_window.json
git diff --stat -- server/src/usage-prices.json
cargo build --locked --workspace
```

Check the new date and input hash, compare selected model estimates and the unknown-price display using the built app, and record the new source revision here. Rates are in USD per million tokens. A missing cache-read rate is distinct from a published zero.
