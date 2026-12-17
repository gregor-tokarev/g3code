# Sidebar search and Find

I used the T3 Code 0.1.15 Linux desktop and G3 release109 on separate X11 displays, then reopened the rebuilt G3 app and release111. Both disposable homes had copies of five earlier synthetic imports in Willow, Notes and Cedar. I updated the replies in these copies to include repeated words, a long line, a curly apostrophe and `café`. The provider stayed signed out.

## Sidebar

- **Title and project matches.** I tried `color`, `colr`, `lor`, `olor`, `wi`, `willow` and `color willow`. Both apps now find the two color titles with the missing letter. Three letters inside a word give no results, while the longer `olor` matches. Quoted `"color"` lists the titles without repeating their user messages. The quoted phrase `"a tree"` lists one title and one reply.
- **Snippets.** In release109, `lake blue` showed the end of the first reply, highlighting only `lake`. The rebuilt app shows “The blue willow was planted by the lake.” Both words are emphasized. Find opens on `lake`. In “Blue, bright blue!” all three words are emphasized for `blue bright` and Find opens on `bright`. For `blue by` the short word filters results without receiving its own highlight.
- **Selection and history.** I moved the highlight by hovering, pressing Down and Up, and wrapping at the list ends. I opened rows by mouse and keyboard. The sidebar preserves the query on open. Clearing the search keeps an open Find bar. An unsuccessful search can be remembered with Enter. I selected a saved query, closed history with Escape, then cleared the history through the last menu row.

## Find

Following a message into a different conversation leaves focus in the composer. Escape there keeps Find open. Clicking a message in the current conversation selects the Find query. Ctrl+F refocuses and selects it, and Escape from Find closes it. I checked both paths on the rebuilt desktop.

I used `blue` in “Blue, bright blue!” to check 1/2 and 2/2. Tab moved through Previous, Next and Close. Enter on Next and Space on Previous changed the active match. A click on Next kept focus on the button, and typing a letter left the query intact. With no matches, Tab skipped both arrows. Typing extra spaces between `blue` and `lake` gave 0/0 in both releases.

## Compact window

At 1100 × 780, hovering over a result places its card on the right. At 720 × 520, G3 previously drew the card over the right side of a full-width row. In release111, both apps place the card below the row at the left edge. I used the saved query `cafe notebook` to check this. Both apps emphasized “notebook” and “café”. Clicking the result closed the drawer and opened Find on “notebook” at 1/1.

In release111, resizing with the search field focused exposed a difference. T3 opened a drawer with a blank field. G3 hid the drawer and kept the earlier query. I clicked the toggle on both desktops and the drawers ended up in opposite states. The next query, `lake blue`, went to T3’s composer and I accidentally submitted it. T3 attempted an unauthenticated request to OpenAI and reported HTTP 401 after retries. The session contained only synthetic data. I reopened both drawers, checked the visible controls and used the mouse to choose a saved search for the comparison.

## Resizing follow-up

I restarted both apps and used only the mouse and window resizing. On the first switch to 720 px, both apps kept the drawer closed even though the search field had focus. I then opened the drawer, chose a saved query, widened the window and narrowed it again. T3 restored its last drawer state. G3 previously forgot it.

I repeated this with release112. The saved query `cafe notebook` remained visible from 720 to 767 px. At 768 px both apps switched to a sidebar with an empty Search field. A second saved query, `co`, remained visible from 768 to 1100 px. On returning to 720 px, both apps restored the open drawer with a blank field. See `resize112-767`, `resize112-768`, `resize112-wide-larger` and `resize112-drawer-return`.

The final G3 build also kept focus on Search when restoring the previously open drawer. I clicked the empty field at 1100 px and resized to 720 px, then widened the window. Both apps showed the blue outline in the drawer and removed it on returning to the desktop sidebar. See `resize-final-focused`, `resize-final-return` and `resize-final-back`.

## Review limits

The earliest T3 captures show a cached “Willow” reply in the open thread. I restarted T3 with a clean disposable renderer cache and confirmed the updated reply before repeating the comparisons. For `cafe`, T3 put Notes first and G3 put Cedar first. T3’s copy already had an open score of about four for Notes and no recorded opens for Cedar. G3 then had only the conversation timestamps, with Cedar one hour newer than Notes. The visit ranking follow-up below covers the change. The later `blue` and `co` comparisons also include the new activity in the T3 copy of One more color. Imported model labels, branch metadata, provider notices, old draft text, spellcheck underlines, and font rasterization also differed. The checks cover one machine, five short histories and a signed-out session.

The 186 pairs under `target/pass4/sidebar-search` include the original behavior, intermediate builds and the resizing follow-up. The stems are listed in `reviewed.txt`. The six pairs from `release111-compact-closed` through `release111-compact-open` show the focus divergence during the resize. See `release111-compact-recall`, `release111-compact-card` and `release111-compact-click` for the aligned comparison.

## Search history and keyboard follow-up

I compared T3 Code 0.1.15 and G3 on two private Linux displays with signed-out profiles. One pair had no projects. A second pair had 22 synthetic conversations in Willow, Cedar and Notes. I used their sidebar results and sent no messages. The 271 pairs under `target/pass4/search-followup` include 90 with fast178, 28 with build1b, 64 with build2, 34 with build3b and 55 with build4. Each name in `reviewed.txt` has full windows in `reference/` and `native/` and a paired view in `comparisons/`.

| Paired captures | What I saw in the running apps |
| --- | --- |
| `base-empty-forward`, `empty-trigger`, `empty-first`, `empty-next`, `empty-reverse` | Tab used to skip Recent searches in G3. Both now reach it from Search. Down opens the menu at violet. Tab continues to Add project and Shift+Tab returns to Recent searches. |
| `empty-up`, `empty-previous`, `empty-recall`, `empty-active-tab`, `empty-active-select` | Up opens at Clear search history. Up again and Space recall willow. Both show No threads found. Tab from the open menu reaches Clear. Going back twice selects the query. |
| `empty-latest`, `empty-clear-history`, `empty-clear-back`, `empty-clear-space`, `empty-single-down` | Clearing the query moved willow to the top once. Clearing the history removed the button. I typed cherry, then used Space on Clear. Both apps saved just cherry. |
| `first-tab3`, `second-recent`, `second-clear`, `second-projects`, `second-prev` | With a project, Tab now continues from Recent searches to Clear and Projects. Shift+Tab returns to Clear. |
| `third-context-key`, `third-context-click`, `empty-context-down`, `empty-context-cancel`, `second-chooser-menu`, `second-chooser-back` | The Menu key and right-click open the input edit menu. Down moves from Cut to Copy. Escape keeps the selected text. I also checked the shared menu with cedar selected in the Ctrl+N project picker. |
| `baseline-long-menu-width`, `third-popup-active`, `third-popup-click`, `final-saved`, `final-away` | The menu used to cut off “green branches and early spring blossoms at the lake”. Both now fit it on desktop. Clicking the row recalls it. Across a restart both retained ten searches. Clicking outside returns focus to Search. |
| `third-720-still`, `final-639`, `final-640`, `final-720`, `final-427`, `final-427-end`, `final-427-select` | Resizing used to leave the popup at its old position until the next mouse movement. Both now follow the button, switch from 32 to 28 pixel rows at 640 pixels wide, then scroll at 427 × 390. End, Up and Space recalled water. |
| `second-shift`, `second-control`, `second-alt`, `third-small-prefix`, `third-small-select`, `third-small-result-end`, `third-small-result-start` | Shift, Ctrl and Alt with the arrow keys now move the result highlight. Typing s in history and pressing Space recalled sunset. Up wrapped to the last of 22 results and Down returned to Garden map. The visible bottom row now lines up in the drawer. |

The compact scrollbar, hover fill, keyboard outlines and text clipping still differ by a few pixels. After closing the drawer with Escape, T3 showed the sidebar toggle hint and G3 did not. After restarting both apps, T3 opened a new draft and G3 reopened Garden map. I opened Garden map on both for the resize comparisons. T3 found the synthetic replies in search but omitted them in the open conversation. This review covered sidebar behavior only.

## Visit ranking follow-up

I started with 18 synthetic conversations and no recorded opens in either app. This time the T3 copies included the message records needed to display replies in the open thread. I used the sidebar and Ctrl+K on two private 1100 × 780 Linux displays. Both profiles stayed signed out and I sent no messages. The 86 pairs in `target/pass4/search-score/reviewed.txt` include 31 from the preceding build4, 34 from score1 with the initial data restored, and 21 from score2 after restarting both apps with the saved visits.

| Paired captures | What I saw in the running apps |
| --- | --- |
| `base-selected`, `first-cafe`, `first-selected`, `first-again`, `first-now` | I opened Café light, the seventh result for cafe. It moved to second behind the exact title Cafe in T3. G3 used to leave it seventh. Both now put it second, then first when I search for sunset in messages. |
| `base-message`, `first-message`, `first-again-ripple`, `first-palette-ripple` | For ripple, both now put the user messages from Blue sky and Notes first. Next came Violet with three matching replies, then Café blue and East cafe with two each. |
| `base-palette-sunset`, `first-palette-sunset`, `first-retry-many` | The palette now emphasizes both occurrences of sunset in a reply. When I added lake, both apps emphasized all three matches. |
| `first-palette-pick`, `first-palette-repeat-cafe`, `first-both-selected`, `first-prior-pick`, `first-prior-short` | I chose Cafe red in Ctrl+K. It moved to the end of the title group while open. After I switched to Café light in the sidebar, Ctrl+K put Cafe red first for both cafe and caf. The sidebar kept the exact title Cafe first. |
| `final-cafe`, `final-prior`, `final-sunset`, `final-match-one` | After restarting both apps, the sidebar still put Cafe first. Ctrl+K put Cafe red first for cafe and Café blue first for sunset. Choosing the matching reply opened Find at 1/2. |
| `first-find-difference`, `final-both-second`, `final-open-both`, `final-ripple-both`, `final-resume-both`, `final-previous`, `final-next` | Ctrl+K used to leave G3 typing in Find. With sunset at 2/2, I opened the palette, typed ripple and pressed Escape. Both returned to sunset at 2/2. Previous and Next moved between 1/2 and 2/2. |

G3 keeps scores in the local workspace in `thread-visits.json`. It counts rapid switches once per ten minutes and halves their weight every 14 days. The palette remembers up to three normalized picks per thread, with a 21-day ranking window. I checked the restart and rapid switches on one machine. I did not check multi-device sync or wait for those scores to age. Servers without the new message metadata keep their existing result order.

In `final-match-two`, Ctrl+G advanced Find in G3 and left T3 at 1/2. I clicked Next in T3 to align the second match before repeating the palette comparison. T3 also showed three extra Settings suggestions for cafe, including GitCafe credentials, and an elapsed-time row in the synthetic thread.

## Find shortcuts and Settings in the command palette

I checked both differences on two private 1100 × 780 Linux displays using copies of the earlier five synthetic conversations. I used “Name a tree” for Find because both copies have the same two matches for `the`. The profiles still differ in older activity, a saved draft, provider notices and the number of settled threads. I opened “A short note” on both desktops before comparing the order of the café replies.

The 177 pairs in `target/pass4/search-commands/reviewed.txt` include 75 from fast191, 58 from revision1, 16 from revision2 and 28 from revision3. The numbered revisions use the same saved visits. Each pair has matching dimensions in the `reference` and `native` directories.

| Paired captures | What I saw |
| --- | --- |
| `base-ctrl-g`, `r1-ctrl-g`, `r1-ctrl-shift-g`, `r1-f3`, `r1-shift-f3`, `r1-next`, `r1-previous` | Ctrl+G used to take G3 from 1/2 to 2/2. Now Ctrl+G, Ctrl+Shift+G, F3 and Shift+F3 keep both at 1/2. Enter and Shift+Enter move forward and back. The arrow buttons also work. A keyboard shortcut after a mouse click can still reveal a blue focus ring earlier in G3. |
| `base-ctrl-comma-find`, `r1-ctrl-comma`, `r1-back`, `r1-settings-return` | Ctrl+, opens Settings from Find. Closing Settings restores the query and match 2/2. I also checked this through a Ctrl+K Settings result. |
| `base-return-list`, `r1-caf-filter`, `r1-cafe`, `r1-end`, `r1-settings-cafe` | The palette finds GitCafe credentials for `caf`. For `cafe`, both apps show GitCafe credentials, Open pull requests in T3 Code, Remove agent credits when merging, Source control, then Pull request sharing. End reveals the same two matching messages in the same order. Settings search shows all five in that order too. |
| `r1-lookup-open-pr`, `r1-credit-target`, `r1-sharing-target`, `r1-bitbucket-target`, `r1-cafe-settled` | I followed the suggestions to Diffs & pull requests, Source control & issues, and Environments. With one machine, Pull request sharing opens the Environments overview in both apps. G3 cannot route pull requests between machines or merge them. |
| `base-nested-close`, `r2-nested-close`, `r2-git-bottom`, `base-url-preview`, `r2-url-preview`, `r2-url-close` | I used Ctrl+K to open Add project and its Git URL form. A synthetic GitCafe link ending in `/willow/tree/main` used to suggest `~/main`. Both previews now show the repository URL and suggest `~/willow`. Escape restores Find at 2/2 from both the source list and the destination preview. I canceled before cloning. |
| `r3-dot`, `r3-settings-dot`, `r3-settings-cafe`, `r3-cafe`, `r3-end`, `r3-escape` | Ctrl+K accepts `git.cafe` as a close match to GitCafe. Both Settings sidebars show no matches for the dotted name. I repeated the five-result comparison with `cafe` and returned to Find at 2/2. |
| `r1-github-target`, `r3-github-target`, `r3-source` | With GitHub CLI 2.46, G3 used to show “Not configured”. Both apps now say the CLI is too old to verify sign-in and suggest upgrading to 2.81.0 or newer. |

G3 uses the server’s GitHub CLI and has no token editor for GitHub, GitCafe or Bitbucket. The GitCafe and Bitbucket rows explain that Git uses the server’s credentials and offer Clone via URL when Git and project write access are available. For `r3-url-start` through `r3-url-close`, I opened that shortcut from GitCafe in G3 and used Add project → Git URL in T3. The standalone G3 form has no parent list or Back button. Both previews resolved the same `/blob/main/README.md` link to the repository and proposed `~/willow`. I canceled both previews. I entered no credentials, signed in to no providers, sent no messages and made no clone requests.

## Find focus and the project lists at 400 × 360

I compared T3 Code 0.1.15 and G3 in private Linux windows from 400 × 360 to 1100 × 780. I used separate temporary copies of the earlier synthetic profiles. Both apps opened “Name a tree” with two matches for `the`.

| Paired captures | What I saw |
| --- | --- |
| `base-click-g`, `r1-click-g`, `r1-click-key`, `r1-click-tab`, `r1-move-prev` | After I clicked Next match, Ctrl+G used to show a blue outline in G3. Both apps now keep the button unoutlined at 2/2. Space returns to 1/2 and shows the outline. Tab moves it to Close and Shift+Tab moves it back. |
| `r1-repeat-next`, `r1-prev`, `r1-width-639`, `r1-width-640`, `r2-forward-g` | Clicking the same keyboard-focused button keeps its outline. Clicking a different one clears it. G3 now gives the three buttons more room below 640 pixels wide. |
| `base-tiny-down`, `base-third-input`, `r2-add-tabdown`, `r2-add-third`, `r2-add-tabend`, `r2-add-tabhome` | From the Sources search box, Down reveals New project. After Tab into the list, Down reaches Local folder. Both apps keep Git URL and its description above the fade. End goes to GitHub repository and Home returns to New project. |
| `base-mini-target-end`, `r2-new-tabdown`, `r2-new-tabend`, `r2-new-tabhome`, `r2-new-up` | In New thread in…, Tab focuses the list, Down highlights No project, End reaches Notes and Home returns to Willow. The wrapped keyboard hints leave room for the entire selected row. |
| `r2-new-back`, `r3-empty-back`, `r3-empty-down`, `r3-end-back`, `r3-end-down`, `r3-home-back`, `r3-home-down` | With no project highlighted, Backspace returns to Actions with no selection. Down then selects the first action. After highlighting a project with Home or End, Backspace highlights the first action and Down moves to the second. Space on Back gives the same results in `r3-button-empty-back` and `r3-button-selected-back`. |

`target/pass4/search-focus/reviewed.txt` lists 152 reviewed pairs with matching window dimensions. They include 71 from fast195, 14 from revision1, 42 from revision2 and 25 from revision3. The Find icons and outlines still differ by a pixel or two. The outline on Back has sharper corners in G3. In `r3-small`, the conversation retained different scroll positions after resizing, and the project title was truncated earlier in G3. The signed-out profiles had different provider labels and settled counts. I opened no new threads or projects and sent no messages.

## Project commands and empty searches

I searched the palette for the command to start a thread in Cedar. `CheckNewCedar211` missed it. In `CheckNewCedar212` the project command appeared and selecting it returned to Cedar and its open preview. Ctrl+2 took me back to Juniper. I repeated the command, project, scratch and empty-result searches with build 216. These now include submenu names, project actions and more search aliases. Compare `CheckActionsCedar216`, `CheckScratch216`, `CheckChoose216`, `CheckNewNo216` and `CheckProjectMenu216`. Some rankings for repo and chat still differ, as do project icons, paths and loading time.

## Imported threads and branch matches

I found two extra results when searching for “cedar” and “release” on a 420 × 544 desktop. The folder for Willow had the Git branch `release/cedar`. Neither imported conversation in that folder had selected the branch. The palette and the sidebar now use the same rule as the thread cards. Neither includes a branch in search until the conversation has a checkout selection.

In the viewer compare `fresh-check11-short-sidecedar298` and `siderelease298` with `sidecedar300` and `siderelease300` under the same prefix. Both desktops returned What is cedar? and no thread for release. In the palette, `cedar300` returned Cedar, New thread in Cedar, and What is cedar?. In `release300` the only matches were Version and Update track. The older `cedar-rest298` and `release298` show the two false positives.

Recent rows containing the project badge, machine and provider had been two pixels short each. In `palette-end298` the first of five recent threads was ten pixels too low. I repeated End in `palette-end300` and compared the five rows and footer. G3 now uses 50 pixels for those rows and 48 for a text-only match hint. I checked a single match in `more300` and a prefix in `ced300`. The edited time uses the desktop's translated relative-time labels. The arrow icons, lettering, active caret, private paths, visit weights and shadows still vary.
