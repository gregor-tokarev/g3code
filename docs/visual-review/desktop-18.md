# Desktop review through build 396

The comparison uses T3 Code 0.1.15 and an independent Rust desktop in disposable Linux profiles on the Linux test machine. The image names below are searchable in the offline review. The paired images include intermediate builds, repeated actions and failures. A changed label, interaction or layout still counts as a difference even when both applications complete the task.

## Files, sidebar and focus

- In the old narrow file sheet, widening the workspace after Escape sent Tab to the project title. I rechecked focus from the composer, the file picker, the command palette and the sidebar. The sidebar now exposes its row actions in order, including the reverse path. See `b384-attach-next`, `b386-reverse-clock` and `b387-clock-keys-return`.
- File search previews expand tab characters to four-column stops. The chosen line has a separate highlight on its number and the editor body. As in the released T3 desktop, the file tree lowercases the query and trims leading and trailing spaces on each edit. In `b390-filter-gap`, typing `Fo`, a space and then `r` displays `for` and finds Forest.tsv. The first Escape clears the filter and the next closes the sheet.
- I opened the editor list and browsed folders by pointer and keyboard, moved into nested directories and back, filtered tables and opened preview and editable files. In `b394-dropdown-hover`, `b394-dropdown-down` and `b394-dropdown-type`, moving the pointer over an item before using the keyboard no longer loses the selection. Opening an editable file leaves the next Tab at the preferred editor button. The scratch file stayed unchanged.
- At 400 pixels wide the menu now shows the full filename in `b396-compact-long-open`. Compare `b396-compact-long-return`, `b396-compact-forward-tab` and `b396-compact-reverse-tab`. Both reach the same controls. Which part of the path stays visible still differs in this package. In `b396-label-wide-nested`, G3 shows a filename under the pointer where T3 shows the relative path beside the label.

## Settings and the model picker

- I compared the expanded model menu beside its trigger at 1100 × 516. G3 used to shift up about nine pixels and add a second scrollbar. Compare `b392-short-show-less` with `b394-short-legacy-end`. I also moved to favorite stars, returned to the search field, typed `sol` and saw four choices in each app. The favorite hint, scroll fades, focus corners and some defaults still differ.
- In Threads, editing a Snooze option sets its source to the environment. Reset restores the five options and leaves that source selected. I checked hour, minute, AM/PM, the time popup, both Escape steps, duplicate notices, stepped durations, sorting on Tab and removing the last row. See `detail-reset4` and `detail-phone-source-reset-menu4`. The compact day list and numeric selection colors still differ.
- In Environments I checked Add, map zoom, help, search and connection forms with pointer and keyboard, including after a wheel scroll. In Sharing & access I checked network access, the permission summary, MCP and creating then cancelling an invitation. Neither profile established a remote connection in this pass. T3 has a Preview tunnel control that G3 lacks. Shrinking a scrolled page can show different rows.

## Chat

- I compared selecting text, clicking Copy and pressing Ctrl+C. The first action copies the complete message or code. The second still copies the selected word. Toggling line wrap preserves that selection. See `r7-compact-space` and `r7-prose` in the selection group.
- Following a quote, editing its comment or dismissing Reply could previously replace existing draft text. I checked spacing around a quote, Escape, typing after a jump and the collapsed composer. In `r4-post` the next character appends to the earlier draft. Both apps also copied the same Markdown table. The selection outline, quote pencil, folded state and shadow can still differ. The main conversation was used for these checks.

## Verification limits

The package uses the 514 files listed in its source manifest. The internal performance comparison uses the executable extracted from the Debian package. The file-menu review covered keyboard focus, hover and font measurement. It did not certify the entire UI. On the macOS host the extracted Apple Silicon application passed ad hoc signature verification, launched and answered its status command. The welcome image came from a separate capture build with the same source. Accessibility and screen recording were unavailable. The macOS interactions and performance remain unverified.
