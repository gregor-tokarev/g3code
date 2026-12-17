# Right panel launcher and tab management

I compared T3 Code 0.1.15 and G3 on separate Linux displays. Each app used an offline copy of a signed-out Tools profile. I used a blank draft and an existing conversation. I opened empty browser tabs, left Device at its first setup step and sent no messages. All shells I closed were empty and disposable.

## Adding a tab

| Captures | What I saw |
| --- | --- |
| `start-draft` through `key-repeated` | Ctrl+T left the closed panel alone. After clicking the panel toggle, Ctrl+T opened Add. Down reached Browser and End reached the disabled Side chat row. A second Ctrl+T left the menu open. |
| `popup-browser` through `center-side`, `centerkeys-root` through `profiles-pull` | I hovered all eight entries in both lists. The centered launcher explained why Pull request, Linked items and Side chat were unavailable. Tab outlined Browser, arrows moved the separate highlight and Up on the profile trigger selected Incognito. Escape returned to the trigger. |
| `add-l` through `add-down`, `r1add-linked` through `r1add-files` | In Add, G3 used to ignore shortcuts for unavailable options. Now L followed by Down reaches Device, P followed by Up reaches Diff and S followed by Down reaches Browser. F opens Files. |
| `profilesmenu-right` through `profilesmenu-enter`, `locked-device`, `device-back`, `r3side-add` through `r3side-empty` | Right opened the Browser profile submenu, End chose Incognito and Left returned to Browser. Enter opened the browser tab. M showed Set up devices and Escape dismissed it. In an existing conversation, Up in Add reached Side chat. Clicking it opened an empty side chat. |

## Focus, order and reopening

- In `firstdiff-launch` and `firstdiff-tab` G3 gave the new Diff close icon the old Add button’s focus. In `r1diff-launch` through `r1diff-back`, Add retains focus and Tab reaches Changes. In `r1close-close` through `r1close-next`, Ctrl+W leaves focus on Add. Shift+Tab reaches Files, Tab goes back and Ctrl+Shift+T restores Diff. In `r1focus-open` and `r1focus-open2` the restored Files tab returns to Add or Refresh depending on where I left it.
- In `mixed-shift` through `mixed-ctrl` I extended the selection, cleared it with Escape and Ctrl-clicked Diff. I dragged Browser to the end, then dragged two selected tabs together in `move-drag` through `range-drop`. In `r3mix-cancel` through `r3mix-drop` I cancelled a drag with Escape. All three tabs returned to their previous positions.
- In `range-restore1` and `rangeback-reopen` G3 restored Files before Browser. I repeated the group close with each end active and with just Files and Diff. In `r3range-menu` through `r3range-second` both apps reopened Browser then Files after Close selected tabs. In `r3group-select` through `r3group-reopen3` Ctrl+W hid the panel and three Ctrl+Shift+T presses brought back Browser, Files and Diff in that order. Closing Browser then Files individually restored Files first in `simple-recover1`.

## Closing the terminal

Clicking the tab close icon in `r1term-close` sent G3’s shell to the drawer. Opening another terminal gave it number 2. Confirming Ctrl+W in `r1prompt-confirm` left an empty Terminal tab in G3.

In `r3term-prompt` through `r3term-relaunch` both apps asked before closing Terminal 1. Escape and Cancel kept that shell open. Confirm returned to Diff and opening another shell reused number 1. In `r3term-background` through `r3mix-bconfirm` I closed the terminal with Files active and Files stayed visible. In `r3key-ctrlw` and `r3key-confirm` I closed a terminal with Ctrl+W and returned to Files. I did not close a group containing several running shells.

## Remaining differences

The first browser launch focused a tab close icon in T3 and the address field in G3. At startup in `r1add-menu`, G3 had yet to draw the menu at the first capture. Focus outlines differed on disabled rows after Space, after dismissing the terminal prompt and on the first visit to Diff after restart. In `r3group-reopen2` and `r3group-reopen3` only G3 visibly outlined Search files and Add. Terminal prompt colors, tooltip timing, expanded folders and the signed-out Side chat composer also differed.

I reviewed 264 pairs listed in `target/pass4/launcher-followup/reviewed.txt`. Each name has a 1100 × 780 PNG in both `reference/` and `native/`. The first 179 pairs used fast305. The 43 starting with `r1` used local1 and the 42 starting with `r3` used local3.
