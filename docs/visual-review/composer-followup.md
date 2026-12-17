# Composer, local files and the project picker

I compared the official Linux T3 Code 0.1.15 desktop with successive G3 builds. Both used disposable profiles and a local model catalog. The 330 pairs beginning with `fresh-check13` and the 75 beginning with `fresh-check14` are in the additional states viewer. Search by the shorter names below. A suffix is the G3 build used for a step. Some captures show intermediate failures, resizing or only one app returning from a restart.

## Composer

| Interaction | What changed | Captures |
| --- | --- | --- |
| Type @ and look up a thread, project, model or file | The Cedar thread comes before the project. Codex and Astra show seven and three model results respectively with this catalog. The selected type determines the chip and which tab opens. | `at-ced329`, `at-codex329`, `at-astra331`, `at-thread-tab329`, `project-open333` |
| Try / and $ in a draft | The menu uses the provider's skills list. The slash query /g returned eight rows and /plan returned none. I compared currency, punctuation, a second line and non-ASCII boundaries. | `slash-g331`, `slash-plan331`, `currency336`, `poundskill336`, `line2335` |
| Open a skill and copy text | View instructions can open the Markdown and source tabs. The source stays read-only. I used the native editing menu and checked clipboard contents with and without a selection. | `review-instructions338`, `review-source338`, `source-context-selection341`, `chip-repeated-copy342` |
| Scroll, dismiss and reopen the menu beside Files | The menu now stays in front of the drawer and uses narrower skill rows at 610 × 515. | `slash-hover353`, `slash-wheel353`, `drawer-compact354`, `drawer-reopen355`, `drawer-esc355` |

## Files outside the current project

I used the parent breadcrumb, opened a sibling folder and browsed its children. I opened a file, copied a mention, dragged items into the composer and used undo and redo. I switched threads and restarted the app, including a run in which I closed every panel first. The old build lost the ability to open an absolute draft chip after closing the last panel. The desktop now restores the selected local paths separately from the layout and checks their owner and canonical paths again.

The local browsing requests are available to the embedded desktop only. A WebSocket client cannot request them. A path attached to a prompt can still be shown to the agent. The explorer skips symlinks in these local listings. It limits the result to 10,000 entries. This does not grant access to another host's filesystem.

- See `parent-chip348`, `parent-juniper-preview349`, `parent-restart350b`, `drag-deep351` and `juniper-childreturn352` for the successive fixes.
- Expanding Bud/stem used to collapse the parent without loading the child. In `juniper-reveal354` I reached Stem.md and added it to chat. Compare `juniper-no-layout354b` and `juniper-no-layoutopen354b` after restarting.
- Ctrl+P could stay on Indexing because the explorer rejected a reply meant for the picker. Compare `cedar-ctrlp-open353` with `cedar-ctrlp-open354`, `cedar-ctrlp-filter354` and `cedar-ctrlp-chosen354`. In `willow-ctrlp357` and `cedar-ctrlp357` the empty list order agreed. G3 ranks by modification time, clean status and path. Upstream also considers other history, so two matching folders do not establish general ranking equivalence.

## Draft heading and navigation

I checked the project menu at 400 × 516, 760 × 516 and 1100 × 780. The new heading uses 24 or 30 px type and tighter spacing. The buttons retain their keyboard outline when the pointer moves away. Escape dismisses the tooltip. The project marker now uses the code font. The pull request button has the same arrow glyph as the command, panel and preview. See `heading-hover358`, `hover359`, `small-move359`, `small-move360`, `project-small361`, `project-end361` and `project-hover361`.

At 850 × 516, one fast series of scrolls just after closing a picker left the two apps one step apart. I reset the sidebar and inspected each step. Both moved 120 pixels for each separate wheel step. In `nav-to-env361` I filtered the Threads model list to “sol” and clicked Environments. Both opened the map in `nav-env361`. Add environment showed Remote link and SSH. In `nav-ssh361` I saw the host, username and SSH port. I pressed Escape to return to the map and Escape again to close Settings. I did not submit a connection.

Text edges, underline gaps, hover colors, focus rings, menu backgrounds and scroll fades still differ. In the captures T3 offered an app update and its project default was Full access. G3 retained its own update status and Supervised access. I did not enable broader permissions for a visual match.

## Packaged desktop

I ran the extracted build 361 Debian app beside T3. I opened the project picker, chose Add project and clicked Local folder. Before typing I saw Desktop, Documents and Projects in both apps. Typing `pro` narrowed the list to Projects. Clicking that row showed the parent entry, Cedar Canopy, Harbor Notes, Juniper, North Woods, orchard, willow-origin and Работа. Typing `wil` and pressing Tab completed the directory with a trailing slash. Escape returned to the draft. See `package-local`, `package-pro`, `package-projects` and `package-wil-tab`.

In Cedar I opened Ctrl+P and saw the same first six files. With the pointer outside the picker I saw a scrollbar only in G3. A wheel step moved the two lists different distances. T3 let me tab between the search field and the list. In G3 the keys could instead reach the desktop behind the dialog. After moving backwards with Shift+Tab, then pressing Up, Page Up and Space, G3 opened Voice settings while T3 stayed in the picker. See `package-picker-wheel`, `package-picker-tab`, `package-fp362-reverse` and `package-divergence`. I closed Settings without recording or changing a setting.

## Search and the selected file

These observations are from the installed T3 Code 0.1.15 release and successive native builds on private Linux displays. In the additional pairs, search for the suffix in the table. The full prefix is `fresh-check15-search-`. Both sides of a pair show the same window size. During navigation a failed action or a restart can leave the two windows on different screens.

| Interaction | What I saw |
| --- | --- |
| Open Ctrl+P, switch to content search and try Tab, Shift+Tab and the wheel | The keyboard now stays in the dialog. I checked both ends of the list, moving back to the input, and hovering at 400 × 516. I also compared the tooltip above and below the option buttons when the window was 550 and 551 pixels high. See `cs369-edge-narrow`, `cs369-edge-550` and `cs369-express-wheel`. |
| Type a literal, a regular expression and an incomplete expression | A plain search trims surrounding spaces. Regular expressions preserve them. An incomplete pattern still returns literal matches. I compared the case, whole word and regex switches, then typed 256 and 257 characters to check the limit. See `cs369-expression-bracket`, `cs369-space-regular`, `cs371-long-256` and `cs371-long-257`. |
| Filter paths and extensions | Both orders of `pine *.tsv` returned line 2 of Forest.tsv. Filtering to Markdown returned no match. I also tried including several extensions, excluding tests, matching a directory and using several fuzzy terms in Ctrl+P. See `cs371-front`, `cs371-tsv`, `cs372-brace`, `cs372-tests` and `cs372-parts`. |
| Navigate more than 100 results | The original and native dialogs both showed 190+ matches in 25 files for the line-start expression. Shift+Tab previously landed on README line 3 in G3. After the change, both landed on Packing.csv line 34. Three Tabs and Enter opened line 37. The source view now centers the selected line using the wrapped layout. Compare `cs370-fresh-reverse`, `cs370-fresh-activate`, `cs372-small-result` and `cs373-wheel-check`. |
| Look for a later match in a large file or a long line | Both apps showed 100+ for one file with 400 matching rows. Both showed the start of the long line without its match at byte 668. This is a per-file cap and a 512-byte preview, separate from the number of rows initially shown. See `cs373-caps` and `cs373-longline`. |
| Add an exclusion and restart the reference | T3 initially showed a cached file. After restart the original hid PorcelainLog.txt and its contents, but G3 still showed them. After restoring local exclusions, both shortcuts hid the file. See `cs374-fresh-ref-excluded`, `cs375-exclude-pass` and `cs375-filename-pass`. |
| Open an inner checkout under records/Mine | The outer checkout excluded `*.snap`. Both apps hid the outer file. G3 also hid GeodeInside.snap until I scoped the outer rules to their owning repository. Both then returned GeodeInside.snap and GeodePrivate.calcite, in order. Compare `cs375-nested-before-content`, `cs376-nested-pass` and `cs376-nested-content`. I restored Cedar's original exclude file and moved the temporary files out of the project. |

The search review ended after three GPT Loop rounds. The final reviewer identified the nested checkout problem. The after-captures above are direct checks of the fix. The reviewer has not approved that change. The host does not read parent, global or external worktree exclude files. This can produce a different list from a T3 installation using personal Git excludes. Search ranking, scrollbar positions, wrapping and focus indicators still vary.
