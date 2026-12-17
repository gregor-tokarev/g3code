# Settings · Scheduled tasks

I compared T3 Code Beta 0.1.15 and G3 Code 0.1.0 in separate Linux desktops with temporary homes, an empty Git project called Archive and networking disabled. I used the app controls. I turned Enabled off before adding any task text, saved one paused draft in each profile and edited it while it was still paused. I never used Run now, enabled a task, sent a prompt or invoked a webhook.

The paired images are under `target/pass4/settings-scheduled-dialog/{reference,native}`. Each name below takes the prefix `sched-` and suffix `.png`. The trailing number identifies the native build. Zero is the original. For Chromium’s separate clock and calendar windows, use the full desktop captures. A capture of the app window alone can leave a black rectangle over the popup.

| Area | What I checked | Images |
| --- | --- | --- |
| New task | Destination, empty thread search, project checkout, specific checkout and branch menu | `new0`, `thread0`, `thread-query0`, `project-space0`, `project-branch0`, `project-checkout0` |
| Disabled draft | Confirmed the switch was off, saved Offline draft and reopened it through Edit | `project-ready0`, `project-saved0`, `edit0`, `restart1`, `edit1` |
| Fresh form | Up increased the interval from 15 to 16. Clearing a thread search restored New thread each run. I cancelled without saving another draft | `minute4`, `thread4`, `thread-search4`, `thread-return4`, `cancel-new4` |
| Model | Searched for Astra, dismissed the picker and opened the reasoning and service tier menu | `model5`, `model-search5`, `traits5`, `traits-closed5` |
| Clock | The clock now opens. I changed the hour and minute, scrolled the minute column and used Escape to restore 10:01 AM | `clock-screen0`, `clock-key1`, `clock-change1`, `clock-scroll1`, `clock-escape1` |
| Keyboard | Three Up presses from 9 AM cross noon. Tab reached the clock icon. Space opened it, Down, Right and Down selected 1:01 PM and Enter accepted it | `dark-fixed2`, `noon3`, `tab-picker3`, `key-open3`, `key-advance3`, `key-end3`, `noon5`, `clock-key5`, `clock-end5` |
| Edit and reopen | Switched to a fresh session each run, chose Once and changed the date with the keyboard and calendar. Both saved February 25, 2027 at noon and stayed paused after G3 restarted | `dest-changed1`, `date-up1`, `date-year1`, `date-next1`, `date-picked1`, `narrow-commit1`, `narrow-saved1`, `restart2` |
| Clear and validation | Clear emptied the date. Trying to save kept the editor open. The error leaves both actions in place | `dark-clear1`, `narrow-clear2`, `narrow-validation2`, `wide-validation2` |
| Small windows | Compared 400, 588, 720 and 1100 px widths. The task switch moves below the text and the menu opens above its button when needed. The calendar stays clear of the title bar | `saved-720-2`, `saved-588-2`, `narrow-list3`, `narrow-menu3`, `narrow-calendar1`, `narrow-cal3` |
| Focus at 400 × 430 | Edit opens with Name clear of the footer. Tab reached Destination and Shift+Tab returned to Name. Cancelling kept the draft paused | `narrow-edit3`, `narrow-menu5`, `narrow-edit5`, `narrow-tab5`, `narrow-back5`, `paused-final5` |

## Calendar and Edit follow-up

I used another pair of fresh offline homes. The second pass starts from the previous final G3 binary. Images are in `target/pass4/settings-scheduled-picker/{reference,native}` with the same naming convention. In each profile I created Calendar draft with Enabled off. Both showed December 16, 2027 at 1 PM and Paused. See `disabled0`, `ready0`, `saved0` and `restart3`.

| Area | What I checked | Images |
| --- | --- | --- |
| Month and year | Down from December 2027 highlighted April 2028. Left selected March, Page Down moved to 2029 and Enter applied March 16. The draft field kept its prior date until Enter | `month0`, `month1`, `grid-down1`, `grid-left1`, `grid-page1`, `grid-accept1` |
| Focus and scrolling | Tab moved through Clear, Today, the clock columns and the month heading. Two wheel steps put 03 then 07 at the top of the minute column in both apps | `clear1`, `today1`, `hour1`, `header1`, `month-key1`, `minute-scroll1`, `minute-scroll-next1` |
| Revert and close | Selecting 2029 and February by mouse retained the day and time. Escape restored December 2027. A second Escape dismissed the picker. I repeated the rollback with the fixed-time clock | `calendar2`, `grid2`, `year2`, `pick2`, `escape2`, `closed2`, `clock-reset2`, `clock-close2` |
| Edit destination | Changed to a continuing conversation, opened thread search, searched and cleared it, then picked New thread each run | `edit-thread0`, `edit-thread1`, `edit-thread-search1`, `edit-thread-reset1` |
| Dark calendar at 400 × 430 | Eight wheel steps now move the year list about 32 px in both apps. Page Down, Left and Enter select November 16, 2028. Two Escapes restore the original date and close the picker | `edit-name3`, `year-scroll-steps3`, `years5`, `years-wheel5`, `years-end5`, `closed5` |
| Change Once to At a time | Both apps select all seven days on conversion. Turning off Monday and Wednesday leaves those two days unshaded. Cancel kept the original paused draft | `days-2off3`, `days5`, `days-off5`, `paused5` |

G3 uses an in-window picker, so it may open above the field where Chromium extends onto the desktop below it. Focus colors, scroll indicators, menu shadows and validation placement still differ. The G3 server keeps the original project and thread owner on Edit, so the project is read-only and the thread picker only offers compatible choices. G3 supports scratch projects and shows the installed model defaults. Webhooks remain unavailable. I did not exercise existing live conversations, real remote branches or execution.
