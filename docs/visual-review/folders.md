# Local folders and repository sources

I reopened all 35 folder states on Linux. The archived G3 images had sharp text under the palette. The newer X11 build blurs the workspace and uses the same keyboard and hover fill. The captures use different scratch homes and open projects.

I navigated Code and Nested, tried paths beginning with `./` and `../`, entered the absolute path of Child folder, and completed both a shared prefix and a single folder with Tab. I opened an existing folder, created Novel through the picker, and used the system chooser to cancel and then accept Garden. The Git URL flow reached the host-specific destination and the GitHub flow resolved the public upstream repository. I kept the destination local and did not publish a repository.

## Desktop follow-up

I ran T3 Code 0.1.15 and the rebuilt G3 desktop on Linux with the same disposable home folder at 1100 × 780, 720 × 520 and 400 × 360. I refreshed 18 of the 35 G3 captures. The table also covers earlier runs with different scratch data.

- The narrow picker now keeps the title bar clear and wraps the shortcut groups. In a folder containing 42 subfolders, Up from the input revealed the last item. Down cleared the highlight and another Down returned to the parent row. At 400 × 360, three wheel steps showed rows 10–13 in both apps. At 720 × 520, one step showed rows 03–11.
- With no prefix to complete, Tab moved through Add, Open in Files, Back and the input. Shift+Tab and Enter returned to the sources. Enter on Open in Files opened the native Linux dialog. With a matching prefix, Tab still completed the folder name.
- Typing plain text returned to command search and typing `~/` restored browsing. Before opening a project, both apps explained why `./` needs an active project. After opening Project Alpha, `./` and `../` resolved against it.
- A path through an ordinary file offered **Create & Add**. Submitting it triggered a real failure in both apps. Both kept the message visible when I typed a different path and after Escape closed the picker. I copied each error and checked that the clipboard contained only “Failed to mutate project.” Both copy icons changed to a checkmark. After dismissing the error I completed and opened Project Alpha.

## Sidebar project filter

I opened the folder button beside Search before creating a scratch draft, after starting one and with a named thread in Project Alpha. The signed-out profiles let me use the same failed provider launch in each app. This comparison covers how the sidebar treats the resulting thread. The provider failure screens differed.

- T3 offered only Add project, All projects and Project Alpha at first. Starting a draft without a project added No project to the filter. G3 now follows the same sequence. Scratch availability depends on the workspace root.
- I searched for `alpha`, `no p`, `project` and an unmatched name. Only project names remain in the filtered list. The empty result reads “No matching projects.” Clearing the search returns the selection to the current scope.
- I selected each project, toggled both with Shift+Enter and Shift-click and returned to All projects. The badges and filtered draft and thread cards changed in both apps. Pinning with Ctrl+Shift+P held the row in place until the next opening. The pinned project came first on reopening.
- I repeated the checks in the 720 × 520 and 400 × 360 drawers. Both menus aligned to the right edge with 4 px of space. At 400 px each row measured 36 px. Escape returned keyboard focus to the folder button and Enter reopened the picker.

The earlier signed-out G3 profile required GitHub setup while T3 offered GitHub. The follow-up below covers this difference. Permission defaults, text weight, icon strokes, input clipping and animation timing also varied. Resizing while a palette is open can stretch the blurred workspace behind it.

## Add project on separate Linux displays

I compared T3 Code 0.1.15 with G3 release106 and rebuilt G3 in two 1100 × 780 windows. Each used a disposable home with the same folder names. I chose Dark in T3 after onboarding to match G3. The numbered folder captures include earlier builds so the differences remain visible.

- **Folder names.** Both lists showed 📦 Box, Café, cafe Z, Garden, Nested, Paper 2, Paper 10 and Project Alpha in that order. Typing `caf` left both café names. Adding `e` narrowed the list to cafe Z, and Tab entered it. Tab after `Pa` completed the shared prefix `Paper `. Up and Enter opened Paper 10. See 125–132.
- **Git URL.** The shorthand `owner/repo` expanded to `https://github.com/owner/repo.git`. GitHub tree and blob links and a nested GitLab blob link kept the pasted title and showed the repository root underneath. Navigating into Code preserved the suggested repository name. I stopped at the destination preview. See 107–112, 134–135 and 143–146.
- **GitHub.** The installed GitHub CLI was 2.46.0. On this version a missing account name leaves sign-in status unknown. Both apps offered GitHub and showed “Your GitHub account” in New project. Submitting `owner/` showed “Repository name incomplete” and kept the text editable. I toggled private repository creation on and off with an empty name. G3 still requires a matching account to publish. I did not sign in or publish anything. See 053–062.
- **Returning to Sources.** Back from the Git URL or GitHub field left the list unselected. Down highlighted New project. Choosing Add existing project from a New project form opened through Sources highlighted New project immediately. Down then highlighted Local folder. Backspace returned to the command palette without reopening the form. See 057, 063–064 and 147–158.
- **Opening Sources for the first time.** I searched for New project in the command palette, selected it, then chose Add existing project. Both apps showed Sources with no selection. Down selected New project. I entered and left the form twice, once with the keyboard and once by clicking. Both apps returned to the first row when Sources was already in the navigation history. See 172–178.
- **Paths in command search.** I typed `~/Code/Nested/` directly into Ctrl+K. Both apps showed a folder icon and skipped the Back button. Down twice and Enter opened Child folder. Clearing the input returned to command search with no highlighted row. Entering the same path in Sources showed a Back button and clearing it returned to Sources. See 180–190.
- **Tab and search history.** After three Tabs from `~/` in command search, typing `Code/` produced `~/Code/`. With Local folder open from Sources, a fourth Tab selected the entire path. I also filtered commands to `add project` and Sources to `git ur`. Backspace from Git URL restored `git ur`, and the Back button restored `add project`. Reopening Ctrl+K after Escape started with an empty search. See 201–215.

The gallery includes 216 pairs from successive builds. I recaptured 053–064 in the fresh profiles because the earlier run only had T3 images for those steps. In 213 T3 still highlights the restored search result while G3 shows the same result without a highlight. Focus outlines and scrollbar lengths also differ.

## New project and folder controls in light mode

I opened T3 Code 0.1.15 and G3 on separate Linux displays with fresh local profiles. Both had the same Code, Documents and Downloads directories. The New project path includes each app's own temporary home. I left repository publishing off and used the Git URL field only to inspect the controls.

- In the empty form, Tab skips disabled Create and focuses Back. With `Quiet Garden 2026` in the name field, both apps showed `quiet-garden-2026` in the destination. Tab focused Create with its shortcut above the button, then Back, then the selected name. See `new-name-tab`, `fixed-new-create`, `fixed-new-back` and `fixed-new-select`.
- Hovering over the destination preview used to move G3's highlight to that row and change Toggle to Create. The preview is now separate from the clickable options. I moved the pointer from the GitHub option to the preview and both apps kept the option highlighted. Compare `new-hover-return-preview` and `fixed-new-preview`.
- At 400 × 360, a longer name wrapped the proposed repository name onto a second line in T3. G3 used to truncate it and clip Add existing project under the footer. Both apps now wrap it and keep the name and path above the scrolling list. See `new-narrow-add` and `fixed-narrow-existing`.
- The Git URL form showed an enabled Continue after I typed `owner/sample`. Tab displayed the shortcut below the button at 400 × 360. The disabled action no longer shows a hover label. See `fixed-narrow-git-value` and `fixed-narrow-git-focus`.
- At 400 × 360, Tab moved from the name to Create, the scrolling options, Back and the name again. Down while the options had focus changed their highlight. Returning to the name restored its earlier Add existing project selection. See `review-options-existing` through `review-options-name`.
- Up at the top of Sources now reveals the whole last row. In `~/Code/`, Up revealed sample-old and Down cleared the selection. Tab reached Add, the scrolling folder list and Open in Files. Shift+Tab returned to the list. See `sources-narrow-up`, `review-sources-end` and `final-local-code` through `final-local-files-reverse`.
- I repeated the search from pair 213 with `add project` in Ctrl+K. Returning from Sources with no selected row restored the search with no highlight. Selecting New project before going back highlighted Add project in both apps. Down then highlighted Add project starts in. Compare `review-command-back-highlight` with `final-back-empty`, `final-back-highlight` and `final-back-down`.
- Returning to Sources from Local folder or New project follows the same rule. Back with an active row highlights New project and Down moves to Local folder. Back with no active row leaves Sources unselected. I used the mouse in Local folder and Shift+Tab then Space in New project. See `final-new-back-active`, `final-new-back-next`, `last-local-back`, `last-local-next`, `last-local-empty-back` and `last-new-back`.

This follow-up covers 170 manually reviewed pairs from the initial run and four rebuilds. The capture names and builds are in `target/pass4/folder-followup/manifest.tsv`. I left both profiles without a project and did not submit either form. G3's text selection is shorter and lighter blue. Text weight, shadow, input clipping and tooltip timing still vary. The light command palette uses a white selection in G3 and pale gray in T3. The folder and project lists show pale gray in both.

## Palette keyboard focus and project input widths

I repeated the light-mode comparison using a new pair of signed-out Linux profiles. Both windows opened at 1100 × 780. I shrank them to 400 × 360 with Ctrl+K open, filtered the commands and opened Add project. I left every project form unsubmitted.

- Tab used to take focus out of the dialog. In `plain-small-filtered-tab` the Toggle main sidebar hint appeared while the palette was open. In `candidate-tab`, `candidate-tab-down` and `candidate-tab-return` both apps showed a focus outline around the results, moved the highlight to Triage an issue and returned to the input. Shift+Tab then typing worked in both apps.
- The palette now has the same pale gray highlight as Sources. The scrollbar respects its top and bottom margins, including when the description of Triage an issue wraps to two lines. Compare `plain-light` with `candidate-light` and `plain-small-top` with `candidate-top`.
- With the pointer on Create, T3 showed no shortcut label at 400 or 660 ms. It had begun fading in at 750 ms. G3 used to show the label by 400 ms. The project buttons now wait 700 ms on hover and show the shortcut immediately on keyboard focus. See `plain-hover-400`, `plain-hover-660`, `plain-hover-750`, `candidate-hover-400`, `candidate-hover-settled` and `candidate-long-create`.
- Opening Ctrl+K highlights New thread without a project. Clearing a query leaves no highlight until the next Down. With `add project` in the input, Down highlighted Add project. Pressing Tab first then Down highlighted Add project starts in. See `wheel-reopen`, `wheel-reopen-down`, `second-clear`, `second-clear-down`, `second-filter-input-down` and `second-list-down`. When the results fit, Tab kept focus in the search field and I could continue typing. See `wheel-few-tab` and `wheel-no-match`.
- The dialog shadow and the Ctrl+F6 and Ctrl+Shift+F6 labels now match the reference more closely. See `second-light` and `second-last`. On Linux one wheel notch moved the commands 120 px instead of 60 px. The same gesture revealed the full GitHub repository row in Sources and Add existing project in the options. Compare `second-wheel` and `second-sources-scroll` with `wheel-notch`, `wheel-sources-notch` and `wheel-new-scroll`.
- I typed a long folder path under `~/Code/`. The last words now sit next to Create & Add at both sizes. Home revealed the start of the path and highlighted the parent. End revealed the last words beside Add and Ctrl Enter. Compare `candidate-local-long` with `second-local-narrow` and `second-local-long` through `second-local-end`. A long URL ending in `folder-picker.git` stayed visible beside Continue. See `second-git-long`.

I reviewed 134 additional pairs. The index in `target/pass4/palette-followup/manifest2.tsv` records which G3 build appears in each pair. G3 still paints selected input text with a shorter, pale blue background. Text weight, blur, hover fades and the scroll offset just after clearing a query can differ slightly. The long hyphenated name in `wheel-new-name` wraps at the same words. A long unbroken number in `second-long` takes an extra line in G3.

## Folder filtering, resizing and source search

I used the signed-out desktop profiles again, each with the same disposable folders under `~/Code/Study/` and `~/Code/Unicode/`. I opened New project, chose Add existing project, then opened Local folder. I left the project forms unsubmitted.

- Some folder names use an `e` followed by a separate accent. Others use the single letter `é`. In `browse-accent-cafe` G3 omitted Café Alpha for the query `Cafe`. Tab focused Create & Add. In `verify-cafe` both apps listed Café Beta, Caféteria, Café Alpha and Café cream in that order. Tab completed Café. Typing a space and A then pressing Tab entered Café Alpha. The shorter prefix `Ze` now opens Zébra on Tab. See `verify-cafe-tab`, `verify-cafe-alpha-tab` and `verify-ze-tab`.
- I pressed End in Study, shrank both windows from 1100 × 780 to 400 × 360 and pressed Up to reveal Unit Project. G3 used to jump to the top on the first typed letter. Both lists now keep their position as I type `p`, then `r`, press Tab to complete Project and remove it with Ctrl+Backspace. Compare `browse-filter-bottom`, `browse-filter-pr-tab` and `browse-pr-remove` with `verify-study-p` through `verify-study-pr-remove`.
- A leading dot reveals hidden directories. With `.h`, both apps showed .hidden, .hidden2, .hidden-other and .alpha. Tab completed .hidden. I typed a slash and pressed Tab to enter Subfolder. Down highlighted the parent and Tab went up a level. Up highlighted Subfolder again. I enlarged both windows and clicked Back. New project was highlighted in both. See `verify-hidden-h` through `verify-study-back`.

- Sources now searches names and aliases. With `p` only New project remains. With `repo` the first result is GitHub repository. Typing `dir` gives no matches and completing `directory` shows Local folder. Compare `browse-new-filter-p`, `browse-source-repo` and `browse-source-direct` with `finalize-p`, `finalize-repo`, `finalize-dir` and `finalize-directory`.
- In `rank-git` the order is Git URL, GitHub repository and New project. Clicking New project then Add existing project restores `git` with Git URL highlighted. The same round trip for `new` highlights New project. See `rank-git-existing` and `finalize-new-existing`. Searching for `folder` and opening Local folder took me back to the home directory. In OnlyOne, a dot revealed the sole hidden directory. Tab entered it and Back restored `folder` without a highlight. See `finalize-folder-open` through `finalize-folder-back`.
- When no source matches, the search can show command results while keeping Back. Both apps displayed actions, suggestions and settings for `theme`. With `>new`, Down selected New thread without a project and the next Down selected New project. Clearing the query restored all four sources. Compare `browse-source-theme` and `browse-source-gt-new` with `finalize-theme` and `finalize-gt-new` through `finalize-clear`.

I reviewed 136 more pairs across four G3 builds. The names and builds are in `target/pass4/folder-browse/manifest3.tsv`. Selected text still has a shorter, lighter blue background in G3. Shortcut lettering, shadow and scrollbar length can differ. In `browse-middle` resizing put the pointer over Project 2 and T3 highlighted it. G3 kept the previous keyboard selection.

## Picker text selection and scrolling on Linux

I reopened the signed-out profiles with the same temporary folders. I used T3 Code 0.1.15 on the left and G3 on the right. I kept the project name and folder path as previews.

- I selected `~/Code/Study/` in Local folder. The blue selection in T3 measured 34 px tall at 1100 × 780 and 38 px at 400 × 360. G3 used a pale 20 px band at both sizes. In `first-selected` and `first-small` both apps show the taller blue selection with white letters. Shift+Left left the last slash unselected. Ctrl+Shift+Left selected the last word of a horizontally scrolled path. See `base-select`, `base-select-small`, `first-part` and `first-long-word`.
- I pressed the scrollbar thumb, dragged it 55 px and released it. Both apps now clear the blue selection, show Mixed Case through OnlyOne and focus the list on Tab. G3 used to keep the text selected and focus Add. Compare `base-thumb-down` through `base-thumb-tab` with `first-down` through `first-release-tab`.
- In `base-track-page`, clicking the track below the thumb jumped straight to Zebra in G3. Both apps now move down one page and show alpha project, Café, folder with spaces and Mixed Case. Clicking above the thumb after a drag also moves up one page. See `first-track-page` and `first-track-above`.
- In Local folder I pressed End to select Zebra and moved the pointer outside a 400 × 360 window. Enlarging the window to 720 × 520 brought Project 2 under the pointer. Both apps now highlight Project 2. I moved the pointer inside both window sizes, pressed End again and repeated the resize. Both kept Zebra highlighted. Compare `base-point-in` with `final-point-in` and `final-keys-return`.
- In New project, 60 digits took an extra line in `first-digits`. In `final-digits` the option and scrollbar are the same height in both apps. T3 draws the long name under the checkbox. G3 ends it with an ellipsis before the checkbox. A name made of several words still wraps at the same hyphen in both apps. See `final-words`.

I reviewed 77 more pairs. The file list in `target/pass4/folder-polish/manifest4.tsv` identifies each build. Some text appears heavier in G3, long paths can clip one pixel earlier, and the thumb can lighten sooner after a drag. The selection styling applies to Linux project forms and Sources. I did not submit either form.

## Local folder cancellation, paging and Back

I compared T3 Code 0.1.15 with G3 on two isolated Linux displays. The first pair of signed-out profiles had matching disposable folders. I added Greenhouse and its subfolder Plot11. I used a second pair of empty profiles to check how focus returns before a project is added. I sent no messages and did not clone or publish a repository.

I inspected 294 pairs at 1100 × 780, 720 × 520 and 427 × 390. Each name in `target/pass4/folder-recheck/reviewed.txt` has images under `reference/`, `native/` and `comparisons/`. The 118 `base` pairs use the previous sidebar build. The 60 `first` pairs use build1, the 40 `second` and 15 `empty` pairs use build2, and the 61 `final` pairs use build3.

| Paired captures | What I saw in the running apps |
| --- | --- |
| `base-select-cancel`, `base-select-enter`, `first-sibling-appear`, `first-escape-chooser`, `first-chooser-enter` | I cancelled the system chooser, then pressed Enter. G3 used to add Plot11 while T3 stayed in Local folder. I then opened Plot11 in T3 to align the profiles. With the fix, both apps kept the picker open on the unsubmitted sibling path `../Plot2/`. |
| `first-chooser-reverse`, `first-chooser-back`, `first-chooser-input`, `first-sibling-tab` | After cancellation, Shift+Tab reaches Open in Files. Tab reaches Back and a further Tab selects the whole path. The selection in dark mode now has the same deep blue background in both apps. |
| `base-green-search`, `first-projects`, `first-home`, `first-recent` | Both command palettes found the previously added folders by name. Local folder continued to open at home. The Linux chooser’s Recent list was empty in both temporary profiles. |
| `base-common-tab`, `base-nest-tab`, `first-hidden`, `first-hidden-tab`, `first-hidden-open` | Tab completed `gre` to `Green`. Typing h then pressing Tab entered Greenhouse. In Code, `.ga` showed .Garden and .glass. Tab entered .Garden and Up then Tab entered Plans. |
| `final-no-project-relative`, `final-no-project-parent`, `first-small-backslash`, `first-small-parent-tab`, `first-double-tab` | Both apps now explain that `.\` and `..\` require an active project. With a project, Tab on the parent of `.\Seeds\` returned to `.\`. I did not submit a backslash path. Completing an absolute path beginning with two slashes left a single slash in both apps. |
| `base-page-list`, `first-branches-page`, `first-branches-repeat`, `first-branches-prev`, `first-branches-shift`, `first-branches-space` | Page Down used to leave the focused G3 list at the top. After the change both apps showed Branch-07 through Branch-15, then Branch-14 through Branch-23. Page Up returned to the previous rows. Shift+Space and Space also paged the list without changing the selection. |
| `first-mid-page`, `first-small-next`, `first-small-up`, `second-list-up`, `final-wide-end`, `final-wide-start` | At the smaller widths, paging exposed the same rows. At 427 × 390 the footer grew when the highlight wrapped to Log. The first revision clipped that last row. Both apps now show it fully. In the final 1100 × 780 run, End revealed Branch-38 immediately and Home revealed the parent. |
| `second-click-back`, `final-back`, `final-back-down`, `final-key-back`, `final-filter-back` | Clicking Code or opening the highlighted Code row with Tab then clicking Back highlights New project. Down advances to Local folder. Editing the path before going back clears the highlight in both apps. |
| `empty-shrink-reopen`, `final-local-escape`, `final-local-reopen`, `final-drawer-escape`, `final-drawer-enter` | I opened Add project from the sidebar, entered Local folder and shrank both windows until the sidebar disappeared. After Back and Escape the center Add project button now receives focus. Enter reopens Sources. I repeated this from the narrow sidebar drawer. |

In `final-escape` T3 focused the sidebar toggle after resizing directly in Sources. In `final-origin-escape` the same gesture focused the center Add project button. G3 consistently used that button once the sidebar was gone. At 427 × 390, after completing the shared prefix in `final-end-add`, T3 showed the start of the path and G3 showed the end. Focus outlines, hover timing, setup text and permission labels still differed.

## Pair review

| Pair | Visual observation | Disposition |
| --- | --- | --- |
| folders/local-root | Same parent, Garden, Nested, Project Alpha and Greek name in order. Add shortcut has a brighter fill. | Shared palette treatment. |
| folders/back-button | Same four sources and Back footer, slightly heavier G3 descriptions. | Adjust palette weight. |
| folders/backspace | Both show the parent and Project Alpha after the final slash is removed. | Preserve exact-name matching. |
| folders/code | Folder rows and Add and Enter placement agree. Insertion caret differs. | Caret blinks independently. |
| folders/code-chooser | Both Linux choosers measured 1124 × 822 and showed the same four subfolders, controls and columns. | Verified keyboard activation, Open and Cancel. Home names and timestamps depend on the scratch folders. |
| folders/common-prefix | Both show Sample One and Sample Two with Create & Add. G3 shows the workspace behind the modal more clearly. | Shared backdrop. |
| folders/down | Code is highlighted, and Add switches to Ctrl Enter in both. G3 highlight looks lighter. | Reduce dark row fill. |
| folders/enter | Both enter Code and restore the ordinary Enter action. | Same list navigation. |
| folders/git-back | An earlier T3 capture showed New project highlighted on return. | Repeated from an empty field and from the clone preview. Both returned to Sources and the first Down selected New project. |
| folders/git-destination | Same clone destination and three parent folders. G3 repository subtitle appears brighter. | Reduce subtitle contrast. |
| folders/git-host | Both use Code/github.com/example/sample and a single parent row. | Preserve host nesting. |
| folders/git-into | Same URL above the rows under Code. Body weight differs. | Shared type treatment. |
| folders/git-url | Same empty Git instruction and dim Continue action. T3 blurs the underlying project buttons. | Shared backdrop. |
| folders/github-found | Same GitHub mark, repository, four folders and clone action. | Preserve detected URL and destination. |
| folders/hover-code | Hover selects first directory and shows Ctrl Enter. G3 highlight is lighter. | Use same row fill as keyboard. |
| folders/local-added | Both start in home with Code, Documents and Downloads after a project was added. | Repeated with Project Alpha active. |
| folders/local-folder | Three folders and Open in Files in both. G3 shortcut keycaps look slightly bolder. | Shared footer. |
| folders/nested | Both show parent and Child folder over a blurred workspace. | Repeated with Project Alpha active. |
| folders/nonexistent | The missing Novel path has only the parent and Create & Add in both. | Preserve create behavior. |
| folders/opened-absolute | G3 shows Current checkout for Child folder while T3 has no checkout label. | Current source gates it on Git status or a planned worktree. |
| folders/parent | Both return to the three home folders. Caret and footer contrast differ. | Shared folder styles. |
| folders/picker-accepted | Same Garden heading. G3 had an extra Current checkout control. | Accepted Garden from the system chooser and checked that the Git control stays hidden in a plain folder. |
| folders/prefix-complete | Both end in Sample One with only the parent row. | Keep Tab completion. |
| folders/query | Both filter pro to Project Alpha and offer Create & Add for the partial path. | Keep fuzzy matching. |
| folders/relative-project | Both show an empty Directories group for ./ and Add. | No extra empty-state copy. |
| folders/relative-up | Both show four siblings for ../ with no synthetic parent. | Preserve relative navigation. |
| folders/replace-home | Both highlight Child folder and switch to Ctrl Enter. Highlight color differs. | Use keyboard row fill. |
| folders/reselect | Both show Failed to add project and Failed to mutate project over the Pr query. | Reproduced the error through a regular file and retyped the path. Both offered Project Alpha again. |
| folders/selected | T3 opened the workspace while the archived G3 picker still had a disabled Add action. | Opened Project Alpha from an empty profile. Current checkout and master are present. The profiles have different permission defaults. |
| folders/sources | The unavailable GitHub row is dimmed, with a separate Setup Required action. | Mouse and keyboard skipped the disabled action. Clicking the badge opened Source control & issues. Searching for directory found Local folder. |
| folders/sources-added | Both show all four sources enabled. Text behind the bottom edge differs. | Shared backdrop. |
| folders/sources-back | T3 list fades near the footer. Scroll position, shortcuts and header differ slightly. | Repeated Backspace before creating any draft. Both start with New thread without a project. The fade remains approximate. |
| folders/sources-palette | All four options, back button and footer are present. Icon rendering differs. | Shared palette icons. |
| folders/tab-complete | Tab reaches Project Alpha/ with parent only. G3 action fill is brighter. | Shared action style. |
| folders/typed-absolute | Both keep the leaf visible and show Child folder. Left edge clips at different points. | The test paths have different lengths. |

## Editing local paths and project fields

I opened G3 and T3 Code 0.1.15 on private Linux displays at 1100 × 780 and 427 × 390. I used separate temporary home folders and copied only text from those windows. I added disposable local folders. I left the example Git URL unsubmitted, did not publish a repository and sent no messages.

| Paired captures | What I saw in the running apps |
| --- | --- |
| `base-new-down`, `base-new-escape`, `second-new-right`, `second-new-down`, `second-new-esc` | In New project, Down used to highlight an option behind the edit menu, then Escape closed the form and left the edit menu behind. In both apps Down now highlights Paste and Escape leaves the form open. |
| `second-source-down`, `second-source-esc`, `second-new-menu`, `second-new-copy`, `second-git-right`, `second-git-esc` | I opened the edit menu in Sources, selected a name in New project and copied it from the edit menu, then opened and dismissed the menu on a selected Git URL. Each field kept its selection when I dismissed the menu. |
| `base-small-add`, `third-branch-prefix`, `third-branch-away`, `third-branch-back` | At 427 × 390, Tab completed B to the common prefix Branch-. Another Tab focused Create & Add. Both fields now show the beginning of the path. Returning with Shift+Tab selects the whole path even when I started from Ctrl+K. |
| `third-unique-end`, `third-unique-away`, `third-unique-back` | Completing a single directory still reveals the trailing slash for further typing. Moving to Add returns to the start. Shift+Tab selects the text. |
| `second-clip-leaf`, `second-clip-insert`, `third-clip-append`, `third-clip-insert`, `third-clip-undo`, `third-relative-end` | Ctrl+V had been discarding the existing text when the caret was inside a path. Both apps now insert at the caret and let Ctrl+Z undo that edit. A relative path pasted after `~/Code/` stays relative to that directory. |
| `first-files-right`, `first-files-esc`, `first-contents-paste`, `first-command-esc` | I also checked the shared search box in file search, content search and the command palette. Paste entered “alpha” in content search. Escape left each search open after dismissing its menu. |
| `second-clip-command`, `final-command-paste`, `final-command-undo`, `final-folder-paste`, `final-folder-undo` | Pasting a quoted path in the empty command palette or after a folder name opens the directory without the quotes. Ctrl+Z leaves the new path in place in both apps. |
| `second-clip-paste-end`, `final-right-paste`, `final-right-undo`, `final-key-end-paste`, `final-key-insert`, `final-key-undo` | After the last slash of `~/Code/Archive/`, both right-click Paste and Ctrl+V replaced the field with `~/Code/Studio/`. Moving the caret back three characters before Ctrl+V inserted the same text there instead. Ctrl+Z restored Archive. |
| `final-key-open`, `final-key-next`, `final-key-esc` | The Menu key highlighted Cut on the selected path, Down moved to Copy and Escape preserved the selection. |

In `final-right-paste`, the pointer ended above the parent row. T3 highlighted it immediately and showed Ctrl Enter. G3 kept the Enter label until I moved the pointer. I did not submit that path. The context menu text and focus outlines still differ slightly.

The folder and project sections share 301 pairs under `target/pass4/project-chooser-followup/`. The names in `reviewed.txt` identify the full windows under `reference/` and `native/` and the inspected pairs under `comparisons/`. The 58 `base` pairs use the initial build, 74 `first` use build1, 78 `second` use build2, 49 `third` use build3 and 42 `final` use build4b. For edit menus I captured the window area from the display so T3’s separate popup appears in the images.

## Adding a local folder from the command palette

I opened Add project and Local folder from Ctrl+K with home folders created in two disposable profiles. Both windows showed Desktop, Documents and Projects. In Projects I checked the parent entry, four Latin names and Работа. Typing `ha` matched Harbor Notes and orchard. The action changed to Create & Add. Down highlighted the parent and changed the action to Add with Ctrl+Enter. Backspace twice restored the full list. Clicking Harbor Notes entered the folder. Clicking Add opened a draft headed “What should we build in Harbor Notes?” with Initialize Git in Thread details. The original was still loading in the first capture after clicking Add. I waited for both windows to settle. Compare `LocalProject{Projects,Filter,Key,Back,Harbor,Added,Settled}195`.

I also resized a Cedar draft beside Files. The heading stayed on separate lines through 1318 pixels and fit on one line at 1319 pixels. At 448 pixels tall both windows showed only Cedar above the scratch shortcut. At 449 the question returned. The old port estimated name width by counting letters. It now measures the localized heading and project label. See `heroMeasure198-1318`, `heroMeasure198-1319` and the corresponding `heroShort198` captures. Font edges and glyph spacing remain different.

## Local folder text, hover and truncation

I used T3 Code 0.1.15 and G3 on isolated Linux desktops. I made two disposable home directories with matching folders, including `~/Code/Archive/`, `~/Code/Studio/` and long names with digits and spaces. Both profiles were signed out. I used text copied from these profiles, stayed inside the chooser and sent no messages.

| Paired captures | What I saw |
| --- | --- |
| `base-command-filter`, `base-command-local`, `base-command-all`, `base-command-backspace` | I typed “local” in Sources, opened Local folder and removed the selected path. Both apps returned to Sources with “local” intact. |
| `base-tall-complete`, `base-tall-word`, `base-tall-tab`, `base-tall-back`, `base-tall-back-down` | At 400 × 360, Tab completed a long folder name with the final slash visible. Ctrl+Shift+Left selected the slash. After entering BranchA with Tab, Back highlighted New project. Down reached Local folder. |
| `base-input-top`, `base-copy-menu`, `r1-top`, `r1-lower`, `r2-selected-top` | A right click near the top or bottom of a selected path used to miss the edit menu in G3. Both apps now open it and preserve the selection. I copied the path again after each G3 restart to fill its private clipboard. |
| `base-context-paste`, `base-paste-down`, `r1-paste`, `r1-paste-down`, `r2-paste`, `r2-paste-down`, `r2-type` | I pasted Studio over Archive from the edit menu. In both final runs the parent row under the pointer was highlighted as soon as the menu closed. Add showed Ctrl Enter. Down reached Alpha and typing `f` cleared the highlight. In two earlier narrow runs T3 also left the parent unselected after Paste. |
| `base-compact-esc`, `base-compact-select`, `r1-esc-closed`, `r2-esc`, `r2-select-all` | With the pointer over Paste, Escape highlights the parent row. Clicking Select All highlights Alpha under the pointer and selects the path. Both apps now agree even when the keyboard hints wrap to another line. |
| `base-code`, `r1-code`, `base-last-direct-edit`, `r1-edit-select`, `base-type-end-t`, `r2-filter`, `base-tall`, `r2-orchard` | The long names now end with the same visible letters before the ellipsis. In the wide list the final letter of the Orchard row is O with a scrollbar and r without one. At 400 × 360, the two long names now end in “punctuat…” and “Brown…” in both apps. |
| `r2-complete`, `r2-word`, `r2-branch`, `r2-tab`, `r2-back`, `r2-back-down` | I repeated completion, selection, entering BranchA and returning to Sources on the last build. The same paths and highlighted rows appeared in both apps. |

I reviewed 149 pairs in `target/pass4/folder-detail/reviewed.txt`. The 91 `base` pairs use fast201. The 23 `r1` pairs use `joint1`, a copy of the concurrent chat-links build fast1. The 35 `r2` pairs use `revision1` with the same folder changes. Each pair has matching window dimensions. I captured the desktop within each window’s bounds to include T3’s separate popup.

The expanded mouse target also makes G3’s blinking caret taller. The horizontally scrolled path can clip one pixel earlier, the context menu letters have different weight, and the two profiles differed in whether GitHub showed Setup Required. I did not submit a path or run a GitHub action.

## Returning to a project with Files open

In Cedar I expanded articles, poems and records. The folders remained expanded after changing threads and restarting both apps. G3 stores the last 100 expanded paths for up to 20 checkouts per endpoint. In Files, I opened the temporary Zoo.mmd flowchart, hid the panel, then used New thread to visit Harbor Notes and return to Cedar. G3 used to start over at the file launcher. Both now reopen the drawing with the same file selected in the tree. See `LocalProjectCedarPaths200`, `LocalProjectCedarPanel200` and `LocalProjectCedarPanel201`. A dirty editor prevents that reuse.

The Notes thread initially had a highlighted row in T3 only. T3's profile already had a parked reply. I selected the same reply in G3 and typed the same draft without sending. Leaving the thread now showed the same pencil and tint. I repeated the check with a selected reply and no text. See `LocalProject{DraftCheck,DraftText,DraftInactive,BlankReply,BlankParked}201`. The update indicator in the lower corner still differs.

## Completing and adding a nested local folder

I compared T3 Code 0.1.15 and G3 on fresh Linux displays at 1100 × 780 and 400 × 360. I created the same empty folders in two temporary home directories. I used only the local chooser, added one folder per profile and left both drafts empty. I did not enable a provider, run Git actions or send messages.

| Paired captures | What I saw |
| --- | --- |
| `base-local`, `base-orchard-tab`, `r2-local`, `r2-orchard-tab`, `r2-orchard-all` | G3’s caret had been 28 pixels tall in the wide window and 32 in the narrow one. It now measures 17 and 20 pixels respectively in both apps. In the compact window the fully selected path covers 216 × 38 pixels in each. |
| `base-hover`, `base-context-hover`, `r2-menu`, `r2-hover`, `r2-down`, `r2-upper`, `r2-lower`, `r2-lower-esc`, `joint-menu-hover`, `joint-menu-down` | In Sources and Local folder, T3 darkens the shortcut on the selected edit menu item. I hovered Copy and pressed Down to reach Paste in G3. Both shortcuts now follow the highlight. Right-clicking near either vertical edge of the field still opens the menu and Escape preserves the selection. |
| `base-prefix-tab`, `r1-br-tab`, `r2-prefix`, `r2-shared`, `r2-next`, `r2-prev`, `r2-branch` | Completing a shared prefix used to jump to the start of a long path in G3. Both apps now keep the same part visible. Tab again moves to Create & Add and shows the beginning. Shift+Tab selects the path. Completing `Br` to the existing `Branch` also keeps the end in view when the action changes to Add. |
| `r2-folder`, `r2-enter-a`, `r2-river`, `r2-delta`, `r2-delta-add`, `r2-delta-focus`, `r2-delta-oaks`, `r2-oaks-row`, `r2-oaks-path` | I completed Folder A, Branched River and Delta in sequence. I moved between the field and Add, used the arrow keys to move through the list and clicked Settled Oaks. I widened the windows and checked the full path in each before clicking Add. |
| `r2-added`, `r2-settled`, `r2-relative`, `r2-relative-tab`, `r2-relative-chooser`, `r2-relative-cycle`, `r2-relative-input`, `r2-relative-bed`, `r2-relative-up` | Both apps opened “What should we build in Settled Oaks?” I reopened the chooser through Ctrl+K and typed `../`. Both listed Reed Bed and Settled Oaks. Tab cycled through Add, Open in Files, Back and the selected path. Completing `../R` entered Reed Bed. Three parent steps from Settled Oaks listed Branch, Branched River and Branchlet. |
| `r2-chooser-hover`, `r2-oaks-row`, `joint-hover`, `joint-small-hover` | Open in Files used to brighten only the text in G3 when the pointer was over it. The rounded background now appears at both widths. I did not activate the file manager. |

The caret can sit one pixel farther right at the end of a long path. The Open in Files background differs by one gray level in the wide dark window. Text rendering, focus outlines and the blurred backdrop still differ. T3 briefly showed “Loading folders…” in `r2-long`. In the resulting drafts T3 showed Full access and G3 showed Supervised. I left those settings unchanged.

I reviewed 214 pairs listed in `target/pass4/folder-detail-more/reviewed.txt`. Each pair has matching window dimensions. The 53 `base` pairs use fast206, the 55 `r1` and 70 `r2` pairs use revision1 and revision2, the 19 `joint` pairs use shared5 from chat-links-more/fast5 and the 17 `r3` pairs use revision3. On revision3 I checked that Settled Oaks reopened and repeated the hover, long path and focus checks. See `r3-restored`, `r3-hover`, `r3-small-hover`, `r3-complete`, `r3-branch`, `r3-next` and `r3-previous`.

## Wide project chooser in build 210

I used Ctrl+K and Add project. The first view of Local folder contained Desktop, Documents and Projects in both apps. Typing Pro left Projects. I clicked Projects, hovered Harbor Notes and pressed Tab. Shift+Tab moved through Back, Open in Files, Add and the selected path. I typed `~/Projects/`, pressed Up to select Работа and used Tab to enter that folder. Shift+Tab and Space returned to Sources. See `LatestLocal210`, `LatestLocalFilter210`, `LatestProjects210`, `LatestProjectsTab210`, `LatestProjectsShift{2,3,4}210`, `LatestProjectsLast210` and `LatestProjectsOpen210`.

In New project I entered `river/rocks` and a name with spaces and trailing periods. Both previews used river-rocks and winter-birds as the folder names. With the name cleared I toggled the private repository option on and off, then used Add existing project to return to Sources. No repository was created. The project roots and GitHub account data differed in the two profiles. In `LatestNewEmpty210` and `LatestNewChecked210` the G3 checkbox had a darker background, thinner checkmark and smaller blue fill.

## Private repository option

I opened the project creation form without entering a repository name. In `LatestNewEmpty210` and `LatestNewChecked210` the private checkbox had a different fill and tick. Compare `CheckOff211`, `CheckOn211` and `CheckReset211` for both positions with the shared native checkbox. I left the form empty and did not create a repository. The accounts and starting paths differed between the profiles.

### Completing a non-ASCII directory

In build 230 I searched for Add project, clicked Local folder and saw Desktop, Documents and Projects immediately in both apps. I opened Projects, pressed Up to highlight Работа, completed it with Tab and removed the trailing slash with Backspace. I typed a case variant of North Woods and tried an absent subdirectory containing a space. The Create & Add action, parent row and filtered directory names agreed. See `CheckRepeatAddLocal230`, `CheckRepeatAddProjectsUp230`, `CheckRepeatAddComplete230`, `CheckRepeatAddGoBack230`, `CheckRepeatAddCaps230` and `CheckRepeatAddMissing230`. I did not create either path.

## From the draft heading in build 249

With the right panel hidden I tabbed to the project in the large heading, pressed Enter and used Up to reach Add project. I selected Local folder and saw Desktop, Documents and Projects on both sides. The search `or` in the home directory yielded no folders. I cleared the query, entered Projects and compared all six names and their order, including Работа. Typing `or` there gave orchard, North Woods and Harbor Notes. The second Down selected orchard. Enter opened it and Escape closed the dialog. See `CheckRepeatProjectAddRow249`, `CheckRepeatProjectAddOpen249`, `CheckRepeatLocalFolderAgain249`, `CheckRepeatLocalFilterAgain249`, `CheckRepeatInProjectsAgain249`, `CheckRepeatProjectQueryAgain249`, `CheckRepeatChooseOrchardAgain249` and `CheckRepeatSelectOrchardDirectory249`. Text edges, blur and the highlighted project fill differ. I did not create another folder.

## Explorer navigation and mixed mouse and keyboard selection

I used fresh Linux displays and two temporary Larch directories. I put the same folder chains, an empty directory, long names, plain text files and 30 numbered reports in both. I opened Files in T3 Code 0.1.15 and G3 without enabling a provider. I left menu actions that launch other programs, download files or add material to chat untouched.

| Paired captures | What I saw |
| --- | --- |
| `base-tree-tab`, `base-right`, `base-right-child`, `base-right-leaf`, `base-empty`, `base-empty-again` | From the search box two Tabs focused Archives. Right displayed Archives / 2025 as one row, Right again reached Index.txt and another Right moved to Articles. Opening the empty Documents folder with Right and pressing it again moved to guides in both apps. |
| `base-file-menu-hover`, `base-file-menu-next`, `r2-file-menu-hover`, `r2-file-menu-next`, `r2-file-menu-move`, `r2-file-menu-away-down` | In Aspen.txt's menu, hovering Download then pressing Down used to highlight both Download and Open in G3. Both apps now highlight only Copy path. Home followed by moving to Copy mention also leaves one highlighted action. After moving outside, Down starts at Open. |
| `base-forest-control`, `base-forest-after`, `r2-forest-control`, `r2-forest-after`, `r2-forest-shift`, `r2-forest-open`, `r2-forest-normal` | I selected Forest.txt then Ctrl-clicked Grove.txt. Loading the second preview used to move focus to the editor in G3. Both apps now outline Grove.txt and let Up move to Forest.txt while keeping both selected. A Shift-click on Aspen.txt selected the range through Grove.txt. Enter opened Forest.txt and Down moved the editor caret to line 2. |
| `r2-wide-control`, `r2-wide-nav`, `r2-wide-extend`, `r2-wide-retreat` | Ctrl+Space added Aspen.txt. The next arrow moved to Published. Shift+Down and Shift+Up extended the group to Grove.txt and moved the outline back to Forest.txt. |
| `base-thin-gutter-menu`, `base-thin-bottom-menu`, `r2-thin-menu-retry`, `r2-thin-menu-down`, `r2-thin-bottom-menu` | A right click used to put the G3 menu 52 pixels below the pointer in the 692 × 478 sheet. Clicking Archives now starts its menu at the same height in both windows. G3 opens the menu upward near the bottom to keep every action inside the sheet. T3 can extend its popup beyond the window. |
| `base-thin-1`, `base-medium-page`, `base-wide-page`, `r2-thin-one`, `r2-thin-back`, `r2-medium-page`, `r2-medium-prior`, `r2-wide-page` | Page Down and Page Up used to leave G3 in place. With Reports expanded, both apps now move 257 pixels in the narrow sheet and 348 pixels at 1100 × 530. At 1510 × 872 the list reaches its end with Sample 08.txt at the top. The focused item stays the same while paging. |
| `r2-file-menu-esc`, `shared-menu-esc`, `shared-menu-up`, `shared-first`, `shared-paged`, `shared-first-again`, `shared-new-row` | After dismissing Aspen.txt's menu with Escape, Documents now stays tinted under the stationary pointer. Up moves the outline to Drafts. I pressed Home, Page Down and Home. With Archives already focused offscreen, both apps kept Sample 04.txt near the top. Down brought Index.txt into view. |

G3 keeps the pointer tint after paging. In this run T3 cleared it until the next arrow. G3's menus stay inside the pane, including the keyboard menu in `r2-wide-key-menu`. The separate T3 popup extends past the capture in that pair. When switching between sheet and wide layouts, T3 reloaded the tree and sometimes moved focus to the tab. G3 retained the tree focus. I compared the menus again after refocusing the same rows. Scrollbar appearance, indentation guides, the clipped beginning of the long folder name and truncation of a few numbered reports still differ. I checked the default dark theme only.

I reviewed 164 pairs listed in `target/pass4/folder-explorer/reviewed.txt`. The 91 `base` pairs used fast251. The 60 `r2` pairs used rev2. The 13 `shared` pairs used chat-alignment-review/fast4 with the final explorer changes. The window sizes match across all pairs. The captures include 79 pairs at 1100 × 780, 13 at 1100 × 530, 42 at 692 × 478 and 30 at 1510 × 872. The full windows are in `reference/` and `native/` and paired views in `comparisons/`.

## Local paths, footer focus and clipped names in Files

I opened T3 Code 0.1.15 and G3 in fresh Linux profiles. I used the same folder names and files under each temporary home. Both apps stayed signed out. I added Larch through the palette and Lily Pond through the Linux folder dialog. I left both drafts empty.

| Paired captures | What I saw |
| --- | --- |
| `base-lapis2` through `base-lapis-parent`, `base-shortcut` through `base-shortcut-parent` | I entered Lapis 2 with Tab and Lily Pond with Enter, then used both keys to go up. Shortcut was a symbolic link to Lapis 2. Both apps listed Garden, Golden and Lily Pond there. Completing `ga` kept Shortcut in the path. |
| `base-missing-tab`, `base-missing-forward-enter`, `r1-missing-up` through `r1-missing-cycle`, `r1-backslash-down`, `r1-backslash-tab` | Without an active project, Up used to select an invisible parent in G3 and Enter shortened `../Code/` to `../`. Both apps now keep the whole path and the disabled Add button. Tab reaches Open in Files. The same behavior holds for a path beginning with a dot and a backslash. |
| `base-path-parent`, `r1-path-absolute`, `r1-path-parent`, `r1-tilde-parent` | I typed the absolute path to Code with two slashes before Lapis 10. Going up now gives the absolute path to Code with a single trailing slash in both apps. Starting from `~/Code//Lapis 10/` keeps both slashes in `~/Code//`. |
| `r1-larch-filter` through `r1-added`, `r1-active-up`, `r1-active-relative-up`, `r2-folder-up` | I typed `lar`, pressed Down twice and Tab, then clicked Add. Both drafts asked “What should we build in Larch?” Ctrl+K let me enter `./guides/`, `../Lapis 2/` and `./Reports/`. Selecting the parent worked for each. |
| `r1-press-keys-tab`, `r2-footer` through `r2-footer-start`, `r2-small-footer` through `r2-small-previous` | After a click on Navigate, Tab used to complete `~/Code/` in G3. The path now stays at `~/` and typing leaves it alone. Tab focuses Back and the next Tab selects the path. Shift+Tab after the click focuses Open in Files. I repeated this at 400 × 360. |
| `r1-active-footer-tab`, `r2-active-footer` through `r2-active-footer-reverse` | With `../u` typed directly in Ctrl+K there is no Back button. After clicking the shortcut hints, Tab now selects `../u` in both apps. Shift+Tab after the click reaches Open in Files. |
| `r1-alpha`, `r1-wide`, `r2-normal`, `r2-wide`, `r2-tooltip`, `r2-tooltip-clear` | The long folder beginning “Quiet corners” now starts with Q in the 1100 × 780 window and Quiet at 1510 × 872. Both show “green woods by the shore” at the end. Hover shows the full name and moving to guides clears it. T3’s tooltip extends outside the window. G3 keeps it inside. |
| `r1-thin-page`, `r1-thin-next`, `r2-thin-page`, `r2-thin-next` | In a 692 × 478 window I opened Reports and paged through its 30 text files. Both apps now show Sample 11.txt and Sample 17.txt in full and shorten the other visible report names to “Sample …txt”. |
| `s256-open` through `s256-home` | I left the pointer over Reports and pressed Page Down three times, then Page Up. Both apps now keep the indentation guide and clear the pointer tint. Down restores the tint and moves the keyboard outline to the first file in Reports. |
| `r2-link-larch`, `r4-link-open`, `r4-link-back`, `r4-link-larch`, `r4-show-hidden`, `r4-reports`, `r4-reports-up` | G3's Linux dialog used to show ordinary files as disabled rows. I opened Shortcut, went up with Alt+Up and opened Larch. Both windows now show just the five visible directories. Ctrl+H adds .abc and .seeds. Reports, which contains only text files, appears empty. |
| `r4-code-up` through `r4-lily-open`, `r4-lily-browse` through `r4-lily-garden` | I went up to Code, opened Lapis 2 and selected Lily Pond. Clicking Open started a draft in Lily Pond. From Ctrl+K I typed `../` and opened the Linux dialog again. Both apps showed Garden, Golden and Lily Pond. I canceled, pressed Tab then Right, typed `ga` and pressed Tab. Both showed `../Garden/`. |

Some differences remain. Immediately after resizing to the sheet in `r2-thin` and `s256-small`, T3 had scrolled toward the active document. G3 was at the top. I scrolled to the top in both before comparing report names. In `r2-small` through `r2-small-reopen` I shrank the windows with both the document and the picker open. T3 dimmed the picker, and Escape closed the sheet. G3 kept the picker active, and Escape closed the picker. I reopened both palettes for the compact footer check.

T3 showed a scrollbar while paging. In `r2-relative` Ctrl+A from Create & Add selected the text of the T3 dialog, while G3 left it unselected. I refocused the input in `r2-folder-again`. G3 offered Copy file path for Alpha.txt in `r4-link-palette`. T3 omitted it. After canceling Select Folder in `r4-lily-tab`, only G3 showed a selection on the short path. The longer paths in `r2-system-tab` and `r2-link-cancel-tab` were selected in both. The two home directory names differ. Glyph edges, focus outlines, the tint after dialog cancellation and the permission labels still vary. I left the default permissions unchanged.

I reviewed 222 pairs in `target/pass4/folder-return/reviewed.txt`. There are 42 `base` pairs from fast254, 60 `r1` from rev1, 82 `r2` from rev2, 12 `s256` from fast256 and 26 `r4` from rev4. The matching windows in `reference/` and `native/` include 178 pairs at 1100 × 780, 15 at 400 × 360, 27 at 692 × 478 and two at 1510 × 872. The views in `comparisons/` put T3 on the left. The system dialog is larger than the app window, so the paired captures clip the bottom buttons. The full dialogs at the Lily Pond selection are in `alignment/reference/chooser.png` and `alignment/native/chooser.png`.

## Explorer focus across tab changes and window sizes

I opened T3 Code 0.1.15 and G3 on an isolated Linux desktop with two temporary Tools projects. Each had 46 numbered text files in the root and 46 more in Reports. The profiles started with different folders open. I used Expand all and Collapse all to align them. Both apps stayed offline and signed out. I left the permission controls unchanged.

| Paired captures | What I saw |
| --- | --- |
| `base-ready`, `base-narrow`, `n-tree`, `r2-ready` through `r2-wide` | I moved to Entry-02.txt before opening a file and narrowed the window from 1100 × 780 to 692 × 478. G3 used to keep the old row outlined. Now the first close icon is outlined in both apps. Tab moves to Files, then clicking search and pressing Tab twice outlines .agents. Widening puts focus in Search files. |
| `n-shift`, `n-page`, `n-wide`, `r1-shift` through `r1-wide` | I selected NOTES.md and Entry-43.txt with Ctrl+Space and Shift+Up, then paged away. Widening clears the old range and shows just the active Entry-43.txt selected. |
| `switch-tab`, `switch-sibling`, `r2tab-pin10` through `r2tab-again` | Double-clicking a row kept its position. Tab from the expand button returned to Entry-10.txt. I moved to the end of the list, then clicked the Entry-17.txt tab. Both apps now center Entry-17.txt. Clicking the other tab centered Entry-10.txt. |
| `mid-shrink`, `mid-inside`, `r2move-shrink` through `r2move-down`, `r2move-query`, `r2move-clear` | In the sheet I pressed Tab from the first close button, clicked Search files and pressed Tab twice. Both apps now outline Entry-17.txt. After widening, Down moved the editor caret to line 2. I repeated the resize from a search for 4. Both cleared the query and focused the search box in the wider window. |
| `nested-fold-shrink`, `nested-fold-grow`, `r2dir-note`, `r2dir-tab`, `r2dir-fold` through `r2dir-fold-grow`, `r3dir-fold` through `r3dir-fold-grow` | I opened Reports/Note-18.txt, went back to the tree, collapsed Reports and resized twice. Both apps now reopen the folder and bring the file into view. |
| `r2title-wide2`, `r2title-next2`, `r3-shrink` through `r3-next` | With Entry-10.txt active I focused the title of the first tab, Entry-17.txt. Widening keeps that focus. Tab now reaches the close icon for Entry-10.txt in both apps. |
| `edge-bottom` through `edge-down`, `r3page-filter` through `r3page-down` | I left the pointer over src, pressed Page Up at the top, then paged down to the bottom. Another Page Down used to tint Entry-42.txt in G3. Both now keep it clear through Home with the first row already focused offscreen. Down brings guides into view and restores the tint on bright.png. |

The scroll position can differ by half a row. In `r2move-shrink` Entry-17.txt was 12 pixels higher in T3. In `r2move-narrow` moving the pointer just before shrinking hid G3's close icon outline. Tab still reached the same title. In `r2tab-tree17`, T3 restored an old cursor on Entry-10.txt while both apps selected Entry-17.txt. In `r2move-query` G3 outlined the first match while T3 only outlined search. T3 sometimes returned to the composer after widening from the tree, as in `mid-wider-tab`. I used the repeated case with an editable document in `r1var-wide2`, `r1t-wide2` and `r2move-wide` to choose editor focus. G3 keeps the caret position where T3 sometimes returned to the first line. In `r1mid-wider-tab` Tab indented a disposable T3 file. I undid it in `r1undo-spaces`. At the very top, Page Up left src tinted only in G3 in `r3page-page`. T3 had kept the tint in `r2page-page`. Scrollbars, tooltip timing and glyph edges also vary.

I reviewed 262 pairs in `target/pass4/explorer-next/reviewed.txt`. The first 84 used fast287. The 78 names starting with `r1`, 66 starting with `r2` and 34 starting with `r3` used local1, local2 and local3 respectively. The full windows in `reference/` and `native/` match in size for all pairs. There are 164 pairs at 1100 × 780 and 98 at 692 × 478.

## File viewer, keyboard scrolling and tab menus

I opened local text, Markdown and CSV files in the same Tools project layout under temporary Linux profiles. I used T3 Code 0.1.15 and G3 offline, signed out and with the default theme. I matched the initially expanded folders with Expand all and Collapse all. I left downloads, external editors and chat untouched.

| Paired captures | What I saw |
| --- | --- |
| `letter-hint`, `letter-off`, `r2letter-hint` through `r2letter-show` | Clicking Disable word wrap now clears the tooltip. The long line extends under the right edge. Tab moves to Copy contents. With wrapping back on and the tree hidden, the sentence takes three lines in both apps. |
| `nav-copy-activate` through `nav-copy-end`, `r2letter-copy`, `r2md-copy`, `r2tab-copy` | I used Space, a click and Enter to copy text and Markdown. In the rendered view, Copy contents includes the heading marker, list dashes and bold markers. The checkmark switches back to Copy. Copy path in the tab menu gave just `01-Notes.md`. |
| `small-reverse`, `small-down`, `r2edit-reverse`, `r2edit-down`, `r2edit-copy` through `r2edit-down2` | From Search files I pressed Shift+Tab three times, then Down. G3 used to move to Hide file explorer. Both apps now put the caret on line 2. Tab from Hide file explorer also reaches the source editor. |
| `size-s639`, `size-s640`, `size-s400`, `r2size-s639` through `r2size-eye`, `r2tab-second` | The strip of tools now changes size below 640 pixels. At 400 × 360, the wrap, preview, copy, download and tree controls are centered at the same positions. The two tab arrows now sit just to the left of Maximize panel. |
| `r2md-forward`, `r3letter-divider`, `r3md-forward`, `r3md-reverse` | A first attempt added a scrollbar even when the rendered note fit at 692 × 478. Both now skip that note while tabbing. With the tree visible the next stop is the divider. With it hidden Tab reaches the first close icon, and Shift+Tab returns to Show file explorer. |
| `tiny2-focus`, `r3tiny-focus` through `r3tiny-forward`, `r3keys-space` through `r3keys-up` | At 400 × 360 the same preview needs scrolling. Three Shift+Tabs from search now outline the preview. Down moves it by 40 pixels. Page Down, End and Space reach the last paragraph. Home, Page Up and Shift+Space bring the heading back. Tab moves to the divider. |
| `tabnow-menu` through `tabnow-kept`, `tabbase-next`, `r2tab-esc` through `r2tab-kept`, `r2tab-icon`, `r2tab-title` | Home and End reach the first and last actions. Up skips both disabled actions. Keep open removes the italic title and the Keep open action. After Escape, Tab used to leave the sheet in G3. It now moves from a tab title to the next close icon or the add button. From a close icon it reaches that tab's title. |
| `r2group-equal` through `r2group-reopen3`, `tabright-right` through `tabright-restore` | I selected three of four tabs with Shift and used Close selected tabs. Both kept 01-Notes.md. Three Ctrl+Shift+T presses brought back 04-List.md, 03-Rows.csv and 02-Letter.txt in order. Close to the right kept the first two tabs, Close others left just the chosen one and Close all hid the panel. Reopening showed it docked. |
| `r5menu-esc` through `r5menu-reopen`, `r5editor-wrap` through `r5editor-on` | At 400 × 360 I kept the note, opened 02-Letter.txt, closed that tab and reopened it with Ctrl+Shift+T. Both apps returned to 02-Letter.txt. With wrapping off, Tab from Hide file explorer followed by Down reached “Follow the cliffs.” on line 2. |
| `r3keys-end2` through `r3offset-back`, `r5remember-page` through `r5remember-back2` | I paged to the last paragraph, switched to source and back, then opened 04-List.md and returned to 01-Notes.md. G3 used to jump to the heading each time. Both now show the last paragraph. Home followed by switching notes returns to the heading. |

There are still differences. In `r5-sheet` the last word, “lake.”, has its own line in T3. Both apps wrap that sentence the same way at 1100 × 780 in `r5-note`. Reducing G3's wrap width also changed the wider view in `r3-note`, so I restored the original width. The source at 400 × 360 also breaks in different places in `r5remember-source`. The G3 source editor retains its previous caret on repeated keyboard entry. In `r2edit-down2` the next Down reached line 3 in G3 and line 2 in T3.

In `r5remember-preview` the last paragraph in T3 sits about 36 pixels lower than before the source toggle. G3 keeps the same offset. The list spacing, focus outline brightness, scrollbar appearance, menu colors and timing of the tooltip after Escape differ. After closing the tab in `r5menu-close`, only G3 visibly focused Search files. From `r2md-recover` to `r2md-align` I reopened the G3 sheet after a click outside it. In `r2tab-wide` T3's tree remained narrower after an earlier End key on its divider. I reopened the same four tabs at their respective row positions in `r2group-equal` before comparing selected tabs.

I reviewed 290 pairs listed in `target/pass4/explorer-more/reviewed.txt`. The first 132 used fast293. The 77 names beginning with `r2`, 42 with `r3` and 39 with `r5` used local2, local3 and local5 respectively. The matching full windows in `reference/` and `native/` include 130 at 400 × 360, 90 at 692 × 478, 61 at 1100 × 780 and nine at intermediate sizes. All ten pairs of clipboard text files matched byte for byte.

## Hiding and reopening a file with a dialog open

I used separate offline copies of an existing Tools conversation with `Branch.md` open in T3 Code 0.1.15 and G3. The original Willow profile stayed untouched. The first inactive tab was Side chat in T3 and README.md in G3. The expanded folders and project lists differed. I never moved the conversation or sent a message.

| Pairs | What I saw |
| --- | --- |
| `base-note` through `base-down`, `r1branch-narrow`, `r1branch-wide` | Resizing from 1100 × 780 to 420 × 544 and back kept the file open in both apps. |
| `sequence-open` through `sequence-back`, `r1move-open` through `r1move-exit` | I opened Move thread to project from Ctrl+K, shrank the window through 592 × 790 to 420 × 544 and pressed Tab, Down and Escape. G3 used to dismiss Move and keep the sheet open. In both apps Tab now reaches the first tab title, Down leaves the project alone and Escape hides the sheet. Widening the window leaves the file hidden. Typing “ready” then filters projects. A second Escape closes Move. |
| `r1focus-focus` through `r1focus-wide`, `r1order-small` through `r1order-back` | Clicking Search projects after shrinking or opening Move once the window was already small let Escape close the dialog and keep the file. |
| `backmove-after`, `r1wide-min` through `r1wide-esc` | I left Move open and widened the window. The G3 field used to show a blue border without accepting input. Both apps now take “ready” and keep the file open after Escape. |
| `go-esc`, `go-esc2`, `r1go-esc` through `r1go-wide` | I searched for Branch with Ctrl+P and shrank the window. The first Escape returned to the command palette. The second hid the sheet and left the palette open. |
| `persist-rendered`, `r1-select`, `r1restart-select` through `r1restart-tab` | After restarting, I selected the existing conversation again. The open rendered note stayed open across one restart and the hidden note stayed hidden across the next. Ctrl+Alt+B brought back the note focused on Search files. Tab then reached the folder toggle. |
| `r1open-tab`, `r1rev-reverse`, `r2open-tab`, `r2rev-reverse`, `r2remember-searchfield` through `r2remember-tab` | I hid the panel with Ctrl+Alt+B and reopened the same note from Ctrl+P. G3 used to put focus in Search files every time. Both now remember the last control. From the first tab’s close icon, Tab reaches the title. Reopening from that title and pressing Shift+Tab reaches the close icon. Starting from Search files returns there, then Tab reaches the folder toggle. |
| `edge-sheet`, `r2edge-dock` through `r2edge-wide` | At 981 pixels wide, Search projects kept its blue outline. At 980 pixels the sheet took focus, the outline disappeared and typing “z” left search empty. After shrinking to 420 pixels, Escape gave search focus again and both accepted “ready”. I closed Move with Escape and restored the file with Ctrl+Alt+B. |

When the panel changes between a dock and a sheet with a dialog already open, G3 now dims the live workspace. It previously stretched a picture of the old layout. T3 also blurs the resized content. G3 resumes blurring when the dialog reopens. Chat scroll position, folder visibility and the height of the unfiltered project list still differ.

I reviewed 167 pairs in `target/pass4/explorer-resize/reviewed.txt`. The first 78 used fast298, the 60 starting with `r1` used local1 and the final 29 starting with `r2` used local2. The full windows in `reference/` and `native/` matched in size, with 113 pairs at 1100 × 780, 40 at 420 × 544 and 14 at intermediate sizes.

## Cloning from a local Git repository

I typed a local repository path under Add project → Git URL. I used the same bare Willow repository for both desktops, with a different disposable home for each. Both cloned into `~/Projects/willow-origin`, selected the new project and showed main. I read the Git revision in each new checkout. Both returned `70569e18c158ef92b4b73d2854e77dd58898225b`. No external remote was involved. See `fresh-check11-next-clone-path`, `clone-submitted` and `checkout-settled`.

The server accepts absolute paths and paths starting with `~/`. It checks the source before creating the destination, requires read access as well as project creation for a local source, and tells Git to copy the data without sharing hard links. It rejects unsupported remote transports.

I also checked the destination suggested for plain input, an SSH address containing a hash and an escaped URL. The flat layout preserves the escape, while the host layout decodes the web path. I stopped at the preview on those examples. See `plain-review`, `hash-review` and `escapes-review`. The repository summary stays above the list when the suggestions scroll. I exercised the wheel over both parts, then Home, End, Up and Tab. See `folder-down`, `folder-wheel-summary`, `folder-home`, `folder-end` and `folder-complete`.

## Files beside a new draft

I opened Files on the new checkout. I filtered to an empty result, left Search files by keyboard and reversed direction from the sidebar. The search field now receives focus again when no tree rows exist. Tab from Permissions reaches the first tab's close control. Shift+Tab returns to Permissions. Compare `empty-find`, `empty-return` and `draft-after-last` with `empty321-search`, `empty321-return`, `draft321-forward` and `draft321-reverse`.

A separate route exposed a focus error. Closing all tabs, opening the empty panel and choosing Files sent G3 straight to Search files. I repeated that with the pointer and the F shortcut on an empty project, then in Willow with three Markdown files. T3 showed the close icon outline after F and reached the Files title with Tab. G3 went to the first file or the sidebar. See `right321-f`, `right321-f-tab`, `focus321-populated`, `focus321-pop-key` and `focus321-pop-keytab`. Reopening an existing Branch.md preview put focus in Search files in both apps. See `right321-willow-panel`.

I repeated both launch paths with build 324 extracted from the Debian package. Clicking Files then pressing Tab reached the title, and F showed the close control. Tab stepped through Files, Add, Refresh and Search files, then Branch.md in the populated folder. See `final324-files-fresh-key` through `final324-files-fresh-search` and `final324-willow-click` through `final324-willow-row`. With no match, Tab reached the sidebar and Shift+Tab selected the search text in both. The T3 profile has a custom sidebar shortcut.

Using the Add button above Files to open a terminal exposed another difference. After Close all, reopening via F returned to Add in T3 and to the close control in G3. This occurred in an empty folder and in Willow. Compare `final324-files-key` and `final324-willow-after` with `final324-willow-return-key` after closing just Files.

I repeated the sequence in build 325. A new Files tab initially focused its close button. After opening a terminal from Add, confirming Close all and pressing F in the empty panel, both desktops returned to Add. Tab then reached Refresh files. Closing just Files and reopening it by mouse still put Tab on the title. See `final325-willow-fresh`, `final325-willow-first-tab`, `final325-willow-prompt`, `final325-willow-after`, `final325-willow-aftertab` and `final325-willow-pointer`.

## Directory suggestions in the package

In Projects → Add project → Local folder I saw Desktop, Documents and Projects. Typing pro narrowed the list to Projects. Clicking that row showed the same seven directories in both apps, including Работа. Typing wil and pressing Down twice moved from the parent to willow-origin. Tab completed the path, and Escape returned to the draft. See `final324-sources`, `final324-folder`, `final324-folder-filter`, `final324-folder-projects`, `final324-folder-willow` and `final324-folder-complete`.
