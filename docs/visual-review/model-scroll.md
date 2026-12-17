# Model picker after scrolling

## The selected model with hidden legacy rows

At 1100 × 780 I chose GPT-6-Luna in Threads and reopened the picker. Both displayed the check on Luna. T3 highlighted Show more, while G3 also highlighted Luna. Pressing Up consequently selected a different row in each app. The settings cursor now accounts for the collapsed legacy entries. The check stays on Luna while the highlight moves from Show more to Luna on Up. See `cs375-model-luna-arrow`, `cs376-model-open-luna` and `cs376-model-luna-up` in the additional comparisons.

At 400 × 516 the first fix still clipped the wrong end of the list. T3 scrolled the provider strip and the search input as well as the rows, depending on what needed to come into view. I used Up, Down, Enter, Home, End and Page Down, then typed, edited and cleared `sol`. The earlier app continued to filter the results with the query itself above the viewport. Both now reveal the text, show four matches, and move to 5.6 Sol on End. Compare `cs377-luna-typing`, `cs378-luna-sol`, `cs378-luna-sol-end` and `cs378-luna-page`.

At 400 × 360 I reopened the model picker above its button. After adjusting the four-pixel difference between the last button and its list slot, I compared the first row, Up, Down, expanding the final disclosure and resizing to 400 × 516. See `cs379-luna-open`, `cs379-luna-back`, `cs379-luna-show`, `cs379-luna-expand` and `cs379-luna-resized`. The left navigation was independently scrolled in these windows.

I restored the temporary profiles to 6.3 Astra Low, leaving 6.2 Astra Low as fallback. The G3 popup was still on screen at the first capture after the click. The next capture confirmed the new setting without another click. I returned to 1100 × 780, filtered to `sol`, and clicked Environments with the popup open. Both went to the map. The List view describes different remote options. I opened Add environment, inspected both tabs, dismissed the dialog and returned to Cedar. See `cs379-default-status`, `cs379-sol-wide`, `cs379-sol-env`, `cs379-map-list`, `cs379-list-new` and `cs379-list-ssh`.

## Earlier wide-window comparison

I compared 60 pairs from running 1300 × 780 Linux desktops. The [Providers review](providers-followup.md) identifies the T3 Code 0.1.15 package and its Beta window title. G3 started with `target/pass4/dist315` and then used a rebuilt development binary. See `target/pass4/model-scroll/reviewed.txt`, `builds.sha256` and the matching `reference` and `native` PNG folders. The names below omit `scrollpick-` and `.png`. Suffix 0 indicates the initial build and 1 the rebuild.

Both apps used temporary homes, separate Xvfb displays and isolated network namespaces. Codex CLI 0.177.4 reported no signed-in account. Empty profiles showed No providers available in Threads. Restarting with disposable copies of the existing local inference configuration exposed the local model catalog. I left permissions unchanged, did not sign in or install anything and sent no messages.

| Action | Captures and result |
| --- | --- |
| Click Show less in Settings → Threads → Model | After scrolling to the bottom and moving outside the popup, the same click at (824, 405) collapsed T3 and selected 6 Sol in G3. See `prefsscroll0` and `prefsless0`. The failure was intermittent. A separate press and release in `presshold0` and `release0` collapsed both. |
| Repeat with the rebuilt picker | Model rows and the Show more control now use separate identities. Mouse activation checks both ends of the click against the scrolled row bounds. A stale row cannot select a model when the click falls on the disclosure. See `prefsscroll1`, `prefsless1` and `prefsrepeat1`. Both apps retained 6.3 Astra Low and folded the list. |
| Verify other targets | I starred GPT-5.5 at the bottom, scrolled to the top and removed the star. Down from GPT-5.5 and Enter folded the list. I reopened it and selected GPT-5.6-Luna with the mouse. See `prefsstar1`, `prefsscrollup1`, `prefskbd1`, `prefskbdless1` and `prefsselect1`. |
| Move from Fast to Show less | With the same model and reasoning level in the composers, both apps showed the Fast tooltip and folded the list on click, preserving 6.3 Astra Low. See `composeralign1` and `composercollapse1`. |

The original timing issue was intermittent, so the rechecks cannot establish that every timing case is resolved. Clicking while the wheel was still moving selected 5.6 Sol in T3 on one attempt (`wheelpress0`). The first Up after keyboard collapse highlighted Show more one key earlier in G3 (`keyfoldup0`). After a default model change, the two composer menus had different initial selections and expansion states (`composerfinal1`). I aligned the selections before the final comparison.
