# Desktop review through build 408

I used the released T3 Code 0.1.15 and G3 on separate Linux desktops on the Linux test machine with disposable profiles. Search the offline comparison by the capture names below. They include earlier builds that show why a change was needed.

## Adding a project

Opening Projects, Add project and Local folder displayed Desktop, Documents and Projects immediately in the two isolated homes. I typed `Pro` and pressed Tab. Both apps completed the path and listed the same seven subdirectories. I opened `Работа` with the pointer, removed the trailing slash with Backspace and left with Escape. These actions did not add a project. See `b408-local-folder`, `b408-local-complete` and `b408-local-nonascii`.

## Models and environments

I clicked the model in Threads and entered `sol`. In the 1100 × 780 view, both menus opened above the button and showed the same four filtered results. After shrinking to 400 × 516, the button was outside the view. G3 used to leave an invisible menu that consumed the next click. Compare `b400-compact-settings-scope` and `b408-scope-one-click`. A single click now opens All environments.

The model picker now offers setup for an unconfigured Claude provider when only Codex is set up. Explicitly disabled providers stay disabled. I compared the Favorites rail, stars, Show more, Show less, keyboard navigation and pointer choices. The Tab order depends on whether the catalog was revisited. Compare `focus-resize-tab2` with `focus-wide-reselect-fav2`. In `focus-from-tab-click-sol2` and `focus-click-away-sol2`, the model button keeps or drops its focus outline after the same actions in each app.

I opened Environments, Sharing & access and Environments again. The map and list are separate from the sharing controls. I also expanded Authorized clients and Permissions before returning to the map. See `b408-environments`, `b408-sharing-permissions` and `b408-return-environments`. The focused Add hint changes sides between heights 562 and 563 at width 785. The Linux window controls use a translucent tint in light and dark Settings. I checked the clipped hint against both backgrounds. No connection, invitation or permission change was needed.

## Files and menus

The project Cedar contains a folder also named Cedar. With the pointer stationary, opening the folder now replaces its hint with `Cedar/Field.md`. Each identically named breadcrumb shows only one hint. See `b403-same-nested`, `b403-same-open` and `b403-same-child`.

I opened a file with a line break in its name from a menu extending across the conversation. The tab, tree, search and path labels use one line, the hint preserves the break and the raw filename still opens the correct file. Long path components wrap inside the hint. Compare `b405-wrapcompact` with `b406-narrow-folder-wrap` and `b408-file-child`.

An outside click previously left the menu open on desktop or hid the entire compact panel. It could also open Projects behind the file menu. See `b403-broad-menu-to-project`, `b404-dismiss-compact-out` and `b408-file-outside`. A second click now opens Projects, while a direct click in either visible search field places the caret in one step. I also checked Tab, Shift+Tab, typeahead and Escape.

## Conversation and composer

I compared short and wrapping drafts at 639 and 640 pixels and moved between a file sheet and the conversation at 400 pixels. Focus now returns to the composer after reopening and closing the sheet. The shortened draft shows an ellipsis. The transcript follows the latest reply when appropriate and keeps the earlier message visible when reading back. See `finallength-back`, `final-again`, `final-return`, `final-flat` and `final-small`. On Linux X11 a discrete wheel notch now advances 120 pixels in the compared conversation. Physical touchpads and macOS scrolling remain unverified.

## Limits

The original 672 pairs and their follow-ups span different versions and profiles. All 672 still have pixel differences. The additional images include repeated checks, failed interactions and intermediate builds. The signed-out homes differ in notification and access settings. Text rasterization, focus borders, shadows, narrow search clipping and scrollbar geometry still differ. G3 uses its own client identity, host, storage and protocol. T3 Connect, preview tunneling, environment maintenance and relay control are incomplete. G3 displays unavailable permissions explicitly.

The 13 captures beginning with `b409-` show build 408 extracted from the Debian package. I repeated the desktop checks for Ctrl+P, opening the file with a line break, dismissing a menu extending outside the panel, model selection, filtering and resizing, the one-click scope dropdown, the Environments map and the Local folder browser. In the 1100 × 780 Radeon benchmark image, 182,782 pixels differ in at least one RGB channel. Of those, 4,498 differ by at least 16 levels in a channel. The search label, attachment icon and prompt still show small offsets.

The internal performance measurements use the Linux executable extracted from the Debian package. Both builds used the same manifest of 514 files. On the macOS host I verified the ad hoc signature of the extracted Apple Silicon application, launched it and read its status. A separate capture build rendered the welcome view at 2200 × 1452. The Mac did not grant Accessibility or screen recording access. I could not compare interactive Mac screens or time Mac input.
