# Desktop comparison review

Four reviewers inspected the T3 and G3 images side by side. The 672 rows below correspond to the original comparison archive. We used contact sheets and enlarged individual controls where needed. Each reviewer recorded the observed state and the follow-up for that pair.

All 672 entries now include a follow-up desktop capture at the reference window size. The follow-ups span successive builds and independent user profiles. Some show the closest reachable state, with different data or choices. We did not repeat the entire set on one final binary. All 672 follow-ups still have pixel differences. The closest pair is the Linux chooser, where the profile name and modification times differ.

The original reference is the released T3 Code 0.1.15 Linux desktop. Search the offline viewer for a row below to see the original reference, the archived G3 image and the follow-up. Additional states include narrower windows, keyboard focus, signed-out accounts, project settings, linked machines and workflows. The row notes describe the original archive and the changes or open issues that followed. They do not certify the latest build.

| Review | Pairs |
| --- | ---: |
| [Window controls, project actions, issues, pull requests and custom snooze](chrome.md) | 163 |
| [Chat, composer, side chats, files, diff and terminal](chat.md) | 142 |
| [Settings, General and model pickers](settings.md) | 182 |
| [Threads, default models, permissions, snooze and worktrees](threads.md) | 98 |
| [Environment map, remote link, SSH and local mode](environment.md) | 19 |
| [Local folders and repository sources](folders.md) | 35 |
| [Project switching](projects.md) | 31 |
| [Previously packaged application](packaged.md) | 2 |
| **Total** | **672** |

## Build 408 and earlier follow-ups

The [latest desktop review](desktop-19.md) covers local folder navigation, menus extending across the conversation, model choices, Environments, sharing controls and compact chat. The cumulative gallery has 30,872 additional pairs. The 1,045 new pairs include 838 from seven focused comparisons, 201 from the main desktop sessions and six from the performance runs. Thirteen captures labelled `b409-pkg` or `b409-package` use the build 408 executable extracted from the Debian package. Two captures with different window sizes were excluded. These counts include repeated states and intermediate builds.

## Build 396 and earlier follow-ups

The [desktop review](desktop-18.md) identifies the builds and actions behind the new comparisons. The 29,827 additional pairs include 344 file, sidebar, settings and keyboard captures, 1,167 captures from five focused reviews, 11 more checks on build 382 and six pairs from the build 396 measurements. The earlier set of 28,299 pairs is included in that total. Counts include repeated actions and earlier versions of the same screen.

## Build 382 and earlier follow-ups

Through build 382 the gallery included 28,299 additional paired captures from successive builds. The last 46 in that group include 40 desktop interactions in the extracted Linux package and six pairs from the [performance runs](../../benchmarks/README.md).

In the extracted package I opened Local folder and saw Desktop, Documents and Projects before typing. I opened Projects and compared the seven children in order. From Threads I expanded and collapsed the model list, filtered to four Sol models and clicked Environments. The map opened. The remote link and SSH forms no longer show a separate server port or token. The apps still use different pairing protocols. Cancel preserved the name and Read only selection in the invitation dialog. Closing Settings and reopening the dialog cleared them. I left without generating a link.

Shift+Tab in Ctrl+P stayed in the picker. Searching for `pine *.tsv` in Ctrl+Shift+F and pressing Enter opened Forest.tsv at line 2. In the narrow layout I found a focus difference after closing that file sheet with Escape. Widening the window and pressing Tab reached Attach in T3 and the project title in G3. The selected line’s gutter shading, model list scrolling near Show less, hover hints, typography and several defaults still differ.

I launched the extracted Apple Silicon app on ZRail and verified the signature and CLI. The macOS screenshot is from a capture build of the same source. The host did not grant interactive accessibility or screen recording access.

## What the earlier review missed

Opening a settings page and counting its screenshot missed states reached after another click. The SSH form was present in the archive, including the extra G3 port and token inputs. The previous assessment reported broad navigation coverage without recording the mismatch for that particular form. The same issue affected the controls inside Sharing & access. The manual review now records each archived state, including those where the native build was older, the data differed or an action was unavailable.

## Direct checks during this review

- Compared the same UI at 400, 588, 720, 800 and 1100 pixels wide. The minimum size is now 400 × 360. Below 768 pixels the sidebar opens over the workspace. Opening a long settings page and scrolling one wheel detent moved it 120 pixels in each Linux desktop.
- Inspected the outer X11 frame as well as the window content. When running under Openbox with no compositor, the window manager added a second title bar above G3. The app now requests a borderless frame, draws its own controls and exposes edge and corner resize targets. A bottom-right drag changed both apps from 720 × 520 to 800 × 590. The native desktop saved and restored a moved window.

- On Linux, opened Add Environment, both connection tabs, missing-input alerts and host completion. Connected to the Apple Silicon host using SSH without a separate server port or token. Reopened the local-environment confirmation and switched off and back on. Checked the local server lock and saved destinations.
- Opened Sharing & access and the permission summary. Created a labeled read-only link and pasted it into a second desktop window. The client displayed the project and could not create a thread. Revoking its access returned the client count to one. The desktop uses a loopback address. Remote link pairing uses the G3 protocol.
- Compared the Threads model popup against the original. Selected Sol by keyboard, confirmed focus returned to the button, reopened the popup with Enter, and inspected reasoning, service tier and access. Changed the snooze amount twice and opened the unit list. Opened the advanced response streaming dropdown.
- Opened a compact project menu, searched for a nonexistent project, and used Add project. Browsed three folders, filtered to two, selected Coral, and confirmed that the new draft had no Git workspace selector. Checked the Repositories search result and project settings destination.
- Exercised saved GitHub views, filters, linking an existing public pull request, its ellipsis and right-click menus, unlinking and focus return. The review did not create or change a pull request. A keyboard sequence sent “show linked” to the isolated scratch conversation before the command palette opened. The agent replied. The palette path was subsequently verified separately.
- Approved a supervised agent command and inspected the expanded output. Declined another command with a redirect. Reopened a draft containing a side-chat reference. A parent conversation correctly recalled the answer from the referenced side chat.
- Opened the scheduled task form, changed the model, reasoning, timing and workspace, saved a paused task and ran it manually. It created a separate worktree and received a Codex reply. Checked voice and typography settings, time zone, provider setup, license search and the Android QR dialog.
- On ZRail, built for Apple Silicon, captured the GPUI welcome screen, verified the ad-hoc signature after extracting the distribution archive, started that application, and checked its CLI status. No interactive macOS sweep or macOS latency comparison was completed.
- Reopened the project source list from a Git URL and with the Back button. Checked Down, Ctrl+N, Ctrl+F, the Enter and Ctrl+Enter action hints, the theme swatches, and refresh labels in both GitHub inboxes.
- Verified that provider refresh retains the prior sign-in state while checking. Opened and cancelled both updater confirmations. Edited the Advanced maintenance intervals, toggled Pause on battery and reopened the controls.
- Picked an empty folder from the composer, toggled a Markdown task twice and checked both saves on disk. Opened the tab overflow list, selected terminal output, resized the command editor from 72 to 196 pixels and picked a commit from the submenu to open its five-file split diff.
- Opened the project history picker on two clean profiles with the same disposable Codex sessions. Both started with Willow checked, Cedar unchecked and Notes grouped under Other folders. Checked individual and group toggles, Hide and Review, 15 keyboard stops, no selection and repeated imports. Both desktops showed five settled conversations after importing all five source sessions.
- Switched from a named draft to an empty draft, repeatedly pressed Ctrl+Shift+N, quit and reopened the Debian build. The CLI confirmed that the empty draft kept its ID and the named draft kept its text. Checked the local socket with a private profile and separately with a group-writable profile where the socket was refused.
- Removed one checkout of a grouped project and checked the other entry and file hashes after removal. A concurrent edit from a second client prevented an outdated removal request. Checked Escape in the Publish repository form at 400 × 360 without publishing a repository.
- Checked the home screen at 400, 430, 470, 639, 640, 768 and 1100 pixels wide. Started without an agent by keyboard, opened Add project, dismissed it and reopened it with Enter. Tab reached the sidebar search field and Shift+Tab returned to the app menu.
- Searched two imported conversations by title, filtered by the Willow project, selected the agent reply containing “Hello” and saw Find open with one hit. Tried a query without results, recalled past searches by keyboard and mouse, cleared them and checked that Ctrl+K still opened commands. Reopened a project with no history twice and verified that it kept the same empty draft.
- Checked title-menu focus with Enter and Escape, moved through the checkout list and cancelled, inspected grouped drafts and hovered a failed background conversation. Provider messages, update status and font rendering still vary.

- Compared the header while resizing the same imported conversation to 1100, 720, 640, 588, 500 and 400 pixels. At 400, the project name stays readable and the title shortens. Hovering shows the full title. The ellipsis and font rendering differ slightly.
- In the command palette, searched for “model” and advanced to the ninth, fourteenth and twenty-third results. Checked that the same row was selected and visible above the fade. Used both project pin buttons, the keyboard shortcut and Ctrl+2 to open a new thread in Willow.
- In Keybindings, unassigned Next Provider, cancelled recording with Escape, recorded Ctrl+Shift+Y, saved it, pressed it inside the model picker, then used the keyboard to reset it. Repeated the Escape and focus check from the extracted Debian package. The older comparisons predate the Save button and shortcut action menu.
- Imported three projects and five Codex conversations again on an empty profile. The sample sessions omit model metadata. The released T3 desktop falls back to `gpt-6-astra`, while newer upstream sources prefer `gpt-6.3-astra`. G3 uses the release fallback for new history imports without a model. Existing model selections stay unchanged.

### Reopening a saved file

I opened Changes in a checkout with no commits, expanded the README, and added three more Markdown files. Both desktops kept the same README expanded after Refresh. I hid and revealed test files, opened the tree, switched to Uncommitted and returned to Changes. Hiding two entries left the total at ten added lines. The group of 64 [keyboard comparisons](chat.md) includes the menu, headers, file tree, divider and copying a path.

I kept the Diff, README and Guide tabs open, switched projects and returned. Next I closed both apps, added a paragraph to Guide on disk, reopened both and selected the original conversation. Both showed the new paragraph in Markdown preview. The first G3 run closed a directory in the tree and drew a focus ring after the composer had focus. The archived comparisons include those earlier states as well as follow-ups.

The separate [sidebar search review](search.md) includes switching between 767 and 768 pixels with and without an active search. The [terminal review](terminal.md) covers focus, output selection and reopening panes. Additional checks include the expanded [font controls](settings.md), [pasted images](chat.md) and [connection dialogs](environment.md).

### Comparing a branch and reopening tabs

In Willow I created one local commit that added three lines. I staged another new file with two lines, added two more lines without staging them and created an untracked one-line file. In the older G3 build the branch view fell back to two raw patches for the partially staged file. Selecting an explicit base omitted the uncommitted files altogether. Compare `fresh-diff-worktree-old118` with `fresh-diff-worktree-settle120`.

After the fix, Changes in both desktops showed the three files and eight additions relative to origin/main. Uncommitted showed two files and five additions relative to HEAD. Returning to Changes restored the chosen branch. Git still reported two staged lines, the two additional lines in the working tree and the untracked file. The picker puts main first. I toggled the remote switches without closing the picker, searched for CAF and chose café, a branch at HEAD. Both showed five additions. See `fresh-diff-compare-switch122`, `fresh-diff-remote-feature122` and `fresh-diff-cafe-selected122`.

In Cedar I selected Info.md once, switched away and came back, then clicked NOTES.md. Both desktops reused the temporary tab. With the apps stopped, I moved NOTES.md out of the project. T3 retained the tab, showed the attempted path and kept the tree visible. The earlier G3 build closed the tab. See `fresh-restore-missing-file120` and `fresh-restore-missing-scope122`. The new build showed the inline error. The text wrapped differently. Returning the file and clicking Refresh in build 122 updated only the tree in G3. Clicking the row opened the original Markdown again.

I entered a short inline review without posting it, visited another project's open diff and switched back. G3 restored the unfinished comment. T3 closed its editor and clicking that line again opened an empty one. G3 deliberately preserves the text. At this width the Comment button in G3 used to wrap. It now shares a line with Cancel and the keyboard hint.

With NOTES.md restored on disk, I reopened both apps, clicked Refresh and checked that the Markdown text returned without clicking the tree entry. See `fresh-diff-notes-reloaded124`.

I opened Commits after selecting café at HEAD. G3 originally listed a commit that was already in the comparison base. Both apps now showed “No commits on this branch.” I changed to Automatic, opened Commits again and saw “Add a canopy” with the same age and short hash. Clicking the item showed only the three added lines in Canopy.md. See `fresh-wide-cafe-empty126`, `fresh-wide-main126` and `fresh-wide-canopy126`. A full restart uncovered a separate issue with the subject disappearing from the G3 header. Compare `fresh-diff-restart-commit127` with `fresh-diff-commit-title128`.

I moved from a line to the blue plus button, opened the comment editor and cancelled with Escape. The first build lost the button when it painted the line indicator. The corrected button stayed visible and the blue line extended from row 124 through 265 in both captured windows. Compare `fresh-diff-hover125`, `fresh-diff-hover128` and `fresh-diff-editor128`. The text inset, caret, shadow, color of the line numbers and keyboard focus after Escape still differ.

### Keyboard navigation across the chat and file panels

With no right-panel tabs I opened the surface launcher, switched threads and came back. The earlier G3 build lost the empty panel. The updated build kept the launcher without inserting an extra tab. Compare `fresh-restore-launcher-return130` and `fresh-restore-launcher-return132`.

Starting in the composer, I used Tab to reach Attach, the model, Voice, Close Diff, Diff, the plus button and the selected commit. Shift+Tab went back in reverse order. I opened the plus menu by mouse and keyboard and visited each row, including the Browser submenu. I checked Home, End, Ctrl+T, Space and Escape. The older G3 menu opened 28 pixels too far to the right with one tab. It now follows the button with one or two tabs. Compare `fresh-diff-open-plus132` and `fresh-diff-tab-two-menu134`.

I chose Files, then tabbed to Refresh files, the search field and the first file. Up, Down, Home and End moved the outline and Shift+Tab returned through the same controls. I opened Branch.md, Canopy.md and River.md with Space. The temporary tab changed each time. See `fresh-diff-tab-tree-space135` and `fresh-diff-doc-activate138`. G3 now shares the Markdown preference across threads. A jump to an explicit line still opens source.

In River.md I used the keyboard to open the folder list and the editor picker. I switched between rendered Markdown and source, checked word wrap, copied the contents, focused Save file and hid and showed the explorer. The contents of both private clipboards had the same SHA-256. I used Home, Left, End and Right on the divider. Both explorers measured 160, 176, 227 and 211 pixels in sequence at 1100 × 780. See `fresh-diff-doc-min139` through `fresh-diff-doc-right139`. The first build kept a tooltip over the editor menu. Focus outlines, text baselines, short italic file names and the editor selection still have visible differences.

### Drafts, settled conversations and the commit toolbar

I entered “Review branches” in an existing conversation and switched to another thread. The settled entry initially lacked the amber background, pen and unsent draft hint. I used the discard control and Ctrl+Z and checked that the text came back without creating a second conversation. I also settled the conversation again. The row now moves to the top of Settled and the same keyboard order follows it. The sample “A short note” has a different draft in the two profiles.

I used Tab and Shift+Tab through the title, project, message copy controls, Reply and Un-settle. The commit diff now has a Refresh button after the counts and before the collapse control. I activated it by mouse and Space. See `fresh-diff-commit-aligned144`. I also closed and reopened the keyboard-selected file tree.

### Reopening closed tabs across conversations

I closed River.md, switched from “Give me a color” to “One more color” and pressed Ctrl+Shift+T. The earlier G3 build stayed in the second conversation. Both apps now return to the first conversation with River.md visible. Compare `fresh-restore-cross-reopen144` and `fresh-restore-cross145`. I closed River.md and the commit view, then restarted both desktops. The first shortcut opened the correct commit and the second showed River.md. The first attempt focused the plus button in G3. The subsequent run focused “Add a canopy” in both.

Shift-clicking Diff while reading River.md previously switched the active tab in G3. After the fix both tabs were selected, the file stayed visible, and the right-click menu offered Close selected tabs. I closed them from the menu, reopened the pair, reversed the selection and closed both with Ctrl+W. The active tab returned first even after restart. Compare `fresh-restore-shift-context145`, `fresh-restore-shift-menu146` and `fresh-restore-restart-reverse146b`. T3 showed a loading placeholder while G3 had already drawn the patch. Focus can still move to different controls when a second tab reopens and T3 remembers an earlier control. The Mac desktop has no equivalent paired check.

### Contrast and restoring device settings

I compared General in dark, light and system appearance. At 1100 × 780 the average absolute grayscale difference on the dark content area from (328, 90) to (1028, 585) dropped from 0.726 to 0.308 on a 0–255 scale with the Linux font changes. The backdrop, header and sidebar still differ.

I changed appearance, In-app notifications, Project grouping and Working section. Both dialogs listed those four items in order. I checked Tab, Shift+Tab, Escape, Cancel and Confirm. Cancel retained all four changes. Confirm returned both to the dark system appearance and restored all three switches. The native shortcut rules, keybindings, model selection and unrelated saved preferences had the same checksums before and after. Clicking Restore again left the disabled control closed. See `fresh-restore-cancel-multi149`, `fresh-restore-confirmed-multi149` and `fresh-restore-disabled-after149`. Opening Language and choosing Sound only in the notifications menu exposed further differences in the available languages and two extra reset icons.

### Language and settings navigation

I opened the language selector and picked each of its eleven languages and System default. With Russian selected I scrolled General, opened the reset prompt, cancelled and then confirmed a reset. See `fresh-locale-ru-anchor153`, `fresh-locale-ru-cancel153` and `fresh-locale-ru-confirm153`. G3 uses strings from the upstream language catalogs for part of the interface. Untranslated strings, longer labels and keyboard hints remain visible differences. Some characters in Korean and Chinese were missing on the Linux host in both applications. See the [settings review](settings.md) and [thread settings](threads.md) for additional navigation and model checks.

### Dragging tabs, remembering a layout and switching panels

I moved a single file and a Shift-selected group across Diff, then tried the same operations after maximizing the panel. I used Escape during a drag and released the mouse both with and without further movement. Closing and reopening the apps preserved the order of files on either side of Diff. Switching conversations retained each conversation's maximized state. Hiding the panel cleared it. See `fresh-tabdrag-group-drop153` and `fresh-tabdrag-restarted156`.

I opened Search history and tried the right panel shortcut, Settings and the command palette. The right panel no longer opens behind the menu. Closing Settings or the palette leaves history closed. Opening thread details also exposed a mismatch between the branch summary and the contents of the next commit. The [Git review](git-summary.md) describes the local repository and the recheck after fixing it.

### Narrow Diff and Files panels

At 800 × 780 I used Tab and Shift+Tab to visit the 24 stops in a sheet with three tabs, a single collapsed file in the commit and the file tree visible. I checked the controls in both directions, then used both arrows and the mouse wheel on the tab strip. The wheel originally moved half as far in G3. I compared the same commit at 800, 875, 915, 980, 981 and 1100 pixels wide. The file header now keeps the filename extension visible and reserves space for the copy button. Compare `fresh-tabdrag-title-875-160` and `fresh-tabdrag-title-875-161`.

I switched to a Markdown file. The first G3 build skipped a focus stop on the clipped path, and its tooltips covered the search box. In the next run I tabbed to the path, the project name, its folder menu and the file controls. See `fresh-tabdrag-filetab13-162` through `fresh-tabdrag-filetab27-162`. I restarted both apps and checked the first two Tab presses after opening Branch.md. I then activated Diff, used Tab and Shift+Tab and opened Canopy.md. A later Tab returned to Add panel surface in both. See `fresh-tabdrag-filetab-164` and `fresh-tabdrag-canopy-diff2-tab-164`. The timing of file loads, the tooltip after switching and the scrolled position of long tabs can still differ.

After hiding the tree in a Markdown preview I used Tab and Shift+Tab to go from the last visible button back to the strip and in reverse. I used both the keyboard and mouse to copy a diff filename, saw the green checkmark and read Canopy.md from both clipboards.

### Folder tabs and the explorer

Clicking Willow above Branch.md originally removed the entire group of G3 document tabs. I repeated that action at 1300 × 780 with Diff, Branch.md and Canopy.md open. Both apps inserted Files beside Branch.md, kept the other tabs and showed the return path. Selecting Canopy.md in the tab strip kept Files. Selecting it in the tree removed the standalone Files tab. See `fresh-tabdrag-orig167root`, `fresh-tabdrag-root168`, `fresh-tabdrag-canopy168` and `fresh-tabdrag-rootchoose168`.

I opened articles/poems/Leaves.md, followed the path up to the project and returned through poems. I opened two different folder tabs and checked Copy path, closing background and active folders, Ctrl+Shift+T, and restarting both desktops with articles selected. Both returned to the same six tabs in a maximized panel. Clicking Leaves.md in the retained path reopened it in the folder's position after its temporary tab had been reused. See `fresh-tabdrag-articles169` and `fresh-tabdrag-leafret169`.

I searched for `inf`, opened Info.md from the results by click and then by keyboard, and switched to Guide.md each time. The query now stays while viewing the result and clears on switching to a different file. I repeated an empty search in two projects, with and without a folder toggle. Tab and Shift+Tab wrapped inside the 860 × 780 sheet in both cases. See `fresh-tabdrag-keyboardinf170`, `fresh-tabdrag-keyboardafter170`, `fresh-tabdrag-wrap170` and `fresh-tabdrag-willowreverse170`.

I added four long filenames to the disposable Willow checkout. The narrow tree now preserves the extension, and a clipped label shows its full name on hover. Compare `fresh-tabdrag-hoverBanana170` and `fresh-tabdrag-tsxdone171`. The tooltip is confined to the G3 window. In T3 it can extend beyond the edge. Undotted names, keyboard focus after navigation, indentation guides and tab scroll offsets still differ in some cases.

The [project](projects.md), [folder](folders.md), [environment](environment.md) and [composer](chat.md) notes cover further checks of snooze controls, cancellation, SSH suggestions, compact dialogs, references, local image previews and unsent text.

### File selection, dragging and returning to a folder

I opened the expanded Diff and clicked Copy path immediately as the control appeared. I repeated it after moving away and back. Both clipboards contained the path. See `fresh-tabdrag-fastcopy173` and `fresh-tabdrag-fastcopyagain173`.

In Files I selected a range, toggled individual paths, used Shift with the arrow keys and pressed Ctrl+A in the tree. I dragged Branch.md, River.md and Canopy.md together into the draft. Both composers showed three file references in that order. I copied them, deleted individual references, undid the drop and restored it with redo. I also dragged one file and a directory, released outside the text box and pressed Escape during a drag. See `fresh-tabdrag-multi174-drop`, `fresh-tabdrag-multi174-undo`, `fresh-tabdrag-multi174-redo` and `fresh-tabdrag-folder176-drop`. The drag image, selection colors and caret still differ. None of those drafts was sent.

I opened the tree menu by right click, Shift+F10 and the physical Menu key. I checked the position, Home, End, Up, Space, Escape and Copy path. The keyboard menu now appears at the right edge of the selected row and Space leaves it open. The native menu stays inside the app window.

In Cedar I previewed Revisit.md, opened its parent folder and replaced the temporary file with Spring.md. I moved the first file out of the disposable project, returned through the path and then put the file back. Both desktops reopened the previous preview in the folder’s tab position and kept Spring.md. Compare `fresh-tabdrag-misspost177` with `fresh-tabdrag-storyreturn178`. G3 keeps one previous clean local preview for this case. It retains the original revision for saving and clears the in-memory copy when the checkout changes.

I repeated the same sequence with First.md and went back to the stories tab. G3 previously focused Search instead of First.md. In the follow-up both apps outlined First.md while showing stories as the selected directory. Down moved to records in both. Returning via Revisit.md and pressing Tab and Shift+Tab visited the same arrow and folder in both desktops. See `fresh-tabdrag-focusRow179` through `fresh-tabdrag-focusLeft179`.

### Delimited files

The first comparison of Bloom.csv showed the table in T3 and an editor in G3. I tried quoted commas, semicolons, tabs, multi-line fields, blank records and rows with more columns than their header. I switched to source and back, hid the tree, scrolled horizontally and used Home, End, Page Down and arrows. In `fresh-tabdrag-csvEnd182` both desktops show rows 381 through 400. I scrolled once and switched files. On return both showed row 5 first in `fresh-tabdrag-csvReturn181`.

G3 initially supported only copying the entire table. In `fresh-tabdrag-csvMulti182` dragging across two rows and copying produced Apple, 8, juice, pie, Pear and 10 as five lines in both clipboards. The third line included a comma. I also copied part of a single cell, then selected all and checked the original file contents. The focus outline, scrollbars, some column widths and text wrapping still differ. That short tab round trip does not establish persistent scroll positions across restarts.

### Self-contained HTML files

I opened Zinnia.html and Zulu.htm, clicked Show plot, typed into a field, moved the caret, deleted a character and scrolled to End of garden. The original G3 view showed source. An intermediate build placed black text on a dark background for the unstyled page. Compare `fresh-tabdrag-htmlPlain183` and `fresh-tabdrag-htmlPlain184`. I switched between source and preview, changed files and restarted the native app. The source choice survived.

I used the globe to open Field guide, interacted with the page, reloaded it and closed the browser tab. Both apps returned to the tests folder and focused its search field in `fresh-tabdrag-htmlTabClose185`. The tree offsets differed. G3 displays the local document path in the address bar. T3 uses an ephemeral asset URL. The input focus color, source highlighting, browser startup time and file tab scroll position still differ.

### Mermaid diagrams

I opened flowcharts, a sequence diagram and a pie chart from Files. The first pie lost horizontal space when the explorer was open. The renderer now sizes the chart to the actual pane width. I hid the tree, showed it again and resized the window. Compare `fresh-tabdrag-diagramBoot187`, `fresh-tabdrag-diagramGrow187` and `fresh-tabdrag-diagramShrink187`. The pie was 240 pixels across in both apps in `fresh-tabdrag-diagramFinally191`.

In a tall drawing I used the mouse wheel to inspect Row 1 and scrolled down to Row 13. I opened the enlarged diagram, copied text from source, switched back to the drawing and checked that malformed input produced an error. I also opened a file containing a resource URL. Both apps refused to draw that file. See `fresh-tabdrag-diagramWheel189`, `fresh-tabdrag-diagramEnd189`, `fresh-tabdrag-diagramSrcNodes189` and `fresh-tabdrag-diagramSrcPetals189`.

The first drawing can take several seconds to appear. Syntax colors, fine detail when magnified, scrollbars and keyboard behavior can differ. The native diagram renderer does not typeset math. I checked these previews on Linux. The Mac used for packaging did not have Chrome installed.

### Follow-up comparisons through build 206

I returned to the [Threads model picker and Add Environment dialog](environment.md#returning-from-the-threads-model-picker). I also checked the [default branch warning and push destinations](git-summary.md#named-remotes-and-default-branch-prompts) with disposable local repositories. The [folder browser](folders.md), [chat link and selection](chat.md) and [custom model editor](threads.md) reviews include wide and compact layouts. The [Linux timing samples](../../benchmarks/README.md) measure three shortcuts on a completed conversation. They cannot establish visual or functional equivalence.

### Resource warnings

While the disk was busy I noticed a sidebar warning in the reference app that we had missed. See `fresh-tabdrag-OverloadHover206` and `fresh-tabdrag-OverloadPopup206`. I used temporary 256 MiB volumes in separate Linux namespaces to exercise low disk space without filling the host disk.

The first version wrapped the final dismissal option. In `fresh-pressure-details208` and `fresh-pressure-untilclear208` the same click dismissed both warnings. I released the temporary space, then reduced it again. Both apps showed the warning again in `fresh-pressure-return208`. I clicked the X, checked the one-hour option in `fresh-pressure-hour209`, and in `fresh-pressure-popup210` saw 11.0 MB and the same three choices. Two Tabs and Space dismissed the warning until 9 am the next day. I verified the stored local time. Some early reference processes exited while setting up the isolated display. Only paired captures are included. Colors, timing and truncation differ. There is no per-agent ranking or force-stop action in G3.

### Follow-up comparisons through build 210

I reopened [Threads and SSH](environment.md#combined-build-210), [the project chooser](folders.md#wide-project-chooser-in-build-210) and [Git in the floating details view](git-summary.md#floating-details-and-keyboard-focus). For a closer look at the remaining differences, the following crops use the top left of the full window as the origin. Each count compares the T3 and G3 pixels at the same location. There is no tolerance for text position or caret blink in the middle column.

| Capture and crop, x y width height | Any RGB change | At least one channel differs by 16 or more |
| --- | ---: | ---: |
| LatestSshSettled210, 266 191 768 398 | 105,933 | 2,373 |
| LatestModel210, 741 93 362 341 | 111,719 | 2,779 |
| LatestFallback210, 741 160 362 342 | 120,209 | 5,311 |
| pressure-popup210, 18 583 360 121 | 10,383 | 2,833 |
| GitReviewPush210, 112 277 576 226 | 56,998 | 2,807 |

The [distribution measurements](../../benchmarks/README.md) use the Linux binary extracted from the package. On ZRail I captured the Apple Silicon welcome window at 2200 × 1452, verified the ad-hoc signature after extracting the archive, started the extracted application and checked status. Accessibility and Screen Recording were unavailable. This leaves the Mac controls, paired Mac screenshots and Mac performance unverified.

### Follow-up comparisons through build 216

The offline gallery includes 14,633 additional comparisons from several builds. The 617 additions since build 210 include 131 [file link](chat.md) pairs, 170 [project and worktree settings](threads.md) pairs, 170 [diff](diff.md) pairs, 142 pairs covering [commands](search.md), [project creation](folders.md), [Git](git-summary.md) and Sharing, plus four [GPU comparison](../../benchmarks/README.md) pairs. The same-size archive includes intermediate failures and captures during transitions. A pair count does not establish a visual match.

I used Tab and Shift+Tab on file links, checked selected Markdown on the clipboard and opened a local file. I compared inherited workspace resets and usage switches and checked expanded context around three changed lines. The detailed notes link the remaining differences to captured states. In Sharing, I typed a sample client label, pressed Tab, compared presets, scrolled and resized to 468 × 595. Build 216 still lacked keyboard indicators and the responsive pairing sheet. No invitation was submitted during this comparison. The Apple Silicon archive passed signature checks, started on ZRail and returned CLI status. A capture-enabled build rendered the welcome window. The OS did not grant screen capture or input automation.

### Follow-up comparisons through build 249

The offline viewer includes 17,467 additional pairs across multiple builds, including 2,834 added since build 216. The Additional states page can search capture names and descriptions. It displays ten results at a time. Click either image to inspect its full resolution. These are observations of successive builds. Some pairs show intermediate mistakes, different selections or transitions.

- I went from the [Threads picker](threads.md#switching-between-pointer-and-keyboard-in-the-model-list) to [Environments](environment.md#opening-from-threads-in-build-249) and opened each connection method. A separate pass covered pairing links and the compact sharing dialog.
- I used the [panel launcher](chrome.md#following-focus-out-of-the-launcher), profile list and keyboard controls, checked the draft breadcrumb, then followed the [project picker](folders.md#from-the-draft-heading-in-build-249) to Local folder. I also checked the [commit dialog](git-summary.md) in a disposable checkout.
- Reviewers compared [chat selections and Find](chat.md#selection-actions-above-find), [file gutters and diff comments](diff.md) and [theme contrast and focus](settings.md). The follow-ups include checks at 400 pixels wide and across the point where the selection controls wrap.
- The Linux distribution captures include the initial draft, the reopened conversation with its sign-in warning, the state used for measurement and the end of each run. The [measurements](../../benchmarks/README.md) cover the palette, Settings and sidebar. On ZRail, the extracted ad-hoc signed Apple Silicon app started and returned status. A separate capture build produced the welcome image. I could not exercise macOS controls or capture the original Mac desktop with the OS permissions available.

Remaining differences include the profile menu's stationary hover, the bottom edge of Show more, keyboard hint timing and position, the text on Sharing, and line spacing in some mixed-file diffs. The Mac image has no paired reference. The earlier 672 pairs still have differences and have not all been recaptured on build 249.

### Follow-up comparisons through build 277

The offline viewer contains 20,393 additional pairs from successive builds. The 2,926 additions since build 249 include failed intermediate attempts, visits to the same controls with different focus and selection, and eight pairs from the packaged build 277 measurements. Every original pair still has a nonzero pixel difference in its archived follow-up. The 672 states have not all been repeated on build 277.

- In [Threads and Environments](environment.md#show-more-and-placing-the-picker-in-a-short-window) I compared Show more with Reasoning focused and repositioned the model list in a short window. With the picker open, a single click on Environments reached the map. [Local folder](folders.md) showed the directories in the disposable home. I browsed through Projects to North Woods, added the folder and opened it from the project picker.
- The [sidebar and desktop review](chrome.md#sidebar-cards-and-editing) covers range selection, reordering by dragging, a one-minute snooze across restart, thread links, context menus and focus in Thread details. [General settings](settings.md) includes resetting device preferences on temporary profiles. [Terminal tabs](terminal.md) includes selecting labels, keyboard focus on an inactive tab and typing without sending text to the shell.
- I also compared [message selection and paste](chat.md), [mixed file changes](diff.md), and [shortcut editing](settings.md). The form used to send the SSH request displays host or alias, username and port. G3 still makes a G3 connection. The hosted T3 service and its pairing protocol are unavailable.

The table gives examples at 1300 × 780 on the two Linux desktops. Search Additional states for the capture name. Each crop uses its top-left x and y, followed by width and height in pixels. The last column counts a pixel when at least one RGB channel differs by 16 or more. Both counts include differences in text, carets and blurred backgrounds. A small pixel error does not verify the action behind a control.

| Capture | Crop | Any RGB change | At least 16 |
| --- | --- | ---: | ---: |
| FinalModel277 | 741 93 362 341 | 112,429 | 5,372 |
| FinalSSH277 | 266 191 768 398 | 105,922 | 2,360 |
| FinalFolderProjects277 | 362 195 576 364 | 82,685 | 2,190 |
| DWithDetails276 | 358 368 150 136 | 2,285 | 1,958 |
| ThirdTab277 | 470 60 280 232 | 63,929 | 1,790 |

The [Linux timing and memory report](../../benchmarks/README.md) distinguishes the two builds and rendering modes. I verified the Apple Silicon package on ZRail by extracting it, checking its ad-hoc signature, starting it and requesting status. The separate capture build produced a 2200 × 1452 welcome window. I could not operate the Mac controls or collect equivalent T3 captures with the available macOS permissions.

### Follow-up comparisons through build 325

The viewer contains 24,541 additional paired states from successive builds. These include 4,148 since build 277. Examples include earlier failures, repeated keyboard stops, the same menu with different data and eight captures from the build 325 performance comparison. They cover a smaller number of distinct features. All 672 archive entries have follow-ups, with different pixels in every pair. I did not recapture all 672 on build 325.

I opened the Debian package on Linux with a signed-out local model catalog. The names beginning with `final325` identify that build and the matching T3 Code 0.1.15 windows. Earlier screenshots are labeled by the stage when they were taken. In Additional states, search with spaces between the words.

- From [Threads](model-scroll.md) I opened Model, expanded the list, scrolled down and clicked Show less. I clicked [Environments](environment.md#packaged-model-map-and-connection-dialogs) while the list was still open, then used Add environment, Remote link and SSH. I tabbed from host to port and pressed Escape. Both apps returned to the map. T3 Connect, Preview tunnel and the version row in Sharing & access still differ.
- In [Projects](folders.md#directory-suggestions-in-the-package) I opened Local folder, entered Projects, typed wil and used the arrow keys and Tab to complete the path. I also [cloned a local repository](folders.md#cloning-from-a-local-git-repository) in both apps, compared branch order, then opened [Workspace](git-summary.md#branch-list-and-workspace-menu-in-a-narrow-composer) above the control with Files docked and below it without Files.
- I closed and reopened the [Files panel](folders.md#files-beside-a-new-draft) with both pointer and keyboard. After opening a shell with Add above Files, I used Close all and reopened Files. Both desktops returned to Add, with Refresh files next. The [terminal review](terminal-groups.md) also covers the stacked and side by side groups. In the split shell I checked the PTY size, then printed 65 lines and compared scrolling.

These are 1300 × 780 Linux captures of build 325. The crop columns give left, top, width and height in pixels. The last column counts pixels where any RGB channel differs by at least 16. Small color changes, text edges, backgrounds and cursor timing contribute to the counts. Each comparison uses the actual window content.

| Capture suffix | Crop | Any RGB change | At least 16 |
| --- | --- | ---: | ---: |
| final325-model | 741 93 362 341 | 112,081 | 2,704 |
| final325-model-end | 741 83 362 352 | 121,947 | 2,843 |
| final325-ssh | 266 191 768 398 | 59,114 | 2,340 |
| final325-folder-projects | 362 195 576 396 | 32,608 | 2,249 |
| final325-willow-after | 760 0 251 184 | 2,284 | 1,267 |
| final325-willow-prompt | 394 305 512 170 | 10,288 | 5,690 |

The Apple Silicon app passed ad-hoc signature verification after extraction on ZRail. I launched it and used the status command. A separate build from the same sources captured the 2200 × 1452 welcome screen. The host denied Accessibility and screen capture. I could not compare Mac pointer input, the original Mac window or Mac performance. See the [measurements](../../benchmarks/README.md) for the two Linux runs.

### Follow-up comparisons through build 361

The additional states archive includes the following follow-ups to build 325. The 672 original pairs still refer to the earlier manual review. The new captures include intermediate failures and repeated visits with different widths, keyboard focus, open menus and data. The number of images is not a count of completed features.

| Area | New paired captures | What I compared |
| --- | ---: | --- |
| [Composer and files](composer-followup.md) | 330 | Mentions and skills, project browsing and dragging paths into a draft, reopening after a restart and the Ctrl+P results |
| [Draft heading and Settings navigation](composer-followup.md#draft-heading-and-navigation) | 75 | Keyboard and pointer focus, compact project picker, model search and the route to Environments and SSH |
| [Threads and sidebar](threads.md#sidebar-menus-project-limits-and-drafts-after-restart) | 423 | Menu navigation, limits, opening saved drafts, Discard and reverse Tab |
| [Models, Threads and Environments](settings-envpick.md) | 95 | Placement, search, provider status, fallback model and unsaved changes |
| [Settings visuals](settings-visual.md) and [onboarding](onboarding-path.md) | 219 | Appearance, restoring defaults, license notices, first launch and installing the command |
| [Scheduling](settings-scheduled-dialog.md) | 255 | Dialog layout, dates, year grid, keyboard and editing |
| [Fonts and row editor](settings-type-rows.md) | 264 | Preview scrolling, sample actions, keyboard stops, drag, compact menus and reset |
| [Diff](diff.md#split-wrapping-indentation-syntax-and-dragging-a-comment) | 384 | Wrapping, indentation, selecting across lines and commenting |
| [Side chat](side-chat.md) | 205 | Restoring tabs, close actions, moving a conversation to the main view |
| [Turn and title errors](turn-approval.md) | 274 | Stop during startup, Resume, dismissing and copying diagnostics, automatic fallback and manual regeneration |
| [Packaged desktop](composer-followup.md#packaged-desktop) | 37 | Local folder, keyboard completion, Ctrl+P, the wrong focus after Shift+Tab, filtering and paging |
| [Benchmark windows](../../benchmarks/README.md) | 15 | Nine pairs from build 357 and six from build 361, with and without GPU acceleration |

Through build 361 the viewer includes 27,117 additional pairs, of which 2,576 followed build 325. I kept the failed keyboard interactions in the gallery. These include an unintended visit to Voice settings while using the file picker.

The provider rejected the local requests. Those runs verify interruption, the actual retry input and the error displays. They do not establish a completed turn or approval on this build. After inspecting the failed prompts I also hid Edit from here for an immediate rejection without a checkpoint. The paired images predate that change.

The Apple Silicon archive passed ad-hoc signature verification after extraction on ZRail. I launched the extracted app, ran its status command and inspected a 2200 × 1452 welcome capture from a separate build with GPUI capture enabled. The macOS window controls and pointer paths remain unverified. The [performance notes](../../benchmarks/README.md) cover the Linux packages.

## Shared rendering changes

The archived images show sharp background text through many overlays. The desktop now blurs an in-memory copy of its own window when a modal opens. This applies to Settings, the command palette, folder selection and nested settings dialogs. X11 uses the window’s own Composite pixmap. The Mac build uses its Metal renderer. The app drops each image when its dialog closes. These surfaces still differ from a live CSS filter. The backing stays still during animation or streaming and scales with window size. A tint substitutes when the platform cannot supply the window texture or when its area exceeds 12 million physical pixels. Some attached popups also use a blurred window image. Other small popups use a tint. When a dock becomes a sheet with a dialog open, the desktop switches to a tint until the next opening.

## Remaining gaps

The port still differs in backdrop blur, font rendering, focus and hover details, icons, some menu placement, editor and diff behavior, and platform-specific dialogs. Provider inventories, activity, account availability and generated text vary. We preserved actual permissions and kept extra title-generation requests opt-in. Multi-environment grouping, the T3 service protocol, hosted features, integrated browser and device views remain incomplete. The new pull request watcher was not verified against a live merge. See [coverage](../coverage.md) for more detail.
