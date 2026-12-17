# Window controls, command palette, inboxes and custom snooze

These observations compare the archived T3 and G3 images by eye. Changes listed here concern specific controls. They do not certify identical screens. Live checks used the Linux desktop with an isolated profile. The captures include different historical builds and different profile contents.

I opened the palette by keyboard, selected Repositories from an Add project search, browsed a local directory, and checked the settings destination again from the new project. G3 shows its checkout there. The current Repositories page also supports adding a second tracked folder to the same project. In Issues I hid the new project independently, restored Show all, and saved a view. I also navigated from the thread menu through Snooze to Custom, changed the duration, linked an existing public PR by URL, opened its action menu and removed the link. That verifies manual linking. No new pull request was created to exercise automatic linking.

The follow-up used the unpacked Linux package first. Pressing Down once from the source picker skipped New project and selected Local folder. Returning from Git URL left every source unselected. The Continue button also lacked its Enter tooltip. The project picker’s back arrow already restored a highlighted first action. The keyboard Backspace path needed to return to an unhighlighted list. These are separate transitions even though their destination is the same screen.

In the rebuilt desktop I checked the following transitions against the reference images.

- For `folders/git-back`, Backspace from Git URL highlighted New project. From a fresh source list the first Down also highlighted New project. For `folders/back-button`, clicking the arrow from Local folder returned to an unhighlighted source list.
- For `projects/back-button`, I opened the project list with Ctrl+N from the palette. The back arrow highlighted the current project action. For `projects/backspace`, Backspace returned to the same action list with no highlight.
- I saw Continue (Enter) over the clone button and Add (Ctrl Enter) with a folder selected. Ctrl+F from the palette opened Find in thread. The theme query showed paired preview images. I opened the additional Theme Editor: Toggle keybinding result. The preview tones still differ slightly.
- I hovered the refresh button in both inboxes and verified the labels Refresh issues and Refresh pull requests. The isolated profile had no pending remote projects, so I could not observe the busy state.

In another Linux pass I opened the linked public PR on GitHub through the native panel and inspected its Summary, checks, Timeline and Code. The reference was `pingdotgg/t3code#53871`. I viewed the diff and unlinked the PR from the local draft. I did not merge, comment or submit a review. I also discarded a selected draft and an unselected draft, restored each with Ctrl+Z, and confirmed that Undo preserved a later edit and reported the revision conflict.

I tried F6 and Shift+F6 with a conversation, its composer, Search, the launcher and a terminal. I launched the MCP dialog directly from the palette and closed it both with Cancel and Escape. Each returned to the conversation. No configuration was copied. A new supervised Codex turn showed Starting Codex and returned Ready. For the startup check I turned off Codex in the scratch profile, restarted, opened provider settings from the empty composer, and enabled it again.

The 141 window and inbox states and 22 custom snooze states each have a fresh Linux capture. They span several builds. Five Ready Reply variants used Xvfb with software Vulkan. Four used the release executable on a private Weston and Xwayland display. Weston reported AMD Radeon Graphics and the native process’s graphics engine counter increased from 6,067,791 ns to 91,954,314 ns while I reopened the conversation, toggled the sidebar and visited Screen reader settings. I also revisited Scheduled tasks and returned to the conversation on both displays. The three package states used isolated database copies with the earlier Debian package and the 0.1.0-3 review package. Those three captures record older executables.

I then repeated all 22 custom snooze screens on one rebuilt release using the AMD display. I entered 12:24 PM to match the reference clock, picked January 2, switched to AM and selected 01:24. After returning to December I tried a past time and then a zero duration. Both errors appeared. I changed Hours to Minutes and used both step buttons. The inset blue focus ring stayed on the value. The picker now opens at the same position as the reference. Small text and icon differences remain.

Opening the thread menu after hovering over the thread exposed another difference. The thread details card was missing, and adding it initially left a blurred copy behind the snooze dialog. I repeated the transition after repairing the backdrop. I also opened Edit snooze options and pressed Escape. The blue keyboard focus outline and the card with the project, machine and model returned to the originating row. Pressing Enter opened the thread.

In a newly created scratch thread I found that the server refused to link a public PR URL unless I initialized Git. After the fix, entering a bare number still requested a full URL and the GitHub URL worked. I opened the PR panel, checked that Ctrl+Shift+C copied the exact URL, then unlinked it. The same shortcut copied the folder path in Files. Copying the thread itself still yields G3’s local thread reference. Hosted thread links, remote review actions and automatic PR status polling remain different.

In a further Xvfb pass I compared every named window, custom snooze, folder and project state again. The process used the Auckland time zone for the weekday presets and Denver for the Sunday presets. The host clock was unchanged. I repeated all 22 custom snooze states with real Blue Shades and Pale Yellow conversations and the same model and effort as the reference. The first local response to the yellow prompt was Buttercream and the original was Primrose. I also reopened ten Issues views and fourteen Pull requests views. Everyone and All projects now fit next to their labels in the filters.

## Follow-up checks on the desktop

I reopened the details card on a submitted scratch conversation with both the toolbar button and Ctrl+Shift+B. The keyboard path now focuses the first drag handle, with a blue outline. Escape closes it. The scratch card no longer offers Initialize Git after the first message. I right-clicked the card to check the visibility menu over the blurred conversation. The grip dots, blur and chevron still differ slightly.

In Issues I hid the only project and used Show all projects to bring it back. I checked the stacked cards above the empty state again after correcting their fill, position and size.

I opened the duration menu, changed the unit, used both step buttons, and changed the evening preset to 5 PM and back to 6 PM. On Sunday the first two times in the menu were 12:23 PM and 2:23 PM. In Settings they were 12:27 PM and 2:27 PM, as in the two reference images. I used the Anchorage time zone for this run. The top permission label reflects this profile's permissions. The local response to the yellow prompt, the age of the threads and the availability of a separate scratch folder still differ.

**Turn into project** depends on the thread having its own folder. I started without an agent, created a single No project thread and named it through the desktop socket while it still used the shared scratch folder. The older menu offered conversion. With the corrected guard the menu omitted it, a direct promotion request returned an error, and the server still listed zero projects. Opening a terminal allocated a private folder. I right-clicked the same thread, selected Turn into project and named it Personal notebook. The resulting project used the existing private folder. The server still listed the original thread ID.

That conversion exposed a second problem. On a renamed scratch thread the first terminal opened on the server, but its drawer disappeared when the folder changed. In the rebuilt desktop I pressed Ctrl+J on another named thread with no private folder. I ran `pwd`, converted it to Terminal notes through the menu, and ran `pwd` again. The drawer stayed open. The two paths and the terminal ID matched across the conversion.

## Project searches beyond the original set

I opened T3 Code and two builds of G3 at 1100 × 780 on Linux. I made 30 additional pairs in separate disposable homes. In both apps I used Add project, Local folder and Enter to open the same sample project. I compared the following states manually.

- At startup, with no draft, and in a draft without a project, I pressed Ctrl+P and Ctrl+Shift+F. The first two states offer a disabled search field. A scratch draft has an active field. The earlier G3 build silently created a new draft when no project was open. The current implementation leaves the home screen intact.
- Ctrl+P now shows one row per file, the project name, an icon, the basename and the relative path. I typed `Notation.md`, `Ntm`, `404` and `md`. The full name selects one matching file and `404` gives the empty result. Both apps selected Notation.md for the fuzzy query. The order of the other fuzzy hits can differ. The picker uses the same underlying fuzzy matcher as T3 and a simpler ranking model.
- Ctrl+Shift+F stayed in the dialog as I searched for `the`. I saw three matches, then one with Match case enabled. I turned on Match whole word and Use regular expression. The expression `x|Sample` yielded five lines across two files. An unmatched opening bracket showed the error and three literal results. I tried a missing term, used the arrow keys, hovered and clicked the third match. Both apps opened line 18. I also pressed Down and Enter from a file search to open Readme.md.
- Ctrl+K and `go to file` opened the picker. Escape restored the filtered command palette with the first row highlighted. A second Escape closed it.
- In a fresh process I used Ctrl+Shift+F before opening Files or Ctrl+P. I searched for `the`, pressed Down twice and Enter, and saw line 18 of Notation.md alongside a populated file tree. Earlier builds left the tree empty on this path. I opened Readme.md with Ctrl+P, Down and Enter and checked that both tabs stayed open.

T3 uses a persistent index. G3 enumerates at most 10,000 workspace entries for file browsing and reads text files up to 2 MB for content search. G3 limits each file to 100 matching lines and the results to 500 lines. Its syntax colors, caret timing, scroll position, toggle details and background blur can differ. The two profiles also had different default permissions and command-line installation status.

## Thread menus, Snoozed and Settled

I compared T3 Code 0.1.15 and G3 in separate windows on one Linux desktop with a shared disposable home. I selected New thread on master in both, typed a draft and switched to a different draft in the same project. T3 offered Path on a normal draft and Path and Branch on the draft created on master. In G3 I checked that Path copied the checkout directory and that Branch on the saved conversation copied `master`. Right-clicking the No project breadcrumb now opens Project settings with No project selected. Both menus used a light surface in the final Linux comparison. G3 kept the menu inside the window. T3 used a native menu, with slightly different text rendering.

I moved a synthetic conversation from Project Alpha to No project and back. Then I moved the conversation between Project Alpha and Garden while it was settled. I compared the current folder, empty search, a filtered match by name and by path, selected and unselected radio buttons, keyboard focus through the footer, the confirmation and the success message. I tried the dialog at 1100 × 780, 720 × 520 and 400 × 360. The smallest view leaves very little room for the scrolling destinations. The old G3 command list changed folders immediately. The current dialog requires a separate confirmation, keeps files in place, and clears the prior checkout selection. I checked that branch actions disappeared after the move. I reopened Move from the title and pressed Escape. Both desktops returned focus to the title with its blue outline, chevron and tooltip. I also confirmed a move to Garden and back by keyboard and saw the title regain focus after confirmation. In the final Linux distribution build I repeated the title sequence. Clicking opened the menu with no initial highlight. Pressing Enter with the title focused opened it with Find in thread highlighted. Both desktops retained the blue outline and chevron while the keyboard menu was open and restored the title tooltip on Escape.

In the Settled shelf I compared idle, hovered, active and active-hovered rows against both the imported history images and a live Project Alpha thread. The project mark is now 16 px and gray at rest, including on the selected row. Moving the pointer over it restores the original color. I restarted G3 with a draft open and hovered a different settled thread whose last turn failed. Both cards showed the full unavailable model ID, a red Error occurred line and no stale branch after moving. Their lower edges aligned with the hovered row above the footer. Thread ages, glyphs and the update indicator still differ.

I also compared two local folders named Child folder and Garden with the same Git origin. Both sidebars used `pingdotgg/t3code` for the two draft cards and kept the individual folder names in the conversation header and Move dialog. Right-clicking the settled row at the bottom opened both menus above the pointer, with Move to project in the same position. The earlier G3 dialog wrapped paths a second time at slashes, adding 48 pixels of height in the 1100 × 780 window. After the change both dialogs broke the three paths at the same characters. I saw both apps focus Garden on Tab, select it on Space, advance to Child folder on Down and focus Cancel on Tab. Pressing Enter on Cancel returned focus to the originating row with its card above the footer.

I opened a local Git folder from an existing conversation whose Codex provider failed to start. Both desktops retained `gpt-5.4` with the Unavailable badge. I copied the same draft containing a literal plus sign through Copy prompt link with repo and model in each desktop. The clipboard text matched exactly, including the encoded plus sign, repository, provider and model. I also verified that a No project draft exposed just Copy prompt link and produced the same plain URL in both apps. I did not open the copied links or send the drafts. G3 leaves Send disabled for a provider that was never enabled. The desktop supports repository links for GitHub, GitLab and Bitbucket Cloud. This does not provide hosted URLs for G3 conversations.

In both Linux apps I hovered the active thread, used its clock to snooze it for one hour and reopened it from the Snoozed list. The clock and Settle label now appear on hover. The compact row shows the remaining time or infinity for an indefinite snooze. I saw the timer advance with the window idle. I also tried the clock with Down and Enter, clicked Wake now in the conversation, and used the wake action on the compact row.

Snoozing the selected conversation now advances to another visible conversation. Snoozing a background thread leaves the selection alone. I checked Undo, Settled, Un-settle and the empty shelf. The original benchmark profile had zero settled threads and an expanded shelf. G3 had one settled thread and a collapsed shelf. I archived that thread in a disposable copy and expanded the shelf. Both then showed zero and a down chevron. The update indicator still differs when T3 offers an update and the local build only has a manual check.

I compared a thread with a private folder and another without one. Both apps offered Turn into project only for the private folder. In the new captures I used Ready Reply for the former and Pale Yellow for the latter. I switched Auto-settle behavior to Never, reopened the menu, restored Follow settings, and verified the clipboard value from Copy → Thread ID. The native Linux fonts, check mark, thread ages, generated reply and some icon details still differ.

## Files panel and editor

I opened the same disposable checkout in T3 Code 0.1.15 and G3 on Linux at 1100 × 780. I compared the tree before and after opening nested directories, Refresh, Expand all, Collapse all, an empty directory and the file, folder and tab menus. I searched for `math`, `intro`, `theme`, `src`, `docs` and `ts`. I also expanded the breadcrumb menus through two levels and returned by keyboard. The menu now shows the full “Back to Project Alpha” label and “This folder is empty.” In both apps, clicking the toolbar folder icon on `src/index.ts` opened the same `src` directory in Files.

I tried Keep open, Copy path, Close to the right, Close others, Close and Close all. In G3 I edited Notes.txt, saw the dirty marker, checked the saved text on disk and undid the edit. I also closed all tabs immediately after typing, reopened the panel, saw the launcher, reopened the file and removed the temporary edit. I turned wrapping off and on, copied file contents, hid and restored the tree, opened a Markdown preview and switched back to source. I opened review forms on lines 1 and 3, typed notes and dismissed one with Escape and one with Cancel.

With the caret in TypeScript I pressed Ctrl+F, searched for `total`, stepped forward and back, and toggled case, whole words and regular expressions. The three matches fell to two with Match case. I tried a partial word and an invalid expression, then searched again. I replaced the first `add` with `sum`, undid it, replaced both occurrences and undid that change. I checked the file contents on disk after each operation in both apps. In one reference run, changing windows moved focus to the composer and Enter submitted the sample word `total` to the isolated desktop. Its provider failed to start. I repeated the comparison after explicitly focusing the search input.

In the last comparison the counter read “2 of 2” after undoing one replacement and “2 results” after undoing Replace all in both apps. Ctrl+H left the source editor unchanged. Earlier G3 builds opened a second search bar.

Remaining differences include source wrapping at punctuation, caret and focus timing, vertical spacing around inline comments, compact path spacing and menu text rendering. In the narrow editor G3 keeps the Find controls inside the pane while the reference clips some controls. G3 uses Rust regular expressions, skips zero-width matches and bounds the number of simultaneous highlights to 8,192. These checks cover a local text editor and one system file manager. They do not establish parity for other external editors, remote files or all preview formats.

## Panel launcher and browser tabs

I compared another 96 screenshot pairs from T3 Code 0.1.15 and G3 on Linux. Both main windows measured 1100 × 780. I used the centered launcher and the plus menu next to an open TypeScript file. In both I opened the profile menu, stepped between Default and Incognito, moved back to the parent with Escape and navigated the panel choices by keyboard. I opened the Browser with Ctrl+T then B and with Down then Enter. The profile arrow no longer adds a tooltip. The keyboard outline now returns to the arrow after closing the menu.

I opened an Incognito tab, muted and unmuted it, duplicated a tab and closed tabs in different orders. I checked Ctrl+W and Ctrl+Shift+T after closing the last tab and hiding the panel. I tried an unsent address, clicked away, focused the address again, pressed Escape and tried Find with an empty page. I opened More, Appearance and the device toolbar toggle. I changed zoom from the menu and the keyboard, reset it, started annotation, canceled with Escape and clicked the empty page’s camera. I compared the 320 × 200 floating view, hovered its controls, returned to the main panel and opened and closed a 496 × 310 preview window.

I opened Developer Tools for a blank page in both apps. I also opened it from two G3 Default tabs and checked that one isolated Chrome process served both and exited after closing them. In an existing profile the inspector had been docked and part of the window was blank. I undocked it using Ctrl+Shift+D. G3 now starts new profiles with the inspector undocked. It leaves existing preferences intact.

In ten additional paired captures I opened a fresh Incognito tab, opened Developer Tools from More and saw the inspector fill the 800 × 600 window on first launch. I clicked Console, returned to Elements, resized the inspector to 960 × 680, restored its size and closed it. This exposed a stale frame after resizing, a different initial viewport and an extra address focus outline when Ctrl+W returned to the previous tab.

I followed up with 56 paired captures. I clicked between two tabs, tried Ctrl+L and Escape, closed the first tab and the second tab in separate runs, and reopened them with Ctrl+Shift+T. I repeated the closing sequence with Incognito. New and restored tabs focus the address. Returning to a previous tab now leaves the address unfocused. The focused field’s outer and inner blue edges match at the sampled positions. In the first image after a cold start T3 lacked the focus outline seen on later openings. T3 also showed a focus ring on the plus button after closing a restored Incognito tab with Escape followed by Ctrl+W.

In both apps the empty guest now reports a 1264 × 784 document body inside a 1280 × 800 viewport. I compared Elements, Console, Sources and Network, then switched tabs in the narrow and wide Incognito inspector. I used 800 × 600, 960 × 680, 700 × 702, 480 × 580, 910 × 490 and 1060 × 718 windows. The updated inspector reflowed at all six sizes. At 480 pixels wide Styles moved below the document tree. The old 800 × 600 content no longer stretched to fill a larger window. I closed the browser tab with its inspector open and checked that its inspector window and Chrome process went away.

G3 uses installed Chrome. Its extra device toolbar button shifts the top row of Developer Tools. In the 800 × 600 Elements comparison the pixel differences were confined to that row. Chrome’s Network view still differs in its timeline, text and empty state. The window manager also placed the two apps’ inspector windows in different positions.

In 32 more paired captures I reopened Browser from the centered launcher, moved focus away from the address and used More with the keyboard. Escape returned focus to More. Enter, Space and Down reopened the menu at Hard reload. Up opened it at Zoom, and Up again selected Appearance. I opened Appearance with Right, moved between System and Light and returned with Left. End and Home selected Clear cache and Hard reload. I left the cache and cookies intact.

In the isolated reference profile T3 listed a local server called `release28`. A separate build with the same name was running outside the profile. G3 only offers local URLs announced by the current thread’s terminals. I compared the empty “No preview yet” view separately. Remaining differences include menu tint, hover and focus timing, glyphs, and the keyboard outline. G3 keeps up to 30 closed tabs in the active thread and checkout. Its mute control covers HTML audio and video elements. I did not navigate to a website, play media, or verify in-page search, recording or annotation on a loaded page. G3 can mark a point or region on a screenshot. The full element picker, drawing tools in the page and device preset toolbar remain incomplete.

## Workflows

I enabled Workflows in Labs and opened it from the palette in T3 and G3. The additional screens included Definitions, the editor, Needs you and All runs. I saved a definition, tried to leave with unsaved changes, disabled and re-enabled the feature, and reopened the desktop to check the stored state. I ran a scheduled local workflow and a separate workflow with a step, shared counter, sleep and question. The counter went from 20 to 21 across the pause and answer. I also checked pause, resume and stop with an unavailable provider.

I ran the [decision example](../workflows.md) twice with different names. An unmatched search showed two hidden questions, and Show all restored them. I selected Hold, typed a reason and answered the first question through the CLI. The open question said Closed elsewhere. Pressing Enter there left the next question untouched. I pressed J and checked that neither the selection nor the reason had carried over. Choosing Approve with 1 and Enter showed Queue clear and one answer for this session. The CLI then listed zero open questions.

I ran the [local Codex example](../workflows.md#running-a-local-agent) in isolated Linux profiles in T3 and G3 with the same empty Git project. In each app I first omitted the model. The step paused, I restored the model and clicked Resume. The run changed to Working and then Done with the value `Ready`. I opened the completed step, selected Transcript and pressed Esc. In G3 I typed an unsent draft, left the transcript and reopened it to check that my draft survived. I also ran two more copies in each app. For the third I chose Watch live, saw Thinking, waited for the response and clicked Back to run. G3's CLI listed all three completed runs with the same value and showed two attempts for the resumed step. The project stayed clean.

I compared ten pairs covering the pause, retry, completion, step details, transcript, Escape, a fresh running step, live and finished chat, and the return to the summary. The final captures use explicit Supervised permission on the agent. Both apps hide the permissions label when it matches the project default. T3 defaults to Full access and G3 defaults to Supervised, so I used Auto-accept edits for the disposable G3 project's default to see the label. Remaining differences include focus outlines, text metrics, small offsets in the step rows, and elapsed time precision. The two runs used real clocks. The workflow API supports only some upstream operations.

## Window and inbox controls

| Pair | What the images show | Disposition |
| --- | --- | --- |
| chrome/packaged-conversation | Ready Reply sits in the same place. The age, settled count, caret and updater differ. | Age and count are session data. Updater remains distinct. |
| chrome/picker-sol | Sol choices and reasoning options align. Cyber Access Standard is absent, and an extra thread is visible. | Provider support and profile content differ. |
| chrome/welcome | The setup choices line up. The telemetry sentence differs. | G3 describes its actual data handling. |
| chrome/empty | The empty heading aligns. The two action widths differ slightly. | Button metrics remain. |
| chrome/scratch | Both show no enabled providers. The permission selections differ. | Keep the real selected permission. |
| chrome/scratch-draft | The typed draft is present in both. Full access and Supervised differ. | Preserve profile choices. |
| chrome/active-context | The private-folder conversation offers Turn into project and Filter by No project. | Reopened both opaque menus and compared command order, width and separators. The arrow rendering still differs. |
| chrome/add-project | Four project sources. The archived G3 highlighted New project and lacked backdrop blur. | Rechecked the initial unselected view, first Down and the X11 backdrop. |
| chrome/appearance-cycle | The dark appearance toast appears in both, with slightly different shadows. | Shadow difference remains. |
| chrome/attachment-files | Files is highlighted in both attachment menus. The header updater differs. | Menu highlight agrees. Updater remains. |
| chrome/attachment-folder | Folder is hovered in both. The border contrast differs slightly. | Border contrast remains. |
| chrome/attachment-menu | Both neutral popovers have Files and Folder in the same order. | No extra options observed. |
| chrome/attachment-scratch | Attachment popover opens under the scratch composer in both. Permissions differ. | Profile dependent. |
| chrome/card-options | The archived G3 detail picker has eight rows with checks on the opposite side. | Current thread detail picker has 14 rows with checks on the left. |
| chrome/change-theme | Six theme swatches are shown. G3 used flat sample dots. | Reused the light and dark theme previews from Appearance. |
| chrome/collapsed | Both collapsed layouts show the no-provider popover. G3 has an extra machine chevron. | Machine indicator differs. |
| chrome/context-copy | The Copy flyout lists Path, Thread and Thread ID in order. | Adjusted indentation and width. Copying the ID produced the selected thread’s exact ID. |
| chrome/context-settle | Follow settings and Never have the same indentation and order. | Verified that the check follows the selection in both directions. Its weight differs slightly. |
| chrome/context-snooze | The weekday flyout includes Next week, Indefinitely and Custom. | Adjusted the menu width to its labels and rechecked placement. The first two times depend on the clock. |
| chrome/controls-packaged-conversation | Same packaged header controls. Thread age, settled count and update indicator differ. | Session data and updater. |
| chrome/controls-software-conversation | Software-rendered controls align. The footer counts and refresh control differ. | Session data and updater. |
| chrome/draft-context | Draft menu has all three commands with a slight horizontal offset. | Pointer anchor varies by a few pixels. |
| chrome/draft-hover | The close target and caret differed on an unsent draft. | Restored draft row height and tested discarding and restoring the selected and unselected draft. |
| chrome/earlier-package | The older package has different footer counts and status. | Archive predates the current footer. |
| chrome/effort-keys | Keyboard effort picker shows a Low highlight in G3 and a focused search in T3. Cyber Access is absent. | Picker focus and provider capabilities differ. |
| chrome/effort-next | Both hover Medium. Additional model rows differ. | Provider catalog dependent. |
| chrome/final-conversation | The final answer differs by a period. Age and updater also differ. | Generated content, time and updater. |
| chrome/find-appearance | Light appearance toast is visible. The G3 shadow is lighter. | Shadow difference remains. |
| chrome/find-matches | Both show 1/2 with orange current match and yellow second match. Highlight boxes differ. | Text selection bounds remain. |
| chrome/find-next | 2/2 moves the selection to the second result in both. Its height differs. | Selection height remains. |
| chrome/find-none | Both show red 0/0 and disabled navigation on a miss. | No empty-result behavior difference observed. |
| chrome/find-thread | Find in thread has the same placeholder and position. | No search field discrepancy observed. |
| chrome/header-context | The header adds Find in thread and omits Filter by No project. | Rechecked the menu over the title with Settled expanded and no text showing through the menu. |
| chrome/header-draft-context | Neither draft header opens a context menu. The permission label differs. | Profile dependent. |
| chrome/header-find | The header Find entry opens at the same position. | No additional field difference observed. |
| chrome/header-project-tooltip | The project tooltip was about eight pixels too low. | Raised the anchor. |
| chrome/hover-attach | Attachment tooltip matches. Its hover background is brighter in G3. | Adjusted hover contrast. |
| chrome/hover-back | Back label and shortcut match. The hover tone differs. | Adjusted navigation hover and disabled states. |
| chrome/hover-details | Thread details and Ctrl+Shift+B match. | No missing shortcut observed. |
| chrome/hover-filter | Projects hover label is within a pixel of the reference. | Small text metric difference. |
| chrome/hover-forward | Disabled Forward still had a hover highlight in G3. | Removed disabled hover styling. |
| chrome/hover-issues | Issues label matches. G3 has a brighter hover background. | Adjusted tool hover contrast. |
| chrome/hover-mic | Microphone tooltip includes Ctrl+Shift+D in both. | No missing hint observed. |
| chrome/hover-model | Model label is in the right place. Emphasis is slightly different. | Font contrast remains. |
| chrome/hover-new | Both New thread tooltips include Ctrl+Shift+O. | No missing shortcut observed. |
| chrome/hover-panel | Panel shortcut Ctrl+Alt+B matches. The background was bright. | Adjusted tool hover contrast. |
| chrome/hover-permissions | The Supervised explanation wraps commands and file changes in both. | No missing explanation observed. |
| chrome/hover-prs | Pull requests hover glyph shape differs slightly. | Icon geometry remains. |
| chrome/hover-search | The search hover starts four pixels farther left in G3. | Adjusted horizontal inset and height. |
| chrome/hover-settings | The Settings label appears over the same footer control. | No additional label difference observed. |
| chrome/hover-sidebar | Both Sidebar hints include Ctrl+B. G3 was brighter. | Adjusted header hover. |
| chrome/hover-terminal | Terminal and Ctrl+J agree. | No missing shortcut observed. |
| chrome/hover-title | The Ready Reply tooltip sat four pixels lower. | Raised the title anchor. |
| chrome/hover-usage | Both Usage hints are visible, with about one pixel of vertical offset. | Small metric difference. |
| chrome/issues | Issues search was blue on entry and the empty state sat eleven pixels low. | Removed automatic focus and moved the empty state up. Refresh now waits for pending project responses. |
| chrome/issues-filter-assignee | The assignee search label, extra check and empty row differed. | Corrected search copy and removed spurious empty controls. |
| chrome/issues-filter-involvement | Issue involvement flyout opened on the opposite side. | Changed submenu placement. |
| chrome/issues-filter-labels | An extra Any option appeared in the empty label picker. | Removed extra option and supported multiple labels. |
| chrome/issues-filter-projects | A single project radio list replaced Show all and No project checkboxes. | Added independent project selections and persisted view state. |
| chrome/issues-filter-state | Open, Closed and All appear in the same order. | No missing state option observed. |
| chrome/issues-filters | The five issue filters agree. Project options were arranged differently. | Updated shared project filter controls. |
| chrome/issues-save | Save view close control was low and the text border gray. | Adjusted close position and focus ring. |
| chrome/issues-sort | Issue sort includes Recently updated and Newest in both. | No missing sort observed. |
| chrome/issues-views | Views offers Save current view in both. | Verified save and reopening of a local view. |
| chrome/launch-scratch | T3 displays the project heading with the name No project. G3 displays the scratch heading. | The current upstream draft view uses “What should we work on?” for scratch. The archived launch frame still differs. |
| chrome/launcher-scratch | The archived launcher showed muted Browser, Device and Side chat choices. | Reopened on a local conversation with all three available. The model label still wraps differently in the narrow composer. |
| chrome/link-request | Link pull request has a URL or number placeholder. Input fill and Cancel differ. | Adjusted dialog styling. |
| chrome/link-request-invalid | The same invalid t3 value raises an error in both. Field contrast differs. | Adjusted shared input fill. |
| chrome/link-request-number | Both report no repository for a bare number. Cancel contrast differs. | Adjusted shared dialog. |
| chrome/link-request-url | Both identify pingdotgg/t3code and 42 from the URL. Field background differs. | Adjusted shared input fill. |
| chrome/link-request-valid | Both accept the URL for 53871. G3 dialog looks lighter. | Darkened the entry. |
| chrome/link-result | The 53871 sidebar badge appears in both. Focus returns to composer in G3. | Added initial focus to linked items. |
| chrome/linked-close-hover | The close tooltip appears above different empty-state wording. | Updated linked-item copy. |
| chrome/linked-hover | Link hover lacked the T3 avatar, keyboard ring and compact ref typography. | Loaded the GitHub avatar for the linked author and added a fallback, focus and ref typography. |
| chrome/linked-items | Pull request numbers and stats match. The G3 list lacks the focused row. | Added keyboard focus and navigation. |
| chrome/linked-menu | The PR context menu was about 145 pixels left of the target with heavier text. | Anchor the ellipsis menu to its row and the right-click menu to the pointer. Use normal text weight. |
| chrome/model-permissions | Model permissions call to action has different wording. | Provider and permission text differ. |
| chrome/model-picker | Model picker omits Cyber Access. | Capability gap remains in the archived picker. |
| chrome/model-supervised | Supervised is visible in both after the change. | No missing selected label observed. |
| chrome/new-project | The archived project dialog omits a GitHub switch. | Current form conditionally exposes the switch. |
| chrome/new-thread | The previous draft is retained in both. Permission selection differs. | Keep real profile defaults. |
| chrome/palette-links | Link search omitted settings matches and allowed focus on a disabled command. | Verified the order of Guest links, Open links in, Linked environments and Open pull requests in T3 Code. Down skipped the disabled row and the final keybinding result opened Copy Link in settings. |
| chrome/palette-settle | Settle results had extra timer glyphs and insufficient group spacing. | Removed stray glyphs and adjusted section gaps. |
| chrome/palette-threads | The archived Threads destination had different text and a brighter focus ring. | Typed sett, pressed Down seven times and reached Auto-settle inactive threads. Compared with both auto-settle switches on, a seven-day delay and Keep threads with a PR off. |
| chrome/permissions | Permission selection and explanation differ. | Use the active access policy. |
| chrome/project-title | Project breadcrumb and thread name align. | No extra breadcrumb observed. |
| chrome/projects | Projects popover includes Add, All and No project. Check contrast differs. | Minor contrast difference remains. |
| chrome/pull-requests | The PR empty state sat about two pixels low. | Raised the content and distinguished the Refresh pull requests control from Refresh issues. |
| chrome/pull-requests-filter-author | Author picker had an extra check in the empty search. | Removed the stray check. |
| chrome/pull-requests-filter-checks | Checks offers All, Passing and Failing in both. | No missing check state observed. |
| chrome/pull-requests-filter-draft | The draft visibility options agree. | No missing draft option observed. |
| chrome/pull-requests-filter-involvement | Reviewing and Authored appear in both involvement lists. | No missing role observed. |
| chrome/pull-requests-filter-labels | The empty PR labels list had an extra Any row. | Removed it using the shared label picker. |
| chrome/pull-requests-filter-project | Project facet used the wrong icon. | Switched to layers and checked All projects in the single-selection menu. |
| chrome/pull-requests-filter-review | The five review choices match. | No missing review state observed. |
| chrome/pull-requests-filter-state | The four PR states agree. | No missing state observed. |
| chrome/pull-requests-filters | Eight PR filters appear in both. The project icon differed. | Corrected project icon. |
| chrome/pull-requests-hosts | Host filter has only All on both profiles. | No missing host entry observed. |
| chrome/pull-requests-save | The PR save input lacked blue focus and its close button sat low. | Corrected shared save dialog. |
| chrome/pull-requests-sort | The seven sort choices agree. | No missing choice observed. |
| chrome/pull-requests-views | PR Views exposes the same save action. | Shared view handling updated. |
| chrome/reader-conversation | Reader capture has the same reply with different age and settled count. | Profile and timing. |
| chrome/reader-software | Software reader has the same message positions and different counters. | Profile and timing. |
| chrome/rename-dialog | Rename selects the same title. The selection is less blue in G3. | Selection color remains. |
| chrome/reopen-thread | Reopened thread shows matching actions and a different time format. | Reopened Ready Reply and hovered to expose Copy, Fork and the timestamp. The live conversation was a day older. |
| chrome/reply | Generated Ready answer differs by punctuation. | Model output. |
| chrome/reply-light | Light reply card outline and message emphasis differ. | Light-mode border contrast remains. |
| chrome/reply-search | Reply palette actions align. G3 lacks the baseline edge fade and blur. | Added edge fade. Blur remains. |
| chrome/scratch-search | Scratch search omitted first-row selection. | Added initial selection. |
| chrome/search | Opening Search missed the first highlighted action. | Fixed initial and keyboard highlight. |
| chrome/search-filter | Filtered results showed an extra Ctrl+, key and smaller gaps. | Removed extra key and adjusted top inset and section gaps. |
| chrome/search-themes | Theme query had fewer hits. Swatch tone and settings glyph differed. | Reused theme previews, corrected the settings glyph and opened the secondary keybinding result. |
| chrome/settle-shortcut | Both show the settle undo notification. The permission badge differs. | Profile choice. |
| chrome/settled | Settled sidebar selection aligned. G3 retained an extra undo button. | Confirmed that Undo now expires after five seconds. |
| chrome/settled-expanded | Expansion chevron and time matched. G3 retained an extra undo control. | Reopened the shelf and checked the selected card, Undo and expiry. |
| chrome/settled-selected | One selected settled thread appears in both, with a slight row spacing difference. | Row spacing remains. |
| chrome/shortcut-details | Details shortcut focused the panel differently and shows a different chevron. | Verified the focus outline around the first handle. Icon geometry still differs. |
| chrome/shortcut-panel | The linked-items shortcut shows different empty-state copy. | Updated linked-items text. |
| chrome/shortcut-panel-new | The new-thread linked panel has different help text and hover emphasis. | Adjusted copy and linked-item hover. |
| chrome/shortcut-panel-wide | Wide linked panel uses different secondary controls and copy. | Updated copy. Auxiliary controls still differ. |
| chrome/shortcut-surface | Surface launcher has muted Browser and Device options. | Feature availability differs. |
| chrome/shortcut-surface-new | The previous launcher had been maximized. | Used Ctrl+Alt+B and Ctrl+T in Ready Reply to reopen the split launcher. Available options still depend on the build. |
| chrome/shortcut-surface-wide | Wide surface menu exposes a different enabled set. | Availability remains. |
| chrome/shortcut-usage | Usage shortcut opens consent with different telemetry wording. | Keep accurate local data disclosure. |
| chrome/sidebar-build | The archived sidebar had different counts and an extra undo control. | Reopened on AMD after a sidebar toggle. No permanent Undo control remained. |
| chrome/sidebar-hidden | Hidden sidebar leaves a machine chevron visible in G3. | Machine indicator differs. |
| chrome/sidebar-hidden-only | Hiding just the sidebar keeps the main content centered in both. | No centering discrepancy observed. |
| chrome/software-conversation | Software-rendered conversation age and settled count differ. | Session data. |
| chrome/software-sidebar | The archived software sidebar had an extra undo button and different reply punctuation. | Reopened on software Vulkan. Undo expired and the generated punctuation still differed. |
| chrome/startup-empty | Startup displayed no enabled provider in one profile and Astra Low in the other. | Restarted the isolated profile with providers disabled and verified the Open provider settings control and destination. |
| chrome/supervised | Supervised selected in both. The caret is visible in one image. | Focus timing. |
| chrome/tasks-amd | GPU tasks view has a different age, settled count and punctuation. | Session data and generated text. |
| chrome/tasks-soft | Software tasks view repeats the same age, count and answer differences. | Session data and generated text. |
| chrome/title-menu | Title menu anchors align. The G3 text looks slightly heavier. | Adjusted menu opacity. Text metrics remain. |
| chrome/title-rename | Title selection is a different blue. | Selection color remains. |
| chrome/unlink | Unlink removes the PR in both. Empty-state help differs. | Used Unlink from thread in the PR menu. The panel stayed open. I clicked blank space to clear keyboard focus before capturing it. |
| chrome/unsettled | Active thread card returns in both after unsettle. | No missing card observed. |
| chrome/usage | Both show the no-subscription message. The background differs. | Backdrop blur remains. |
| chrome/usage-current | Current Usage shows an extra period control beneath consent. | Consent layout differs. |
| chrome/welcome-ready | The older welcome screen had extra import actions and lacked the phone option. | Reopened About → Welcome page with one ready agent. Find my projects, the phone setup row and Start now align. Privacy and usage wording describe G3’s actual behavior. |
| chrome/working | Both displayed Working and Stop at different phases. | Captured the same Starting Codex phase at zero seconds with the working card and stop control. The existing sidebar history differs. |

## Custom snooze

| Pair | What the images show | Disposition |
| --- | --- | --- |
| custom/custom | Custom date dialog geometry agrees. The initial time depends on the local clock. | Entered the same 12:24 PM and compared the fields again. |
| custom/am | AM switch and 12-hour display match. Minute values differed. | Repeated with 12:24 AM in both. |
| custom/calendar | Both December calendars disable past dates and show the same selected day. | No extra enabled past date observed. |
| custom/calendar-return | Both return to December with January 2 selected in the adjoining month. | No selected-day discrepancy observed. |
| custom/close-settings | The settings close action lost the blue outline and details card. | Escape now restores the outline and details card with the matching title, host and model. Enter returned to the conversation. Reply text varies. |
| custom/decrement | Decrement changed the number but lost blue input focus in G3. | Restored numeric focus and caret after decrement. |
| custom/duration | Both show 2 Hours. Labels are lighter in G3. | Adjusted label and tab weights. |
| custom/edit-options | Both show the five preset rows with 12:27 PM and 2:27 PM first. | Rechecked the scroll position and saw the preset values advance while idle. The permission label differs by profile. This capture lacks the layers icon next to Resume after usage limits. |
| custom/hour | 01:24 and 01:37 appeared in otherwise matching AM controls. | Repeated with 01:24 AM in both. |
| custom/increment | Increment lost the focused numeric outline in G3. | Restored numeric focus and caret after increment. |
| custom/invalid-date | Both reject a past day with a red future-date message. | No validation text difference observed. |
| custom/invalid-duration | Both show the positive duration error. | No validation text difference observed. |
| custom/jan2 | January 2 and PM are selected in both. | No date selection discrepancy observed. |
| custom/menu | With no dedicated folder, both menus omit Turn into project. | Rechecked the same folder state in both profiles. The controls and separators align. |
| custom/minutes | The Minutes choice retains 2 in both. | No duration value difference observed. |
| custom/next-month | Both show January 2027 as a six-week grid. | No missing date observed. |
| custom/snooze | The Sunday flyout has five presets followed by Custom. | Reopened at 11:23 AM. Both show 12:23 PM and 2:23 PM. Verified the adjusted width and row positions. |
| custom/start | Previous conversation and provider differed. | Reopened Pale Yellow with the matching model. Buttercream and Primrose are different live replies. |
| custom/time | The time popover had three columns and AM/PM but opened one pixel left and two pixels down. | Adjusted its anchor, border and selected-cell fill. Compared 12:24 PM side by side. |
| custom/today | The 01 hour segment is selected after Today in both. | No field selection discrepancy observed. |
| custom/units | Minutes, Hours and Days are listed with Hours selected. | No missing unit observed. |
| custom/zero | Zero remains focused before submission in both. | No premature error observed. |

## Reopening the panel launcher

I opened the browser profile list, switched between Terminal, Pull request, Linked items and Side chat, and checked the disabled entries and keyboard hints. At a compact width the Default and Incognito list first started 53 pixels below the reference. After anchoring the menu to the measured control, both lists started at x = 245, y = 241 and measured 160 × 74. See `CheckSurfacePhone223`, `CheckSurfacePhone224`, `CheckSurfaceShort224`, `CheckSurfaceWheel225` and `CheckSurfaceWheelAgain225`.

T3 opened Set up devices on the first click. G3 used to create a tab immediately. I checked the setup dialog, the narrow sheet, the step labels, Tab, Shift+Tab, Escape, Cancel and Close. I resized with the form open, then reopened it at the small size. Compare `CheckSurfaceDevice224`, `CheckSurfaceDeviceDesktop227`, `CheckSurfaceDeviceTinyFreshBack227` and `CheckSurfaceDeviceCompact228`. The first step now opens before tab creation. The native dialog keeps focus on resize. I did not enable a hub, install a service or verify either later step.

In the narrow Add menu, hovering the pull request entry previously pointed at the wrong row. I reopened the launcher, checked scrolling to the last item, and pressed M. From the launcher this opened device setup. After closing it and focusing the composer, typing m inserted a letter. I erased it without sending. See `CheckSurfaceAddPhonePR229`, `CheckSurfaceAddPhoneMinLast229`, `CheckSurfaceLetterM230`, `CheckSurfacePhoneX230` and `CheckSurfaceComposerM230`. Text edges, scrollbar padding, focus and the transition still differ.

## Launcher focus and browser profiles

From a focused launcher control I pressed M, then Escape. In build 237 focus returned to the wrong place. With the change I checked Linked items, the Device button, the Add menu and keyboard navigation after closing setup. See `CheckRepeatPrevRestore237`, `CheckRepeatLinkedBack238`, `CheckRepeatLinkedNext238`, `CheckRepeatAddDownDismiss238`, `CheckRepeatTwoMenu239`, `CheckRepeatMenuReturn239`, `CheckRepeatMenuOpenSetup239` and `CheckRepeatChevronAdvance239`. I stopped at step one of device setup. The blur, outline and tooltip timing still differ.

At the end of the tabs I followed focus to Search and the open file, then to the diff picker and Refresh. See `CheckRepeatLeftDiff240`, `CheckRepeatLeftDiffNext240`, `CheckRepeatRightFiles240` and `CheckRepeatRightFilesNext240`. Up in Add selected Device on the unsent draft and Side chat in the settled thread. One fast sequence opened different menus. I returned to the same thread and repeated the steps separately. See `CheckRepeatDraftUp240`, `CheckRepeatFilesUp240`, `CheckRepeatEnabledUp240`, `CheckRepeatDiffPopup240`, `CheckRepeatDiffPopupClose240`, `CheckRepeatDiffPopupUp240`, `CheckRepeatRestoreDiff240` and `CheckRepeatToSettled240`.

With browser profiles open, Left and Right moved the launcher underneath the list. G3 previously left Browser highlighted after returning with Left. Compare `CheckRepeatKeyProfileRight240`, `CheckRepeatProfRight241` and `CheckRepeatArrowAfterDismiss241` with `CheckRepeatNewProfileHit242`, `CheckRepeatNewProfileBack242` and `CheckRepeatNewArrow242`. Shift+Tab returned to the trigger and Tab reached Terminal in `CheckRepeatNewShiftTab242` and `CheckRepeatNewTab242`. After closing the panel with Ctrl+Alt+B from the profile list, Tab sometimes went to the composer in G3 and the toggle in T3. See `CheckRepeatInputTabClose242`. Starting from the composer gave the same result in both in `CheckRepeatFocusHotBefore242` and `CheckRepeatComposerAddBefore242`.

## Following focus out of the launcher

In build 244 I found that Ctrl+Alt+B closed the panel while a profile list or the Add menu was still open. The original kept the menu open. Compare `CheckRepeatProfileClosedAgain244`, `CheckRepeatAddToggle244`, `CheckRepeatProfileToggleAfter246`, `CheckRepeatProfileMaxAfter246` and `CheckRepeatKeepProfile249`. The native guard now covers panel close, toggle, maximize and the terminal drawer when a floating panel menu is open.

I tried Tab, Shift+Tab and Escape separately. Tab from profiles focused Terminal. Closing the panel from there restored the composer instead of the panel toggle. Escape and Shift+Tab had the right return target already. Compare `CheckRepeatCleanTabHide246`, `CheckRepeatCleanTabHide247`, `CheckRepeatCleanShiftHideTab246` and `CheckRepeatProfilesEscapeHideTab246`. The next Tab revealed a second problem. G3 skipped the breadcrumb and focused the large project heading. I followed the order forward and backward and adjusted the outline to the height of the project icon. See `CheckRepeatHeadingBack247`, `CheckRepeatHeadingBack248`, `CheckRepeatHeadingBack249`, `CheckRepeatAfterProfile249`, `CheckRepeatAfterProfileHeader249` and `CheckRepeatAfterTitleOpen249`. The header hint, text and restoration of focus after restarting the app still differ.

## Sidebar cards and editing

I used the released T3 Code 0.1.15 Linux desktop and a sequence of local G3 builds. These captures use disposable copies of Cedar, Willow and Juniper. In the additional states viewer, search the names without the common prefix `fresh-tabdrag-CheckRepeat`.

### Organizing conversations

I moved between cards with the arrow keys, Home and End, then used the context key, F2 and a double-click. Focus used to jump after editing a folded section. I checked cancelling a rename on a settled conversation and returned to the header after dismissing Discard. See `DoubleAcross251`, `RealF2253`, `RealUp253`, `KMenuRestored253` and `HeaderDiscardButton253`.

I Ctrl-clicked cards, extended the selection with Shift and inspected the group menu. I cancelled the confirmation, then snoozed and woke two cards. See `RangeMenu254`, `DisabledSub254`, `MultiCustom254`, `RangeCancelDialog254` and `AfterWake254`. The confirmation retains the original list of IDs. A failure partway through a group action can leave part of it applied.

I snoozed a thread for one minute and restarted the app. The thread woke in its former section. See `Set1Min255`, `ReopenMinute255b`, `MinuteElapsed255b` and `WokeAfterRestart255b`. The Linux thread context menu now uses a separate window if a submenu would extend past the app. Compare `DesktopChild256`, `ChooseOutside256` and `EscapeExternal256`. Other menus can still be clamped inside the window.

Dragging a pinned card shows the insertion edge. I moved a card both ways, pinned another, reopened the app and checked the order. I dragged across Settle and cancelled with Escape, then repeated the action and used Undo. I also unpinned a snoozed card and restored its position. See `ReorderBeforePreview258`, `AddedPinned258`, `SwapDownDone258`, `PersistPin259`, `SettleStretch260`, `SettleEsc260`, `SettleUndo260`, `PinMiddleFixed260`, `NapRestore261` and `BulkPinsUndo261`.

### Setup, search and links

Ctrl+, from Welcome opens Settings. I returned to the first setup action, narrowed the window and expanded the phone row. Both download codes decoded to https://t3.codes/mobile. G3 provides information about T3 Connect and cannot sign in to the service. Compare `WelcomeComma261`, `WelcomeReturnFocus262`, `NewSmallDown263` and `PhoneExpandedAfter264`.

Escape in a filtered sidebar keeps the search field ready for a new query. I repeated the search with a copied thread ID, then found it in the palette. I copied a link, pasted it as a reference and used Undo and Redo. Finally I opened the link in a new process and verified that Willow opened. See `TypeAgain266`, `FoundId267`, `FindPalette267`, `CopyPaste269`, `LinkUndo269`, `LinkRedo269`, `CopyFilter270b`, `CopyBack270b` and `ReopenByLink271`. Tied search results can differ by visit history. With a file open, G3 offers Copy file path in the palette where the installed T3 version sometimes omits it.

### Using a context menu with Thread details open

In `DSelected271` only T3 offered Cut and Copy when I selected “Oak leaves” and right-clicked the app name. In `DTitleSelection273` G3 displayed the menu but lost the selection. I moved the handler to the mouse press before focus changes. Both private clipboards contained “Oak leaves” in `DTitleCopy274`. Right-clicking empty space instead offers Select All for page labels. In `DLabelsEmpty275` I inspected the copied text. The native selection omits hidden metadata, some controls and the contents of editable fields. The focus ring after a search and the behavior of Paste from the title also differ. In `DTitlePaste276` Paste restored the draft only in G3.

I compared right-clicking in the draft twice, first with Thread details open, then closed. In `DDirectDetails275` only T3 opened the menu. In `DDirectWithout275` both did. The card now takes focus only within its bounds. I repeated the interaction in `DWithDetails276` and both apps displayed all four actions with the draft still selected. In `DCheckThread275` I checked that the thread card still opened its own menu.

Opening Thread details with Ctrl+Shift+B used to skip a keyboard stop in a new draft. Compare `DetailsCedarOn276` and `CedarFirst276` with `FirstCedar277`, `FirstTab277`, `SecondTab277`, `ThirdTab277` and `RestoreThirdTab277`. Both apps reached the checkout, the drag handle and Open in Files. Reopening restored Open in Files. Space on the next arrow opened Choose editor. After two Escapes the toggle showed a hint only on G3 in `LeaveEditorMenu277`.

### From General to a new local project

I opened Navigation entries in General, then Threads and the model popup. With the popup open I clicked Environments once, opened Add environment and chose SSH. See `FinalNavigation277`, `FinalModel277`, `FinalMap277`, `FinalRemoteLink277` and `FinalSSH277`. No new connection was made.

I searched for Add project, opened Local folder, browsed Projects and added the empty North Woods folder. T3 still showed the picker in the first capture. Both displayed the new draft after it settled. Compare `FinalFolderHome277`, `FinalFolderProjects277`, `FinalFolderAdd277`, `FinalProjectAfter277` and `FinalFolderMenu277`. I typed “Pine cone”, switched to Cedar, returned, cleared it and typed “oak”. Both apps kept the previous card title during editing. Clearing the draft and leaving the thread removed its card in both. See `DraftLeave277`, `DraftBack277`, `DraftErase277`, `DraftWrite277` and `DraftClearedLeave277`. I sent no prompts in this pass. The captured access levels are the actual settings on those profiles.

## Palette thread actions and shortcuts

I used the T3 Code 0.1.15 desktop as the reference for Ctrl+Shift+C. In this release the command prefers a pull request and then the thread, even with a file open. The later upstream checkout differs. The Settings name is Pull Request: Copy Link or Thread. In G3 the copied link for a saved conversation uses the local `g3code://threads/` route. A blank draft has no Copy submenu. With `alpine` typed into a draft, both apps copied `https://app.t3.codes/new?prompt=alpine`. I read the clipboard and cleared the draft without sending it. See the `fresh-check11-north-*` captures.

I compared the thread commands in the palette with the title menu, including Copy, Pin, Settle, Snooze, Auto-settle behavior, Move, Archive and Delete. The palette now shares the actions and checks that determine whether they can run. I inspected the choices without deleting the example conversations. I opened Snooze, selected Custom using End and cancelled. I searched for “thread id”, entered “thred” in Copy, and searched for “snooze” while still inside Copy. Backspace returned through both menus and restored the earlier search terms. See the `fresh-check11-pact-*` captures. The Back control, menu shadows and shortcut lettering differ in some captures.

I switched between three conversations in quick succession. The recent list now uses the latest opening time, even when repeated visits are close enough to count as a single visit for search ranking. In `fresh-check11-recents-order296` both desktops showed One more color, What is cedar?, Name a tree and A short note in that order. Visit histories and activity still differ in the two profiles, including the results of a filtered search for “color”.
