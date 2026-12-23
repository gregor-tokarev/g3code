# Agent sessions and recovery, December 22, 2026

This review used an Apple Silicon Mac and a development build based on G3 Code 0.1.14. The fixes below came after the published 0.1.14 packages. The [desktop comparison](desktop-parity.md) covers navigation, worktrees, attachments, Pi and the earlier side-by-side desktop checks.

## What matched in both products

I ran G3 and T3 Code Nightly `0.1.18-nightly.20261222.6640` with disposable profiles and local repositories. Both products launched the real agent programs. I supplied the model replies by hand over loopback. This exercised each product’s queues, processes and event handling without sending project data to a hosted model.

| Scenario | Observed in T3 and G3 |
| --- | --- |
| Claude Code 2.1.354 | Sent three messages, with the third queued before the second reply. Claude received them in order, once each, with the preceding conversation. |
| Codex 0.179 | Started a 160-second command, finished the reply and sent a follow-up. Codex could check the same terminal session while the command was still running. |

The Codex comparison used `gpt-6.3-astra`, which both products offered. T3 rejected the older `gpt-5.4` selection. Separate G3 checks also used that model name with the local endpoint. G3 defaults to Supervised permissions. Voice and SnapShots remain intentionally absent. Ordinary conversation rewind remains available.

## Additional G3 checks

| Area | What happened |
| --- | --- |
| Retry and recovery | Claude reported retry progress and recovered from a temporary error. The final error and usage-limit information remained visible on failure. A turn finished saving after a 30-second database lock cleared. |
| Background work | A command continued after the reply. The desktop showed **Background** and a separate command row. The CLI and MCP reported `background`. A follow-up could use the same process. MCP waited for that follow-up’s reply. |
| Queue edits | In a checkout with about 16,000 files, both Claude and Codex kept their commands alive when a just-sent message was removed. G3 refused removal once sending began. A later message could still be removed while waiting in the queue. |
| Changes | A delayed file appeared in **Current turn** while the command was still running. The diff stayed available after a follow-up and Stop. A separate late write after `/goal` appeared in that turn’s saved changes. File restore was disabled for overlapping turns. |
| Stop and crashes | Stop ended the agent and its observed child commands. Force-quitting the disposable server also cleared the observed child processes and temporary provider connection files. On restart, interrupted work was no longer shown as running. |
| Codex helpers | Helper replies stayed on their own cards. A helper’s command survived both replies, wrote its file later and changed from pending to completed. Closing a working helper showed it as closed and left the parent’s command running. |
| Permissions and forms | Approved one folder, declined network access and exercised a local MCP form with typed choices, numbers and cancellation. A linked thread was readable only on the message carrying the reference. Private form answers stayed out of G3 history. |
| Fork and rewind | Checked native session history at an earlier reply, including a fork with a helper’s command row after the reply. Codex received the original tool result and one new prompt. Removing the original session produced a visible shortened-history notice. |
| Claude plans | Both a plan file and a proposal written in the same reply as the plan request produced a single reviewable plan. Saving the proposal did not start implementation. |
| SSH and Git | Using local processes for the SSH connection, a remote worker kept working after disconnect. Slow clone and push operations completed. A 130-second commit hook completed. Cancelling a separate hook preserved staged and unstaged edits and left no Git lock. |
| Installer | Ran the installer against disposable applications. Checked a successful launch, failed startup, timeout, interruption and rollback. An unrelated backup was left alone. The Linux shell path ran on macOS under two shells. |

## Main and side chat

I started one timer in the main Codex conversation and another in a Claude side chat. The desktop showed two Stop buttons. I sent the side chat’s Stop request through G3’s CLI. The Claude process and timer ended, and the main Codex process and timer stayed alive. The capture shows the main command on the left and the stopped side command on the right.

![G3 showing a running main command and a stopped side chat command](side-chat-stop.png)

## Limits

- The macOS Keychain was left untouched. Reconnecting after a restart with protected credentials remains unverified.
- There was no real network outage, remote SSH host, hosted inference, live billing, signed update or Linux desktop run. Linux process startup and signal handling still need native confirmation.
- Desktop checks in this pass used G3’s own window captures. System-wide mouse and keyboard automation was unavailable. The side button’s click handler, Escape behavior, provider update guard and keep-awake setting were reviewed in source.
- A fully detached program can outlive Stop. A completed push or other external effect cannot be cancelled retroactively. Changing tool settings can end running commands on the next message.
- These checks cover specific workflows. See [coverage and known differences](../coverage.md) for the wider port.
