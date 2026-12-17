# Closing panel terminal groups

I opened Files and Diff in two offline Tools drafts and launched empty shells from the right panel. I compared T3 Code 0.1.15 and G3 on separate Linux displays. All shells and profiles were disposable. I ran no commands inside the shells.

## New terminals and splits

In `base-plus` G3 put Terminal 1 and Terminal 2 in one tab. In `r1-new` the plus button now creates a separate tab for Terminal 2. Splitting it horizontally keeps Terminal 1 separate. The new group title follows the focused pane. In `r1-split` and `r1-wide` the panel lists just Terminal 2 and Terminal 3 under Side by side.

## Which terminals close

| Captures | What happened in both apps after the changes |
| --- | --- |
| `split-tabclose`, `r1flow-tab` through `r1flow-cancel` | The tab’s close icon asks to stop both panes. Escape returns to that icon. Ctrl+W there asks about both panes again. Clicking Cancel keeps them open. |
| `r1flow-pane` through `r1flow-escape2`, `r1menu-split` through `r1stack-one` | Clicking the left pane and pressing Ctrl+W asks about Terminal 2 alone. I cancelled, then repeated with a vertical split. Confirming inside Terminal 3 left Terminal 2 in that tab and Terminal 1 in its own tab. |
| `context-closeall`, `context-overview`, `r1menu-all`, `r1menu-cancel` | The earlier G3 build dropped Files and Diff before asking about a single shell. Close all now lists all three shells in one prompt. Escape preserves the entire tab strip. |
| `r1menu-prompt`, `r1menu-confirm`, `r1stack-closeback`, `r1stack-confirm` | I confirmed closing a two-pane tab first while it was active, then from Files with the split in the background. Terminal 1 survived both closes. Files stayed visible in the second case. |
| `r1stack-shift`, `r1stack-ctrlw`, `r1range-confirm`, `r1range-all`, `r1range-done` | Shift-click selected two separate terminal tabs. Ctrl+W named both, and Confirm returned to Diff. I opened three more shells in two tabs. Confirming Close all hid the panel. |

In `r1range-all` T3 listed 1, 2, 3 and G3 listed 1, 3, 2. The active pane was 3. Prompt wrapping, cursor appearance, Cancel outlines and tooltip timing also varied. G3 showed the provider setup hint after Close all.

I reviewed 64 pairs in `target/pass4/terminal-groups/reviewed.txt`. The full 1100 × 780 windows are in `reference/` and `native/`. The first 23 pairs used fast313. The 41 starting with `r1` used local1.

## Follow-up with four shells and a long prompt

I opened two tabs from Files in a 1300 × 780 window. I stacked the first pair of shells and placed the second pair side by side. Closing just the active tab showed Terminal 4 then Terminal 3. The tab menu's Close all showed Terminal 1 through Terminal 4 in order. I cancelled, checked both groups, then confirmed. Both desktops returned to the draft. See `fresh-check11-next-right321-one`, `right321-context-full`, `right321-all`, `right321-cancel` and `right321-confirm`.

The long prompt made a row mismatch visible. I ran `stty size` in the right shell. T3 returned 40 rows and 23 columns. G3 returned 39 rows and 23 columns. The side panel had lost a pixel for a drawer border. G3 now accounts for each divider, uses the reference line height and reflows the last printed row when a pane narrows. With scrollback it leaves spare vertical space above the grid.

In `term323-size` both shells returned 40 rows and 23 columns. I ran `seq 1 65` and saw line 28 at the top of both. After one wheel step the visible range was 22 through 61 in both. See `term323-history`, `term323-scroll` and `term323-confirm`. The original shell can briefly display its launching process name. The initial prompt in the newly created pane can wrap with an extra repeated fragment before any input. The cursor, font rasterization and some scroll thumb positions differ.
