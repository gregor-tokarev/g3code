# G3 Code 0.1.0 build 21 for Apple Silicon

Open `G3-Code-0.1.0-21-macos-arm64.dmg` and drag G3 Code to Applications after quitting the old version. If G3 Code is also running on the SSH destination, update or quit that older copy before connecting. The disk image is 40,831,768 bytes. Its SHA-256 is `cb2a8e32631bbbb0ecc871f7e78711504136773a5575e2364d924ecd19a98b29`.

The app is ad hoc signed and has no Apple notarization. macOS may ask for approval on first launch.

## Switching hosts

Open **Settings → Environments**. Add the SSH machine once or use its existing entry. Closing Settings keeps the session in the same window. Saved SSH connections start again at launch if the machine is reachable. **Open** goes to the selected machine. **Connect** retries an offline SSH entry. Direct links still need a new pairing code after quitting.

Start a conversation and use the machine name below the composer. **Cmd+Shift+H** opens **Run on** on Mac. A matching checkout is selectable directly. **Add project to…** appears when that checkout is missing. For an existing remote directory use **Add project → Local folder** on the target machine. **No project** lets you choose the machine without configuring a checkout.

The host choice applies to an unsent draft. A sent conversation remains on its original machine. A plain text draft moves only after the destination acknowledges the text. Attachments stay on the source host. If a transfer cannot be confirmed, check the source draft before submitting again.

## Subagents

The parent can ask a provider on the same machine to handle a task. Both providers must be installed, enabled and signed in there. In Supervised mode, approve the launch in the parent conversation. Open its child card to inspect progress, answer questions or read the transcript.

Children share the checkout and receive the assigned task. They cannot raise the parent’s permission level. Their original task limit remains in force for follow-ups if the parent is deleted. Cross-machine children, isolated worktrees and nested delegation remain unsupported.

## Product checks

I drove the Linux desktop with mouse and keyboard in an isolated X11 display on the Linux test machine. I connected to a disposable SSH environment, renamed it, quit, reopened, browsed a remote folder and selected matching checkouts. I verified that the remote server recorded the message and returned the requested one-word reply. I repeated the greeting on both a fresh and a resumed Codex conversation.

I also connected the Linux desktop to the macOS host over OpenSSH, using a separate home and G3 data directory for the remote session. Both machines appeared in the same window. After reopening, I moved the exact prompt “Run opus subagent, just say hi to it.” to the Mac checkout, sent it and switched to a local draft. Quit warned about the remote run. I cancelled, returned to the remote conversation and approved the launch. The child pane and the Mac database both showed Claude Opus 5.5 receiving “hi”. The child finished in three seconds and Codex relayed the answer. I paused that individual SSH connection during another host change and pressed Enter before it resumed. Both drafts remained unsent.

## Installed Mac build

I built the distribution app on the Apple Silicon Mac with macOS 27.0 arm64 from the 521-file manifest for snapshot 417. The compiler reported eight warnings about deprecated timebase APIs. The included Linux server came from snapshot 416 with identical server sources. Disk verification passed. I mounted the image read-only, checked the Applications link and verified the signature of both the mounted app and the copy in a temporary installation folder. I confirmed bundle version 21, ejected the image and opened the installed copy through Launch Services with a disposable profile.

With that copy running as the SSH destination, I sent “Run opus subagent, just say hi to it.” again. Codex requested approval, sent “hi” to Claude Opus 5.5 and relayed the same reply shown on the child card. The child took two seconds. The parent conversation took 38 seconds including approval.

I then interrupted only the client’s SSH connection. I selected the offline Mac in **Settings → Environments** and clicked **Connect**. The same window opened a draft on the Mac. **Run on** listed both machines. The two saved drafts remained in the sidebar, and reopening the conversation restored the child pane with its reply. After quitting both desktops and relaunching the installed Mac copy, its status command showed both parent and child conversations and both providers ready. I quit the temporary copy. A fresh download over the private network matched the SHA-256 of the disk image in Downloads on the macOS host.

Mouse and keyboard interaction used the Linux client. Accessibility and screen recording were unavailable on the macOS host. Mac input, installation over an existing copy, first-launch quarantine behavior and performance remain unverified. The [coverage report](../coverage.md) lists other differences from T3 Code.

## Review follow-up

| Finding | Change |
| --- | --- |
| S1 · Blocker · Approval forms from unrelated tools | Only the registered delegation server can use the new Codex approval path. |
| S2 · Blocker · Enter during host switching | The old composer loses focus before the destination activates. |
| S3 · Should · Existing child waiting for approval | Connecting reloads pending questions for running children. |
| S4 · Should · Closing with a remote agent running | The quit check includes SSH sessions and checks the returned snapshot for a new run before closing. Independently hosted direct connections are excluded. |
| S5 · Should · Continuing a child after deleting its parent | The child retains its original permission limit. |

The second review cleared four findings. I fixed the remaining quit check in snapshot 417 after that review. I exercised the warning with an active remote agent. I did not reproduce the specific race between a scheduled start and a save reply. Formatting, Clippy with warnings denied on Linux and the source manifest check passed.

GPT-6.3 Astra reviewed two rounds at xhigh effort. I addressed all five findings and declined none. The reviewer did not edit the code or review the final quit change. Compared with build 20, the client and server changes covered 38 files in both rounds, growing from 3,526 added and 745 removed lines to 3,586 added and 747 removed. Review usage was unavailable. Nothing was pushed.
