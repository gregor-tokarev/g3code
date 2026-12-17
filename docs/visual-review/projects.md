# Project switching

I reopened all 31 picker states on Linux and inspected them next to their T3 captures. I added Project Alpha, Nested, Novel, Child folder, Garden and two separate Example Projects to an isolated profile in that order. Both Example Projects stayed local. The live project paths differ because each app has its own scratch directory.

With the newer picker, pinning Garden kept numbered shortcuts stable, reopening put it above No project, and Ctrl+Shift+P removed the pin. After reopening, the current Example Project came first, followed by No project, Garden, the second Example Project and Child folder. Selecting Novel kept Garden third after No project. With no project selected, Garden became the first numbered shortcut. Arrow navigation through the last row now exposes the same bottom padding as T3. The scrollbar and pin glyphs still differ by a few pixels.

A later pass used the compact picker above the composer and the full picker from Ctrl+N. I selected the two separate Example Projects, opened Garden, and used Ctrl+Shift+P twice on one duplicate. The opening order stayed fixed while I changed the pin. I reopened the original project and compared both pickers again with the duplicate in second place. The compact popup now aligns with the center of the project name, its underline and first-row selection are visible, and the search caret begins after the magnifier. In the full picker I pressed Up twice, saw Nested selected above Project Alpha, then reopened it and hovered Garden. The shortcuts have wider letter spacing. Their right edge, the scrollbar and the generated badge corners still differ slightly from T3.

| Pair | Visual observation | Disposition |
| --- | --- | --- |
| projects/shortcut | The archived second Example Project had a purple badge and the scrollbar shifted right. | Both generated badges are now orange. The current project and No project appear in the same positions. |
| projects/empty | Gardenqpx gives the empty commands, projects or threads result in both. | Empty message matches. |
| projects/back-button | Back arrow returns to actions without a highlight in G3. | Verified the Back button restores the highlighted current-project action. |
| projects/backspace | Backspace returns to unselected actions in both. Bottom fade differs. | Verified Backspace returns with no selection. |
| projects/click-current | Current project led in both, with different active projects. | Repeated with the same project names and order. The first four rows agree after unpinning. |
| projects/click-selected | The composer opens with different selected names. | Keep current draft on reselection. |
| projects/current-garden | Garden first in each, badge on later duplicate differs. | Backfilled managed badges. |
| projects/down | First Down selects same row with brighter fill. | Reduce selection contrast. |
| projects/down-again | Second Down selects No project in both. | Keyboard order matches. |
| projects/draft-project | Compact draft menu sits 34 px left in G3, missing underline and initial row selection. Add project row too tall. | Centered, underlined, reduced row height and selected first item. |
| projects/enter-selected | Novel confirmed in both. Extra Current checkout in G3. | Confirmed checkout stays hidden in a non-repository. |
| projects/garden-header | Garden first, duplicate badge mismatch. | Backfilled generated badges. |
| projects/header | Example Project first. Scrollbar inset differs. | Scrollbar remains native. |
| projects/hover-palette | Garden shows a hover pin in both. | Repeated with two Example Projects ahead of Garden and the pointer on Garden. |
| projects/last | The last result touched the footer and a fade hid part of Project Alpha in G3. | After restoring the order with pin and unpin, pressed Up twice. Nested was selected, Project Alpha was visible, and No project was the first visible row. |
| projects/novel-current | Novel current, next recent after No project differed. | Verified the order after unpinning Garden. Pin changes now update project recency. |
| projects/pin | Pin changes while Garden stays in place. | Keep list stable while open. |
| projects/pin-before | Hover before pin shows pin icon. Underlay differs. | Preserve toggle behavior. |
| projects/pin-reopen | Pinned Garden moves above No project on reopen. | Ordering matches. |
| projects/query | Garden filter leaves one result with Ctrl+1 and pin. A stale scrollbar could remain. | Measured overflow after layout and checked that one result has no scrollbar. Paths still truncate at different characters. |
| projects/query-novel | Novel alone with Ctrl+1 and pin. | Filter matches. |
| projects/scratch-current | No project leads. Garden and Example Project had a different recency order. | Verified that Garden now precedes both Example Projects when switching to No project. |
| projects/scratch-query | Gard from scratch leaves Garden with Ctrl+1. | Query matches. |
| projects/scratch-selected | No project headline agrees. Permissions differ. | Show actual permission. |
| projects/search-duplicate | Example Projects have separate shortcuts. Badge colors differ. | Backfilled generated badges. |
| projects/search-scratch | Search none leaves No project. | Scratch alias matches. |
| projects/selected-query | Garden selected. Checkout control and permission differ. | Gate checkout on Git and retain permissions. |
| projects/shortcut-selected | Shortcut opens Garden. Extra checkout control and permission differ. | Gate checkout on Git and retain permissions. |
| projects/start | Example Project headline and main agree. Permission differs. | Preserve actual permission. |
| projects/unpin-key | Unpin changes icon and preserves order until reopen. | Toggle behavior matches. |
| projects/via-palette | Same leading project and scratch row via actions. Duplicate badge color and sharp backdrop differed. | Backfilled managed badges and applied the shared backdrop blur on X11. |

## Keyboard focus and duplicate project names

For this follow-up I used the Linux 0.1.15 release and G3 release builds on separate displays with 1100 × 780 windows. Both temporary profiles used the same seven local directories. Two appeared as Example Project, one inside Archive and one inside Studio. I compared the paths in the full picker to tell them apart. I reviewed 143 pairs, including 38 before the changes, intermediate builds and 24 on the last build. The list in `target/pass4/project-picker/reviewed.txt` names each pair in capture order. The full windows are under `reference/` and `native/`, with the inspected side-by-side views under `comparisons/`.

| Paired captures | What I saw in the running apps |
| --- | --- |
| `fixed-pin`, `fixed-duplicate-ctrl2`, `fixed-pinned-ctrl-n` | Pinning Archive left Studio on Ctrl+2. After I chose Studio and reopened with Ctrl+N, Studio was current and Archive was second, above No project. |
| `fixed-current-ctrl1`, `fixed-both-pinned`, `fixed-archive-ctrl2` | I pinned Studio, reselected it with Ctrl+1 and saw both pins on reopening. Ctrl+2 opened Archive. |
| `compact-down`, `fixed-click-down`, `fixed-click-up`, `fixed-unpin-reopened` | G3 previously needed two Down presses to reach Studio. One now reaches it. I removed both pins using Ctrl+Shift+P. The order held until reopening, when No project returned between the two folders. |
| `fixed-tab-list`, `fixed-tab-back`, `fixed-tab-input`, `fixed-reverse` | Tab now moves through the scrollable results, Back and search. Shift+Tab from search focuses Back. Both apps show a focus outline on the list and Back. |
| `fixed-hero-scratch`, `fixed-hero-project`, `fixed-compact-open-keyboard` | Shift+Tab from the composer reaches the option to start without a project, then the project name. Both show the shortcut and name hints. Space on the name opens the compact picker. |
| `fixed-compact-shift`, `fixed-compact-forward`, `fixed-compact-tab-out`, `fixed-compact-escape` | Shift+Tab from compact search focuses the project name with the list still open. Tab returns to search and a second Tab closes the picker on the option to start without a project. Escape returns to the project name. |
| `final-scratch-focus`, `final-scratch-open`, `final-scratch-down`, `final-scratch-up` | No project has no name tooltip and starts with no highlighted folder. Down selects the first folder, then Up wraps to Add project. |
| `hover-garden`, `hover-leave`, `hover-leave-down` | Hovering Garden displays its name above the row in both apps. Moving away clears the highlight and the next Down selects the first folder. |
| `final-scratch-list-down`, `final-scratch-back-down`, `final-back-no-selection-activate` | Down from the focused list advances to its second row. Down at Back keeps the current row. Space on Back with no row highlighted returns to Actions with no highlight. |
| `back-unselected-palette`, `back-selected-palette` | On the last build, I used Space on Back before and after highlighting a row. In both apps the first action is highlighted only in the second case. The G3 action background is lighter. |
| `post-down`, `post-pinned-full`, `post-studio-current`, `post-reopened-unpinned` | I repeated pinning Studio in the compact picker and switching to it through Ctrl+2. Its path moved to the Current row. After unpinning and using Ctrl+2 again, Archive was current and No project was second. |

The focus outlines differ in weight, the scrollbar is darker in G3, and pin glyphs and native tooltip styling still differ. The compact menu under No project sat about two pixels lower in G3. On reopening the app itself, G3 initially selected No project while the still-running T3 window remained on Archive. I aligned the drafts before comparing further. I did not check persistence across a restart of both apps, type a new query or use Enter in this pass. The isolated profiles showed different provider and permission labels. I left those settings unchanged.

## Thread cards and the Settled section

I compared T3 Code 0.1.15 and G3 on two private Linux displays at 1100 × 780. Each temporary profile had the same saved Ready Reply conversation under No project. I used the menus in each app to change the color scheme and to move that conversation between Active and Settled. I opened the snooze menu without scheduling anything. I left the providers signed out and sent no messages.

The first 36 pairs in `target/pass4/sidebar-polish/reviewed.txt` show the earlier G3 build. In `before-clock` and `before-settle`, G3 showed the conversation details on both buttons. In `before-clock-menu` and `before-active-light-next`, the Next week label was cut off before its time. In `before-header`, the Settled header had a gray hover fill and the row below it sat four pixels lower than T3. In `before-light-hover`, hovering the selected conversation turned it gray.

I inspected 58 more pairs on the first revision. The full windows are under `reference/` and `native/`, with paired views under `comparisons/`.

| Paired captures | What I saw in the running apps |
| --- | --- |
| `after-light-rest`, `after-light-hover`, `after-dark-hover` | The active card keeps its fill on hover. Both light cards have a thin outline. No project starts at the same horizontal position. Hovering the title shows the project, host and model beside it. |
| `after-light-clock`, `after-dark-settle`, `after-dark-restore` | The clock shows Snooze thread above it. The checkmark and return arrow show Settle thread and Un-settle thread on the right. |
| `after-light-next`, `after-dark-clock-menu`, `after-dark-clock-down`, `after-dark-clock-up` | The menu fits Next week and its time. Down highlights In 1 hour. Up wraps to Custom…. When the minute changed, G3 updated the first two times while T3 kept their opening values. |
| `after-light-collapsed`, `after-light-expanded`, `after-light-selected-collapse`, `after-dark-header` | Collapsing Settled hides the unselected row and keeps the selected one visible. The header is transparent on hover. A single visible row starts at y = 692 in both windows. |
| `after-dark-unsettle`, `after-new-thread`, `after-dark-unselected-title` | Un-settle moved Ready Reply back to the top and left a count of zero in Settled. Starting a new thread dimmed the old title. Hovering the old title still left it dim in G3. |
| `after-folder-hover-scratch`, `after-folder-return`, `after-search-ready`, `after-search-reuse` | Hovering No project showed the settings and pin controls. Escape returned focus to Projects. Searching for Ready and reopening it through search history returned one row in both apps. G3 kept the Projects hint after clicking Search. |

The last 17 pairs used release 153, bringing the live review to 111 pairs. In `final-dark-unselected` and `final-dark-unselected-title`, an unselected title now brightens on hover in both apps. In `final-light-hover`, `final-light-menu` and `final-light-next`, the stronger shadow below the card and menu and the light gray highlight on Next week match the reference more closely.

In `final-dark-next`, T3 kept the action buttons visible as I moved into the menu, while G3 also kept the thread highlighted. I removed the extra highlight after this build. I did not review that last edit in a running app. Escape on the clock still returned to a timestamp in G3 and showed a focus outline on the clock in T3. The small host and provider icons, tooltip edges and update indicators differ. T3 ran with a forced dark system preference. I chose explicit Light and Dark in both apps for the comparisons. The signed-out profiles had different composer and permission labels, which I left unchanged.

## Snooze keyboard navigation and Projects hover

I inspected 121 more pairs in T3 Code 0.1.15 and G3 on separate 1100 × 780 Linux windows. The signed-out profiles had a saved Ready Reply conversation. I cancelled the custom snooze and sent no messages. The captures in `target/pass4/sidebar-details/reviewed.txt` cover 31 views on release 154, 39 on the first revision, 32 on the second and 19 on the last. Each name has a full window in both `reference/` and `native/` and a paired view in `comparisons/`.

| Paired captures | What I saw in the running apps |
| --- | --- |
| `before-projects`, `first-projects`, `first-projects-away`, `first-projects-away-escape`, `first-search` | The folder button now stays highlighted while the pointer rests on it with Projects open. Moving away clears the fill. Clicking Search clears the Projects hint. |
| `before-clock-home`, `first-menu`, `first-home` | The first two snooze times stayed at 3:11 AM and 5:11 AM in both apps across the minute change. Home highlighted In 1 hour. |
| `fixed-clock-tab`, `fixed-clock-reverse`, `first-back-to-row`, `first-row-clock`, `final-focused-down`, `final-escape`, `final-focused-space` | Tab from the open menu focuses Settle. Shift+Tab moves back to the clock and then the card. Tab from the card reaches the clock. Down or Space on the clock opens the menu with the first option highlighted. Escape returns focus to the clock. |
| `before-custom-tab`, `first-duration-amount`, `first-unit-end`, `first-unit-escape`, `first-unit-edit`, `first-cancel-close` | Tab from the mode control now reaches the amount in Duration. End highlights the last unit and Escape closes the list with the original unit selected. Tab moves on to Edit snooze options. |
| `final-calendar-prev`, `final-calendar-next`, `final-calendar-active`, `final-calendar-right`, `final-date-choice`, `final-hour-up`, `final-minute-down`, `final-pm` | Tab moves through the month buttons and selected day. In both apps I moved from December 15 to 16, 2026, then changed 03:31 AM to 04:30 PM. |
| `final-submenu-right`, `fixed-submenu-right`, `fixed-submenu-down`, `fixed-submenu-left`, `fixed-context-escape` | When the pointer had already opened Snooze from the context menu, Right used to leave G3 without a highlight. Right now highlights the first option. Down moves to the second, Left returns to the parent menu and Escape closes it. |
| `fixed-inactive-open`, `fixed-inactive-next`, `fixed-outside-dismiss`, `fixed-end` | I checked the previous pass’s last hover change on a running build. Over Next week, both apps dim the unselected title and remove the card fill while keeping its controls visible. Clicking blank sidebar space dismisses the menu. I reopened Ready Reply in both apps. |

G3 still drops the unselected card highlight as soon as the menu opens. T3 keeps it until the pointer moves into the menu. In `final-custom-cancel`, with the pointer still on the clock, T3 showed Snooze thread and G3 showed the conversation details. I also saw small differences in calendar focus outlines, icon shapes, spacing and font rendering. The signed-out provider labels and setup banners differed.

## Project search and long names

I used G3 and T3 Code 0.1.15 on separate Linux displays with temporary signed-out profiles. Both had two folders named Example Project, one under Archive and one under Studio. The long project name ended in “autumn release Alpha”. These captures share the single list in `target/pass4/project-chooser-followup/reviewed.txt` with the folder review.

| Paired captures | What I saw in the running apps |
| --- | --- |
| `base-before-restart`, `first-restarted`, `first-full-projects` | I closed and restarted both apps with Garden selected. Both reopened Garden. Ctrl+N showed Garden as Current, followed by No project and the long project. |
| `base-full-right`, `base-full-escape`, `first-full-right`, `first-full-down`, `first-full-copy`, `first-full-escape` | Escape used to close the picker and leave the edit menu on screen. Now Down moves through Cut and Copy. Escape closes just the menu, leaving “alpha” selected and the matching project visible. |
| `first-full-menu`, `second-studio-menu-filled`, `second-studio-cut`, `second-studio-menu-empty` | The physical Menu key now opens the edit menu at the pointer. With “studio” selected, Cut is highlighted. After cutting, the full list returns. The Menu key highlights Paste in the empty field. |
| `second-duplicates-filter`, `second-duplicates-second`, `second-duplicates-pin`, `second-duplicates-archive`, `second-duplicates-pin-query` | Typing “example” left two rows. The second Down selected Studio and Ctrl+Shift+P kept it on Ctrl+2. Searching for Archive or Studio on its own returned that directory on Ctrl+1. |
| `base-long-compact`, `first-compact-long`, `first-compact-small`, `second-compact-open` | The compact picker grew to the width of the long project label. Its full name fits on two lines at both widths. Under the shorter Example Project label the picker stays 288 pixels wide, with a two-line preview of the long name. |
| `third-scratch-small`, `final-no-project`, `final-no-project-small`, `final-no-project-last`, `final-no-project-first` | The compact picker used to cover No project at 427 × 390. Both now leave the name visible. Up reveals Add project, and Down wraps to the first Example Project. |
| `final-no-project-alpha`, `final-no-project-long`, `final-long-small`, `final-long-end`, `final-long-edge` | I filtered to Alpha and chose the long project. I reopened the picker and used Up to reach the last row. Both apps kept the top and bottom of the popup aligned. The G3 scrollbar remained visible before I hovered the edge. |

The long name preview ends one character later in G3. The scroll fade, thumb, pin glyphs and keyboard focus outlines differ slightly. The title bar clips the long name at opposite ends. I left the provider and permission settings unchanged. The folder review gives the build and capture counts for these same 301 pairs.

## Sidebar controls and long project titles

I compared T3 Code 0.1.15 and G3 in separate Linux windows with temporary signed-out profiles. Both started with 18 sample conversations in Settled across Willow, Cedar and Notes. I renamed Willow in those profiles, restored two conversations, switched between dark and light mode and cancelled the snooze dialogs. I sent no messages and kept the provider and permission settings unchanged.

The 142 pairs in `target/pass4/sidebar-controls/reviewed.txt` include 41 on release 190, 36 on release 194 and 42 and 23 on the next two local builds. The local build hashes are in `builds.sha256`. Each name has a full window in `reference/` and `native/`. The dimension lists match across 132 pairs at 1100 × 780, two at 910 × 650, four at 720 × 616 and four at 427 × 390.

| Paired captures | What I saw in the running apps |
| --- | --- |
| `cards-settled0`, `cards-morehoverA`, `cards-finalmore3` | G3 originally listed all 18 rows. Both now start with ten and offer Show 8 more. With two conversations restored, Show 6 more brightens on hover in both. |
| `cards-returnblueA`, `cards-prevA`, `cards-nextA`, `cards-restarted2` | Restoring Café blue after Welcome back put it first despite its older message. The message ages stayed unchanged. Previous and Next followed that order. G3 kept the order after restart and opened New thread in this profile. |
| `cards-lightbottom2`, `cards-lightnext2`, `cards-gardenclear2`, `cards-gardenpage2-4` | Next stopped at Notes, the tenth visible Settled row. Opening Garden plan through search and clearing the query kept it visible below Notes and changed the count to Show 5 more. After expanding and scrolling, both showed Garden plan above Maple garden. |
| `cards-cedar2`, `cards-allprojects2`, `cards-folded2`, `cards-unfolded2`, `cards-resetpage2` | Cedar showed five settled conversations. All projects reset the page. Folding kept the selected conversation visible, and expanding restored the extra rows. Resizing through compact mode reset the page in both apps. |
| `cards-longclockA`, `cards-light2-2`, `cards-finalrow3-2`, `cards-finalrow3-3`, `cards-finaldetails3` | The project label used to run under the clock and Settle button. It now shortens before the controls. The row shows conversation details, the clock shows Snooze thread and Settle shows its own hint. |
| `cards-snooze0-2`, `cards-light2-6` through `cards-light2-8`, `cards-finalrow3-5` through `cards-finalrow3-7` | Opening the menu keeps Café blue highlighted while the pointer rests on the clock. Next week clears the card highlight without hiding its controls. Moving back to the clock restores the highlight and hint. |
| `cards-cancel0`, `cards-lightfocus2-3`, `cards-finalkey3-2` through `cards-finalkey3-7` | Escape from Custom snooze now shows Snooze thread when the pointer is on the clock. Tab moves to Settle. Two reverse tabs reach the row. Moving away hides the hint. Tab and Space reopen the menu with In 1 hour selected. |
| `cards-longsmall0`, `cards-narrow427b2`, `cards-narrow720b2`, `cards-narrow910b2`, `cards-finalproject3`, `cards-finaldraft3` | The title bar now keeps the project ending “ease Alpha” when space permits. At 427 pixels both show only part of the ending and the first letter of Welcome back. Hover shows the full project name. Clicking the project starts a draft there. |

T3 opens the title menu in a separate desktop window. I captured both displays with their menus in `cards-finalpopup3`. G3 had an extra Mark unread item for Welcome back. The project and thread labels can still differ by a character at the cut. I also saw differences in the model names, signed-out banners, icon weight and focus rings. These profiles had fewer than 25 older rows, so I only exercised a single expansion.

## Mark unread in the sidebar and title menus

I followed up on the extra menu item using five sample conversations. I captured the full desktop area occupied by each window so the separate Linux menus appear in the pictures. The 41 pairs in `target/pass4/thread-choices/reviewed.txt` are all 1100 × 780. Twelve use release 196 and twenty-nine use local build 2. The temporary profiles were offline. All messages and errors were saved examples. I sent nothing.

| Paired captures | What I saw in the running apps |
| --- | --- |
| `choices-imported0`, `choices-imported2` | The original fixture gave Name a tree no completed run in T3 and an ordinary saved assistant reply in G3. That made G3 offer Mark unread. I marked the corresponding messages as imported in the disposable G3 profile. Both apps then omitted the command while still offering Un-settle thread. |
| `choices-recheck0`, `choices-titlerecheck0`, `choices-active2-3`, `choices-title2-4` | Both apps offered Mark unread on One more color. G3 used to change the command to Mark read on the second visit. Both now keep Mark unread in the title and sidebar menus, even after using it twice. |
| `choices-active2-2`, `choices-failedhint2`, `choices-opened2` | T3 had a saved failed run. I gave the corresponding G3 sample a saved error. Both now show a red Failed label when marked unread. Hovering reveals the clock, Settle and the Error occurred detail. Opening the conversation restores its age. |
| `choices-visit2-1`, `choices-visitagain2-1`, `choices-visitagain2-2` | Marking the current conversation and clicking it again kept the unread status. Switching to Name a tree and returning with Previous cleared it. |
| `choices-keyboard2-1` through `choices-keyboard2-3`, `choices-title2-5`, `choices-title2-6` | Pressing M cycled between Mark unread and Move to project. Copy offered Path, Thread and Thread ID. Auto-settle behavior showed Follow settings checked and Never below. |
| `choices-result2`, `choices-resultagain2`, `choices-resultread2` | I restored the successful saved reply in G3 to check the green Done label. T3 still had the failed example, so this comparison shows two different outcomes. Repeating the command kept each label, and changing conversations and returning cleared both. |

The desktop menus differ in text rendering and placement near the window edge. T3 also showed the card controls immediately after Escape where G3 waited for pointer movement. The two profiles have different message ages, model labels and error text.

## Switching project from a draft

I compared the released Linux desktop with G3 at 420 and 1100 pixels wide. The names below follow `fresh-check11-` in the comparison viewer. All projects were disposable.

- In `controls-290-*` I moved between the draft tools, project name, microphone, model, permission control and window buttons. I opened and dismissed the menus. The narrow composer now puts the model, microphone and send control on one line. The account and permission settings on the two machines determine the name and badge.
- In `switch-292-fresh505` and `switch-292-fresh506` I opened the picker in separate 420-pixel windows one pixel apart in height. It opened below at 505 and above at 506. I filtered, cleared the filter, used Home and End, and resized an already open popup. The position uses the measured project label, available space, list height and current side. See `switch-292-filter`, `switch-292-empty`, `switch-292-resize485` and `switch-292-resize520`. In `short-pick-har298` both desktops showed Harbor Notes above the draft.
- In `add293-sources`, `add293-folder` and `add293-projects` I opened Add project from that picker, chose Local folder and browsed Projects, including the directory Работа. In `add293-back-source` and `add293-back-palette` I returned to the source choices and then to the command palette. In `nw11-back298`, `nw11-down298` and `nw11-clickback298` I checked both the Back arrow and Backspace. Neither left a selection. The first Down selected New thread in North Woods.
- In `compact-create298` I entered Project Acorn in New project. I cleared it and used Down twice, Enter on Add existing project, then Backspace. Both returned to the command list with nothing highlighted. See `short-create-blank298` through `short-create-add-doubleback298`. The GitHub account label and destination path depend on the profile. I did not request a new repository.

## Moving a conversation to another project

At 1100 × 780 both Move thread to project dialogs measure 512 × 576 when the choices overflow. In a shorter window the height is capped at 80% of the viewport. In `move11-short-tab296` through `move11-radio297` I used Tab to focus the scrolling region, Down to scroll, and Tab again to reach a destination. In `move11-first298`, `move11-end298`, `move11-home298` and `move11-filterb298` I repeated the check with Home and End, then used Shift+Tab to return to Search projects. Typing cedar left one result, with Move thread disabled until selecting it. I cancelled. The list outline now follows the focused region. The scrollbar fades at different times, the profiles order Cedar and Notes differently, and long private paths wrap differently.
