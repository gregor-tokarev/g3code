# Appearance · Separate fonts and sidebar thread rows

I revisited the archived `type-separate` and `rows-form` screens in T3 Code Beta 0.1.15 and G3 Code 0.1.0. I operated both apps on Linux X11 with fresh temporary profiles, networking disabled and no projects imported. I used Settings → Appearance in light and dark themes. No agent ran a prompt.

`target/pass4/settings-type-rows/reviewed.txt` indexes 107 pairs from setup through the final checks. Each name below takes the prefix `form-` and suffix `.png` under `reference` and `native`. The trailing digit marks the G3 build. Build 0 is `fast350`. Builds 1–5 are local release-profile builds with optimization disabled for the app crate. The build hashes are in `builds.sha256`. Extra captures of a single app are outside the pair index.

| Area | What I verified | Image names |
| --- | --- | --- |
| Separate fonts | The archived extra chat size row was already gone. Both apps showed a terminal cursor, a 13 px code sample and 12 px terminal. End selected 20 px. At 400 × 476, Home selected 8 px and Reset restored 12 px. The setting survived a G3 restart | `separate-switch0`, `separate-size-max0`, `separate-compact-min0`, `separate-compact-reset0`, `separate-light-expanded5` |
| Compact editor | At 400 px the toolbar now wraps, both height options fit and Done and Reset have separate rows. At 640 px the height choices sit side by side | `row-compact-front0`, `row-compact0`, `row-compact-front3`, `row-short-end3`, `row-compact-restore5`, `row-middle-height1` |
| Preview | Tab reached Multiple environments. Space enabled the Studio Mac examples. Two wheel steps scrolled the preview without moving the surrounding editor. Continuing to the last sample kept Layout in place | `row-tab0`, `row-tab2`, `row-multi2`, `row-first-card2`, `row-inner2`, `row-inner3`, `row-inner-end3` |
| Layout | I moved Thread title up and back by keyboard, selected Wrap to two lines and Icon only, switched height with Right and reset. In light mode I dragged Project icon to Middle and added a spacer | `row-key-token2`, `row-key-restored2`, `row-key-icon2`, `row-key-height2`, `row-key-reset2`, `row-light-drag4`, `row-light-spacer4` |
| Menus | Clicking the arrow a second time closes the menu. At 400 × 476, five wheel steps from the end revealed Thread title. End, Enter, Tab, Tab and Enter selected wrapping and opened the Environment choices | `row-wide-menu2`, `row-reclick2`, `row-compact-layout3`, `row-light-compact4`, `row-light-compact-host4`, `row-light-host-pick4` |
| Save and restore | After Done and a G3 restart I reopened the editor and saw Same height, wrapping and the moved icon. Reset beside the setting label now leaves the full width for Customize. Clicking it restored Fit each thread, One line and the default layout | `row-compact-custom4`, `row-compact-custom5`, `row-compact-restore5`, `row-compact-columns5`, `row-compact-reset-external5`, `row-compact-default5`, `row-light-default5` |

## Follow-up · Keyboard and pointer controls in the row preview

I used both apps again in separate offline profiles on Linux X11. `target/pass4/settings-row-preview/reviewed.txt` indexes 157 dark-theme pairs, 128 at 1100 × 780 and 29 at 400 × 530. Look under `reference` and `native` for `preview-<name>.png`. The last digit is the G3 build number. Build 0 is the frozen `fast357`. Builds 1–3 are local release-profile builds with optimization disabled for the app crate. The hashes are in `builds.sha256`.

| Area | What I saw in both apps | Image names |
| --- | --- | --- |
| Focus order | Starting at One environment, Tab 3 focused the first card. Tabs 4–8 reached Unpin, Snooze, Settle, the pull request and linked issues. Approval skipped Snooze. Woke had its own stop. Tabs 35–37 reached the resize handle, Spacer and Project icon | Before `tab-40`, `tab-110`. After `tab-31` through `tab-371`, one per Tab from 3 to 37 |
| Sample selection | Enter and Space toggled the highlight on Unpin, Snooze and Settle. Clicking Unpin, Settle or Woke also toggled it. The sample kept its pin and status | `pin-pointer3`, `settle-pointer3`, `settle-key3`, `snooze-key3`, `pin-key3`, `pin-cancel3`, `wake-click3`, `wake-repeat3` |
| Snooze | Clicking the clock or pressing an arrow key opened the presets. The arrow keys wrapped. Home and End reached the first preset and Custom. Enter and a click on a choice left the menu open. Escape restored the clock hint. Tab went to Settle | `pointer-menu2`, `snooze-end1`, `snooze-default3`, `snooze-last3`, `snooze-first3`, `snooze-pointer3`, `snooze-dismiss3`, `snooze-focus3` |
| Scroll and resize | The partly visible Woke card moved to the preview edge. Right grew the preview by 16 px per press and Left shrank it. Home returned to the first sample | `wake2`, `waiting2`, `last2`, `grow1`, `smaller1`, `resize3`, `first3` |
| Compact layout | Cards scrolled far enough to clear the footer fade. Both clock menus opened above the trigger. Settle had a hint on its left. The pull request and issue details opened below the badges | `compact-second1`, `compact-second2`, `compact-snooze3`, `compact-settle3`, `compact-pr3`, `compact-issues3`, `compact-next-menu3` |
| Escape | On Unpin or Snooze with the menu closed, one Escape closed the editor. After Shift+Tab from the Thread title arrow, one Escape hid the hint and the next returned focus to Customize | `pin-escape1`, `compact-next-escape3`, `compact-next-closed3`, `title3`, `title-escape3`, `title-closed3` |

## Follow-up · Switching between keyboard and pointer

I compared both apps in light mode with new offline profiles on Linux X11. `target/pass4/settings-row-focus/reviewed.txt` lists 101 pairs, 90 at 1100 × 780 and 11 at 400 × 530. Images under `reference` and `native` use `preview-<name>.png`. A trailing 0 marks `fast361`. A trailing 1 marks the copied local release-profile build with optimization disabled for the app crate. Both hashes are in `builds.sha256`.

| Area | What I verified in both apps | Image names |
| --- | --- | --- |
| Keyboard entry | Enter on Customize showed the One environment focus ring. A pointer click opened the editor without the ring | `keyboard-open0`, `keyboard-open1`, `open1`, `compact-key-open1` |
| Hover and focus | With the clock focused, hovering Settle showed one hint and kept the focus ring on the clock. Moving away dismissed the hint. The same held for moving from Settle to Unpin | `clock-to-settle0`, `clock-to-settle1`, `clock-settle-out1`, `settle-to-pin1`, `settle-other-out1` |
| Click and return | Clicking a focused Unpin or Woke control dismissed its hint, kept the focus ring and toggled the card highlight. Tab and Shift+Tab restored the Woke hint | `pin-click0`, `pin-click1`, `wake-pointer1`, `wake-click1`, `wake-repeat1`, `wake-key1` |
| Details | Moving into a pull request panel kept it open without triggering the issue badge behind it. Moving away dismissed the panel. I also moved into and out of the issue list | `pr-over-issue0`, `pr-over-issue1`, `pr-inner1`, `pr-inner-out1`, `issue-inner1`, `issue-out1` |
| Scrolling | I focused Unpin and scrolled its card out of view. The hint disappeared and returned when I scrolled back. G3 previously pinned the hint above the dialog title | `pin-keywheel0`, `pin-keywheel1`, `pin-wheelback1`, `issue-wheel0`, `issue-wheel1`, `issue-back1` |
| Closing | After closing with X, Done or a click outside, Tab advanced to Effort display. On the Thread title chip the first Escape hid the hint and the second returned to Customize | `x-close-tab0`, `x-close-tab1`, `compact-done-tab1`, `outside-tab1`, `title1`, `title-hint1`, `title-closed1` |
| Resize | I shrank the open editor to 400 × 530 and pressed Escape. Both apps preserved the Appearance scroll position at Ocean, Ember and Iris. Tab then revealed Effort display | `compact-resize-exit0`, `compact-resize-exit1`, `compact-resize-tab1` |

## Remaining differences

G3 uses fixed elapsed times for its examples. Light-mode status colors, tip shadows, focus outlines, hover highlighting inside detail panels, wrapping, popup transparency and scrollbar timing can differ. T3 occasionally left part of a detail panel at the window edge after its badge scrolled out of view. G3 hides the panel until the badge is visible again. G3 needed Advanced expanded again after restarting in the earlier review. I did not check macOS, live environments or actual thread actions. The preview uses local examples and reads preset labels and times without scheduling anything.
