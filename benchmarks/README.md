# Linux desktop measurements

The comparison uses the official T3 Code 0.1.15 amd64 Debian release and the Rust desktop with its embedded server. Both ran on Sokolov, an AMD Ryzen 5 7430U system with 30 GiB RAM running Ubuntu 26.04.1, kernel 7.0.0-43. We used 1100 × 780 windows on 1440 × 940 virtual displays managed by Openbox. The first three comparisons used Xvfb and software rendering. The GPU comparisons used rootful Xwayland on a headless Weston display. The reference package SHA-256 is `d6c5b12b98dc79f6a57edf49f414c7d15167102da287bc256a0bf083e016bd85`.

## December 16 distribution build 408

I ran T3 Code 0.1.15 first on each display, then the executable extracted from the Debian package. The G3 desktop SHA-256 is `d77d10736ce67e01a7e1a245a0d842dd5e1f6a36475e805bea910e097ebf5931`. Both signed-out profiles showed the same short Cedar conversation with Astra Medium, two drafts, three conversations and two settled items. T3 showed Full access and G3 showed Supervised. The applications have different feature sets.

Each 1100 × 780 window settled for at least 90 seconds. I took ten idle process-tree PSS samples and measured the time from shortcut injection until the first visible change. There were 23 open and close cycles for Ctrl+K, Ctrl+comma and Ctrl+B. Excluding the first three cycles per shortcut left 120 transitions per application and display. Each cell gives T3 followed by G3.

| Measure | [AMD](gpu-review-19) | [Software](software-review-19) |
| --- | ---: | ---: |
| Median idle process-tree PSS, MiB | 635.11 / 87.64 | 627.72 / 154.71 |
| Memory reduction | 86.20% | 75.35% |
| Palette median, ms | 91.02 / 22.88 | 158.12 / 29.39 |
| Settings median, ms | 53.81 / 21.64 | 107.93 / 28.31 |
| Sidebar median, ms | 49.90 / 13.63 | 58.59 / 17.13 |
| Combined median, ms | 57.18 / 17.59 | 107.93 / 20.76 |
| Combined median reduction | 69.24% | 80.77% |
| Combined p95, ms | 117.52 / 30.70 | 186.60 / 37.38 |

Both process trees used Radeon graphics on the 1440 × 900 Xwayland display. On the 1440 × 960 Xvfb display, Electron GPU acceleration was off and G3 used lavapipe. Both runs cleared the 50% median latency goal. Software rendering missed the 80% memory goal. These samples exclude startup, completed animations, streaming, large sessions and macOS.

Recalculate with `python3 benchmarks/report.py benchmarks/gpu-review-19 benchmarks/software-review-19`.

## December 16 distribution build 396

I ran T3 Code 0.1.15 first, then the desktop extracted from the Debian package on each display. Its SHA-256 is `b18d94e4de00ed901bf5bc5d0e711ab2ccb1ba3cae90ffd03d514d39b6c1dfc8`. I opened Cedar from the sidebar in both applications. Both showed “What is cedar?” and “A tree.”, Astra Medium, two drafts, three conversations and two settled items. T3 showed Full access and G3 showed Supervised in the signed-out profiles. The clients have different feature sets.

After at least 90 seconds of settling I sampled idle process-tree PSS ten times, then measured the time from shortcut injection to the first visible change. I used 23 open and close cycles for each of Ctrl+K, Ctrl+comma and Ctrl+B. Excluding the first three cycles per shortcut left 120 transitions per application and display. Each cell shows T3 followed by G3.

| Measure | [AMD](gpu-review-18) | [Software](software-review-18) |
| --- | ---: | ---: |
| Median idle process-tree PSS, MiB | 537.26 / 79.07 | 541.65 / 137.41 |
| Memory reduction | 85.28% | 74.63% |
| Palette median, ms | 89.83 / 23.75 | 165.47 / 29.61 |
| Settings median, ms | 53.66 / 21.95 | 111.55 / 27.10 |
| Sidebar median, ms | 47.73 / 16.14 | 59.78 / 16.05 |
| Combined median, ms | 59.22 / 19.24 | 111.55 / 19.36 |
| Combined median reduction | 67.51% | 82.64% |
| Combined p95, ms | 122.35 / 30.96 | 189.65 / 38.02 |

The 1100 × 780 windows ran under Openbox. Both process trees registered Radeon graphics engine activity on the 1440 × 900 Xwayland display. The 1440 × 960 Xvfb comparison used software rendering with Electron GPU acceleration disabled and G3 on lavapipe. Both runs cleared the 50% median latency goal. Only the AMD run cleared the 80% memory goal. These numbers exclude startup, finished animations, heavy sessions, streaming and macOS. They apply to build 396.

Recalculate with `python3 benchmarks/report.py benchmarks/gpu-review-18 benchmarks/software-review-18`.

## December 16 distribution build 382

The extracted Debian desktop has SHA-256 `27d6724ec479693008b38ef93544de1dc4b8b580f05b9cc7aee0267bda5721af`. I ran T3 Code 0.1.15 first and G3 separately on each display. Both 1100 × 780 windows showed the same Cedar conversation with “What is cedar?” and “A tree.”, Astra Medium, two drafts, three conversations and two settled items. Both profiles were signed out. T3 showed Full access and G3 showed Supervised. The programs still have different feature sets.

I waited at least 90 seconds after opening the conversation, took ten idle process-tree memory samples, then measured 23 open and close cycles for each of Ctrl+K, Ctrl+comma and Ctrl+B. Discarding three warm-up cycles for each shortcut left 120 transitions per app and display. Each cell lists T3 followed by G3.

| Measure | [AMD](gpu-review-17) | [Software](software-review-17) |
| --- | ---: | ---: |
| Median idle process-tree PSS, MiB | 549.86 / 85.62 | 632.11 / 155.94 |
| Memory reduction | 84.43% | 75.33% |
| Palette median, ms | 91.74 / 23.42 | 159.52 / 29.10 |
| Settings median, ms | 54.28 / 21.37 | 110.22 / 27.43 |
| Sidebar median, ms | 50.88 / 15.03 | 59.00 / 16.91 |
| Combined median, ms | 59.75 / 17.90 | 110.22 / 21.07 |
| Combined median reduction | 70.04% | 80.88% |
| Combined p95, ms | 111.00 / 30.58 | 185.40 / 37.44 |

Both process trees registered graphics engine activity on Radeon with Xwayland under Weston at 1440 × 900. The 1440 × 960 Xvfb run used Electron with GPU acceleration disabled and lavapipe for G3. Only AMD met the 80% memory goal. Both passed the 50% median latency goal for these shortcuts. Latency ends at the first visible change. The comparison excludes animation completion, startup, streaming, large projects and macOS.

Recalculate with `python3 benchmarks/report.py benchmarks/gpu-review-17 benchmarks/software-review-17`.

## December 16 distribution build 361

I ran the extracted Debian desktop with SHA-256 `3f6f8fdfb5353d553d15f76211e65388383149aca05f406650e8f1c9e3363c32`. I started each application separately, opened Cedar and waited at least 90 seconds before sampling. I inspected the windows on startup, when ready and after measurement. Each 1100 × 780 window showed “What is cedar?” and “A tree.”, Astra Medium, two drafts, three conversations and two settled items. Both profiles were signed out. T3 showed Full access and G3 showed Supervised. Updater state and available features differed.

Each cell lists T3 Code 0.1.15 followed by G3. G3 ran first on [AMD graphics](gpu-review-14) with a 1440 × 900 Xwayland display under Weston. Graphics engine time increased in both process trees. T3 ran first with [software rendering](software-review-14) on 1440 × 960 Xvfb, using Electron with GPU acceleration disabled and lavapipe for G3.

| Measure | AMD | Software |
| --- | ---: | ---: |
| Median idle process-tree PSS, MiB | 631.45 / 87.12 | 622.91 / 155.94 |
| Memory reduction | 86.20% | 74.97% |
| Palette median, ms | 92.14 / 21.86 | 161.06 / 27.03 |
| Settings median, ms | 52.88 / 21.87 | 105.75 / 26.20 |
| Sidebar median, ms | 49.53 / 15.03 | 56.37 / 16.11 |
| Combined median, ms | 57.06 / 18.68 | 105.75 / 19.21 |
| Combined median reduction | 67.26% | 81.84% |
| Combined p95, ms | 109.98 / 30.72 | 190.13 / 37.35 |

For each app and display I recorded ten idle process-tree memory samples and 23 open and close cycles each for Ctrl+K, Ctrl+comma and Ctrl+B. Excluding three warm-up cycles per shortcut leaves 120 transitions. Latency ends at the first visible change. Both displays met the 50% target for median response. Only AMD met the 80% memory target. These numbers do not measure startup, animation completion, active streaming, large projects or macOS.

Recalculate with `python3 benchmarks/report.py benchmarks/gpu-review-14 benchmarks/software-review-14`.

## December 16 distribution build 357

This run used the Linux package with desktop SHA-256 `b94f7e054a22163a08b195fe8140508fa7ad6a9e4317ad19ddaaae56625a300a`. In both applications I opened Cedar, with the prompt “What is cedar?” and reply “A tree.” Both showed Astra Medium, two drafts, three conversations and two settled items. I checked each window before and after the shortcuts. The agents had no signed-in account and no turn was running. The updater, permission defaults and feature sets differ.

The [AMD samples](gpu-review-13) used T3 first on 1440 × 900 Xwayland and Weston. I confirmed increasing AMD graphics engine time in each application's process tree. The [software samples](software-review-13) used G3 first on 1440 × 960 Xvfb, with lavapipe for G3 and GPU acceleration disabled in Electron. All four windows measured 1100 × 780. T3 appears first in each cell.

| Measure | AMD | Software |
| --- | ---: | ---: |
| Initial idle PSS, MiB | 560.16 / 85.76 | 722.75 / 132.37 |
| Initial reduction | 84.69% | 81.69% |
| Idle PSS after 90 seconds, MiB | No repeat | 498.07 / 133.65 |
| Reduction after 90 seconds | No repeat | **73.17%** |
| Palette median, ms | 96.43 / 23.16 | 159.89 / 27.64 |
| Settings median, ms | 51.48 / 21.43 | 112.72 / 25.66 |
| Sidebar median, ms | 50.83 / 15.14 | 57.73 / 16.35 |
| Combined median, ms | 61.36 / 18.18 | 112.72 / 16.80 |
| Combined median reduction | 70.38% | 85.10% |
| Combined p95, ms | 120.39 / 36.67 | 186.89 / 38.88 |

T3 lost three processes during the initial ten software memory samples. I reopened each app separately on the same display, returned to Cedar and waited 90 seconds before collecting ten more readings. T3 then had 12 processes throughout. The repeat missed the 80% goal. This makes the initial software reduction a poor estimate of settled usage.

Run `python3 benchmarks/report.py benchmarks/gpu-review-13 benchmarks/software-review-13` for the initial readings. The repeat uses the median of the `pss_kib` column in each `*-settled-memory.csv`, divided by 1024. As with build 325, timings cover the first visible change for three shortcuts, with 120 transitions after warm-up. These figures exclude completion of animations, streaming and macOS.

## December 16 distribution build 325

I extracted the Linux desktop from the Debian package and checked its SHA-256, `4b0bebf5f6a1be52f3f137da19c3601c9b33f9dd5d2d831f0b06e4dd1c2ab6dc`. Each cell lists T3 Code 0.1.15 followed by G3. The original ran first on [AMD graphics](gpu-review-12). G3 ran first on [software rendering](software-review-12).

| Measure | AMD | Software |
| --- | ---: | ---: |
| Idle process-tree PSS, MiB | 624.56 / 83.68 | 621.01 / 150.03 |
| PSS reduction | 86.60% | 75.84% |
| Palette median, ms | 86.60 / 21.73 | 139.92 / 23.30 |
| Settings median, ms | 51.51 / 20.80 | 109.16 / 24.75 |
| Sidebar median, ms | 30.11 / 16.10 | 37.74 / 17.53 |
| Combined median, ms | 51.51 / 18.33 | 109.16 / 18.30 |
| Combined median reduction | 64.41% | 83.23% |
| Combined p95, ms | 100.66 / 28.67 | 176.03 / 34.98 |

The 80% PSS target was met on AMD and missed on software. Both combined latency medians exceeded the 50% reduction target. On AMD, the sidebar alone improved by 46.53%. Run `python3 benchmarks/report.py benchmarks/gpu-review-12 benchmarks/software-review-12` to recalculate each result.

I launched each desktop separately in an 1100 × 780 window. I opened Ready Reply in a signed-out profile, dismissed the setup message, inspected the conversation and checked it again after the run. T3 treated the moved scratch directory as a project called No project. The opening heading, available controls, updater and reply punctuation differed. No agent ran. These apps have different feature sets. The software display used Xvfb and lavapipe for G3 with GPU acceleration disabled for Electron. The AMD display used Xwayland under headless Weston. Other programs shared the machine. System GPU utilization had a median of 7% during the AMD T3 run and 0% during the other three runs.

PSS counts each process's share of shared memory. I took ten idle process-tree samples per app per display. Ctrl+K, Ctrl+, and Ctrl+B each ran 23 open and close cycles. Removing three warm-up cycles per shortcut left 120 transitions. The timing stops at the first visible response, when 60 sampled pixels change by at least 16 in the blue channel. It excludes animation completion, startup, typing, streaming, large conversations, terminals, diffs and macOS. See the saved samples and the earlier runs for variability.

## December 16 distribution build 299

I used the packaged Linux binary with SHA-256 `68f82219ba1304096cd4d46d077ed6dd366921f9c88211d33fd935b58c3236dd`. I opened Ready Reply and dismissed the setup message on each of the signed-out profiles. The [AMD run](gpu-review-11) used T3 first and the [software run](software-review-11) used G3 first. Each cell lists T3 Code 0.1.15 followed by G3.

| Measure | AMD | Software |
| --- | ---: | ---: |
| Idle process-tree PSS, MiB | 505.71 / 70.61 | 639.48 / 122.18 |
| PSS reduction | 86.04% | 80.89% |
| Palette median, ms | 331.51 / 23.25 | 204.77 / 49.37 |
| Settings median, ms | 135.36 / 21.58 | 168.14 / 40.85 |
| Sidebar median, ms | 83.55 / 18.11 | 50.51 / 29.47 |
| Combined median, ms | 132.36 / 19.35 | 168.14 / 31.68 |
| Combined median reduction | 85.38% | 81.16% |
| Combined p95, ms | 435.08 / 28.55 | 233.82 / 83.61 |

Both pooled medians and the idle memory samples reached the requested reductions in this run. On software rendering, the sidebar median fell by 41.66%, below the individual 50% target. The software PSS margin was less than one percentage point. The machine was shared, the apps have different features, and other builds missed the memory target.

The window size and procedure follow build 277 below. I took ten idle PSS readings and measured the first visible response over 23 open and close cycles per shortcut, discarding the first three cycles for each. The 120 retained transitions exclude startup, animation completion, typing, active agents and macOS. Run `python3 benchmarks/report.py benchmarks/gpu-review-11 benchmarks/software-review-11` for the breakdown. These measurements predate the optional command installer and the later picker changes.

## December 15 distribution build 277

The [AMD samples](gpu-review-10-final) and [software samples](software-review-10-final) use the Linux binary extracted from the Debian package. Its SHA-256 is `67696a3e52f7a6205dda9b16aa6fbf93e98369256edaf3953fc791d8ced510e0`. Each cell gives T3 Code 0.1.15 first, followed by G3 build 277.

| Measure | AMD, T3 first | Software, G3 first |
| --- | ---: | ---: |
| Idle process-tree PSS, MiB | 614.47 / 78.88 | 680.32 / 154.11 |
| PSS reduction | 87.16% | 77.35% |
| Palette median, ms | 160.36 / 44.81 | 312.42 / 33.31 |
| Settings median, ms | 118.66 / 46.20 | 222.50 / 37.65 |
| Sidebar median, ms | 58.62 / 18.39 | 78.38 / 23.73 |
| Combined median, ms | 113.14 / 21.90 | 222.50 / 23.75 |
| Combined median reduction | 80.65% | 89.33% |
| Combined p95, ms | 205.70 / 58.66 | 358.97 / 53.91 |

The AMD run reached both requested reductions. Software rendering missed the memory target by 2.65 percentage points. The median response improved by over 50% for each of the three shortcuts on both displays. There are slower outliers. The AMD sidebar p95 improved by 45.51%.

I opened the completed Ready Reply conversation on separate signed-out profiles, dismissed the setup warning and inspected each window again after measurement. T3 treated its moved scratch checkout as an ordinary project. The initial heading, checkout controls, reply punctuation, permission badge and updater differed. No agent ran during sampling. Each window measured 1100 × 780 with Openbox. Both applications opened the AMD device on 1440 × 900 Xwayland under headless Weston. The second run used 1440 × 960 Xvfb with GPU acceleration disabled for Electron and Mesa lavapipe for GPUI.

The memory numbers are medians of ten idle process-tree measurements. I opened and closed the command palette, Settings and sidebar with Ctrl+K, Ctrl+, and Ctrl+B. Each shortcut ran 23 times per app, with the first three cycles discarded. This left 120 transitions. Timing stopped when 60 sampled pixels changed by at least 16 in the blue channel. It excludes animation completion, startup, typing, streaming, large conversations, diffs and macOS. The apps differ in feature coverage.

The other review desktops were closed. Unrelated applications shared the machine. Median system GPU utilization in the AMD run was 77.5% for T3 and 38% for G3. In the software run it was 43% for T3 and 30% for G3. Timing and shared memory charges vary with system activity and launch order.

Build 271 used binary `52aeccf425dfc89d94209c463cf605ebb6f759ececd2a6c6611bf0e35559c179`. Other review sessions were active, and T3 ran first on both displays. [AMD](gpu-review-10) measured 576.18 / 73.51 MiB and 85.63 / 17.21 ms, reductions of 87.24% and 79.90%. [Software](software-review-10) measured 553.30 / 130.45 MiB and 176.48 / 28.71 ms, reductions of 76.42% and 83.73%. To recalculate all four runs, use `python3 benchmarks/report.py benchmarks/gpu-review-10-final benchmarks/software-review-10-final benchmarks/gpu-review-10 benchmarks/software-review-10`.

## December 15 distribution build 249

I extracted the Linux executable from the Debian package and verified its SHA-256, `3af9c83dea94a92e9542fc4b1a00df5b99feb900468c769e54ededaa25445d18`. The table covers the [first AMD run](gpu-review-9), the [reversed order](gpu-review-9-repeat) and [software rendering](software-review-9). Run `python3 benchmarks/report.py benchmarks/gpu-review-9 benchmarks/gpu-review-9-repeat benchmarks/software-review-9` to recalculate the results. Each cell with two values shows T3 Code 0.1.15 first and G3 build 249 second.

| Measure | AMD, T3 first | AMD, G3 first | Software, T3 first |
| --- | ---: | ---: | ---: |
| Idle process-tree PSS, MiB | 700.12 / 59.06 | 638.47 / 75.34 | 675.81 / 90.65 |
| PSS reduction | 91.56% | 88.20% | 86.59% |
| Palette median, ms | 199.66 / 46.48 | 225.49 / 23.75 | 227.66 / 40.85 |
| Settings median, ms | 122.72 / 38.96 | 105.86 / 22.67 | 217.49 / 45.94 |
| Sidebar median, ms | 67.50 / 22.18 | 64.75 / 16.42 | 94.58 / 24.85 |
| Combined median, ms | 110.13 / 37.89 | 107.81 / 17.34 | 212.74 / 26.82 |
| Combined median reduction | 65.59% | 83.92% | 87.39% |
| Combined p95, ms | 329.84 / 86.01 | 308.24 / 42.77 | 291.62 / 84.04 |

Both targets were reached on these runs. There was considerable variation in machine load. In the first run, system GPU utilization ranged from 26% to 99% for T3 with a median of 58% over 84 readings. For G3 it ranged from 63% to 98% with a median of 72% over 66 readings. In the reverse run G3 had a median load of 2% over 63 readings versus 91.5% over 82 for T3. The reverse run especially favors G3. It also had one logger shutdown warning after the last timing row. All memory and timing samples are present. The third run used Xvfb with GPU acceleration disabled in Electron and Mesa lavapipe in G3. Other applications continued to use the CPU and GPU. Software rendering can affect the two rendering engines differently.

I reopened Ready Reply using separate signed-out profiles, closed the Codex warning and compared the windows before and after each run. The T3 profile retained a project called No project whose saved scratch path differs from the current profile's root. G3 opened a scratch draft. The starting headings and checkout controls differ. Timing started only after both apps showed the completed conversation. The response punctuation, activity time, update icon and Supervised permission badge still differ. No prompts were sent in these measurements.

Each app used an 1100 × 780 window on a 1440 × 900 Xwayland display or a 1440 × 960 Xvfb display. I recorded ten idle memory samples and 120 timed transitions per app in each run after warmup. The timer stops when the blue channel changes by at least 16 at 60 sampled positions. It measures the first visible change. Full animations, typing, long threads, streaming, diffs, startup and Mac performance are outside this comparison. These runs cannot predict application-wide speed or feature equivalence.

## December 15 distribution build 216

The [raw samples](gpu-review-8) use the Linux executable extracted from the package, SHA-256 `4ef75b63f42649fc2ecabac5273333e205fa5d2ab1d3dc70a8466db790234403`. Run `python3 benchmarks/report.py benchmarks/gpu-review-8` to recalculate the comparison.

| Measure | T3 Code 0.1.15 | G3 build 216 | Reduction |
| --- | ---: | ---: | ---: |
| Idle process-tree PSS, MiB | 515.50 | 71.75 | 86.08% |
| Palette median, ms | 116.92 | 24.39 | 79.14% |
| Settings median, ms | 77.93 | 25.89 | 66.77% |
| Sidebar median, ms | 45.00 | 64.17 | −42.62% |
| Combined median, ms | 73.41 | 36.81 | 49.86% |
| Combined p95, ms | 147.47 | 77.05 | 47.75% |

The memory target passed. The combined median missed the 50% reduction target. Sidebar changes were slower in G3, with a wide spread across repetitions. These results and the previous runs make it unsafe to generalize the interaction result.

I reopened Ready Reply on the same two signed-out profiles used for build 210. T3 ran first, then G3. Both used the AMD GPU on the same 1440 × 900 Xwayland display with 1100 × 780 windows. The machine-wide GPU load ranged from 21% to 44% with a 26% median over 72 samples for T3, and from 24% to 96% with a 37% median over 65 samples for G3. Five readings reached 95% during the G3 run. Other processes shared the hardware. The measurement does not isolate their effect.

Both apps displayed a completed Supervised conversation after I dismissed the sign-in prompt. The response punctuation, permission badge, activity time and update icons differed. I inspected the start, ready, conversation and finished images. There were ten memory readings and 120 timed transitions per app after warmup. Timing measures the first visible change of 60 pixels by at least 16 in the blue channel. It excludes full animation time, active work, long histories and macOS.

## December 15 distribution build 210

The [raw samples](gpu-review-7) came from the packaged Linux executable with SHA-256 `ef7fd6bb2ae8fe50288ab0eaa6106834ebca362e68950f4c1376e1255d7b28cc`. Run `python3 benchmarks/report.py benchmarks/gpu-review-7` to recalculate them.

| Measure | T3 Code 0.1.15 | G3 build 210 | Reduction |
| --- | ---: | ---: | ---: |
| Idle process-tree PSS, MiB | 584.56 | 72.18 | 87.65% |
| Palette median, ms | 136.06 | 23.55 | 82.69% |
| Settings median, ms | 97.20 | 27.80 | 71.39% |
| Sidebar median, ms | 54.42 | 15.62 | 71.30% |
| Combined median, ms | 93.33 | 16.75 | 82.05% |
| Combined p95, ms | 186.60 | 37.15 | 80.09% |

I ran the apps separately on the same 1440 × 900 AMD Xwayland desktop with 1100 × 780 windows. I opened the completed Ready Reply conversation in both apps, dismissed the setup notice and checked the view again after sampling. Both were signed out with Supervised access. Reply punctuation, a permission badge and profile data differed. The archive includes the start, ready, conversation and finished screens.

Each app has ten process-tree memory readings and 120 timed shortcut transitions after warmup. Timing ends when 60 sampled pixels change by at least 16 in the blue channel. Both requested reductions were reached in this run. GPU load across the whole machine was higher during T3's run. Its 76 readings ranged from 22% to 93% with a median of 38%. The 63 G3 readings ranged from 18% to 51% with a median of 24%. Neither run reached 95%. Other programs also use the GPU. The earlier results below illustrate the variation. These runs cover first visible response on Linux, with different feature sets. They exclude completed animations, typing, live turns, large histories and macOS.

## December 15 project navigation, Git and composer

I ran T3 Code and G3 Code one at a time on the same 1440 × 900 AMD Xwayland display. Both windows measured 1100 × 780. Each showed the Ready Reply conversation with one completed reply, signed out of Codex and using Supervised access. The reply punctuation and permission badge differed. T3 was open longer before sampling. Both applications used the GPU.

| Measure | T3 before 201 | G3 build 201 | Reduction | T3 before 206 | G3 build 206 | Reduction |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Idle process-tree PSS, MiB | 368.11 | 67.90 | 81.55% | 567.69 | 77.51 | 86.35% |
| Palette median, ms | 151.22 | 34.44 | 77.22% | 115.35 | 37.76 | 67.27% |
| Settings median, ms | 110.22 | 84.54 | 23.30% | 77.60 | 31.65 | 59.21% |
| Sidebar median, ms | 54.77 | 65.65 | −19.86% | 42.06 | 43.19 | −2.69% |
| Combined median, ms | 102.55 | 63.66 | 37.93% | 74.17 | 34.38 | 53.65% |
| Combined p95, ms | 182.20 | 114.39 | 37.22% | 140.36 | 92.30 | 34.24% |

Each run includes ten memory readings and 120 timed shortcut transitions after warmup. The timer ends once 60 sampled pixels in the relevant region change by at least 16 in the blue channel. Build 206 met the combined median and memory targets for these runs. The sidebar median was slower in both comparisons. Build 201 missed the combined latency target.

The GPU is shared. I recorded its overall busy percentage once per second during the 206 comparison. It ranged from 44% to 54% for T3 and from 40% to 97% for G3. During G3 sampling it reached at least 95% in 13 of 65 readings. The samples include other processes. The 201 run has no matching GPU load records. The differences between runs cannot be attributed solely to the code changes. These figures exclude time to finish drawing animations, active generation, long conversations, other screens and macOS. Feature coverage differs.

Recalculate the [201](gpu-review-6) and [206](gpu-review-6-final) readings with `python3 benchmarks/report.py benchmarks/gpu-review-6 benchmarks/gpu-review-6-final`. The Linux distribution executable hashes are `258aa0ef42d851991f31f167437304ada16ad240975e664a943de7f05ae9dc53` for 201 and `62c7e87b9508bdebb99e44ab2e03d1b53a6a5f327d46d6a3676f61b3e98bbf7f` for 206.

## December 14 tab selection, settings and contrast

The [build 149 measurements](gpu-review-5-final) use the desktop extracted from the Debian package. Its SHA-256 is `962df4e5fb221daa1725ce4f8057f45ca057e8497cce103c6babfcad0f397b3e`. Recalculate with `python3 benchmarks/report.py benchmarks/gpu-review-5-final`.

| AMD graphics, one completed reply | T3 Code | G3 Code | Reduction |
| --- | ---: | ---: | ---: |
| Idle process-tree PSS, MiB | 530.28 | 71.70 | 86.48% |
| Palette median, ms | 121.61 | 27.00 | 77.80% |
| Settings median, ms | 68.99 | 25.57 | 62.94% |
| Sidebar median, ms | 42.52 | 17.55 | 58.73% |
| Combined median, ms | 69.89 | 17.78 | 74.56% |
| Combined p95, ms | 139.96 | 44.66 | 68.09% |

The reference and G3 each ran alone on the same 1440 × 900 AMD Xwayland display. Each 1100 × 780 window showed Ready Reply, with Codex signed out and Supervised access. The reply punctuation and access badge differed. Graphics engine counters rose in both runs. The first native sampler stopped after 35 of 69 pairs. I excluded that whole attempt and relaunched G3 for the complete run. T3 was open longer before measurement. Both samples include ten memory readings and 120 shortcut transitions after warmup. The figures cover time to first visible change in these three controls. They exclude full animation, typing, streaming, other screens, and macOS. The native implementation still has feature gaps.

## December 14 file explorer and keyboard review

The [build 140 samples](gpu-review-5) use the desktop extracted from a Linux distribution package. Its SHA-256 is `f4b640580f46e277661c3dfec1017b297e92d27f6727d9670bf49bac860f60dc`. This build predates the subsequent changes to range selection, contrast and backdrop blur. Recalculate with `python3 benchmarks/report.py benchmarks/gpu-review-5`.

| AMD graphics, one completed reply | T3 Code | G3 Code | Reduction |
| --- | ---: | ---: | ---: |
| Idle process-tree PSS, MiB | 429.25 | 70.15 | 83.66% |
| Palette median, ms | 120.22 | 20.41 | 83.02% |
| Settings median, ms | 55.31 | 19.95 | 63.94% |
| Sidebar median, ms | 31.33 | 10.53 | 66.38% |
| Combined median, ms | 55.51 | 17.47 | 68.53% |
| Combined p95, ms | 251.92 | 25.36 | 89.93% |

Both apps ran on the same headless AMD Xwayland display at 1440 × 900 in 1100 × 780 windows. Their graphics engine counters increased during the run. Both showed the Ready Reply conversation with a signed-out Codex and Supervised access. The reply punctuation differed and only T3 showed the explicit access override badge. Each app had ten memory samples and 120 timed transitions after warmup. Timing ends at the first visible change. These results meet both targets on this particular Linux workload. They do not measure full animations, typing, generation, macOS performance or an implementation with all upstream features.

## December 14 branch comparisons and tab restoration

The [build 122 samples](gpu-review-4-details) use the Linux distribution binary extracted from the Debian package. Its SHA-256 is `67fed46c14f28f497eea155c577fd48950af670800745d9b3d664f260bb626c3`. Run `python3 benchmarks/report.py benchmarks/gpu-review-4-details` to reproduce these figures.

| AMD graphics, one completed reply | T3 Code | G3 Code | Reduction |
| --- | ---: | ---: | ---: |
| Idle process-tree PSS, MiB | 504.40 | 80.99 | 83.94% |
| Palette median, ms | 88.35 | 19.87 | 77.51% |
| Settings median, ms | 58.06 | 18.97 | 67.33% |
| Sidebar median, ms | 30.47 | 9.57 | 68.58% |
| Combined median, ms | 59.93 | 17.38 | 71.01% |
| Combined p95, ms | 103.56 | 24.46 | 76.38% |

Both 1100 × 780 desktops showed Ready Reply, a signed-out Codex and Supervised on the same 1440 × 900 headless Xwayland display. AMD graphics counters rose in each process. The response punctuation and the visibility of hover controls differed. I sampled each process tree ten times. After a timeout interrupted T3's first timing run, I repeated that entire run in the same window. The table uses the complete run only. Both apps recorded 23 open and close pairs for each shortcut. Discarding the first three pairs left 120 measured transitions per app. The two apps ran several hours apart. The measurement ends at the first visible change.

The 80% memory and 50% latency targets were met for this workload. The figures do not establish those gains for typing, streaming, large diffs, macOS or an implementation with all T3 features.

## December 14 sidebar search and keyboard review

The [build 83 samples](gpu-review-4-search) cover the desktop extracted from the Linux package, SHA-256 `bb8a7f7800d826dde8343a77b048366078c9ef627b8d5631bfedab2b91b5d288`. Recalculate with `python3 benchmarks/report.py benchmarks/gpu-review-4-search`. The original T3 measurements are the same reference run used for build 79.

| AMD graphics, one completed reply | T3 Code | G3 Code | Reduction |
| --- | ---: | ---: | ---: |
| Idle process-tree PSS, MiB | 504.72 | 72.32 | 85.67% |
| Palette median, ms | 81.86 | 18.38 | 77.54% |
| Settings median, ms | 53.63 | 18.86 | 64.83% |
| Sidebar median, ms | 30.82 | 8.44 | 72.63% |
| Combined median, ms | 45.97 | 18.01 | 60.82% |
| Combined p95, ms | 116.98 | 24.54 | 79.02% |

The two 1100 × 780 windows ran in sequence on a 1440 × 900 headless AMD Xwayland display under Openbox. Graphics engine counters rose in both apps. Both showed Ready Reply with Codex signed out and Supervised selected. Caret, punctuation and update status differed. We sampled memory ten times per app and measured 23 open and close pairs for each shortcut. We excluded the first three pairs for each, leaving 120 transitions per app. The timer stops at the first visible change. The sidebar alone improved 48.65% at the 95th percentile. The results cover this Linux workload only. They do not measure active generation, whole animations, hardware display latency or macOS. The two implementations also differ in feature coverage.

## December 14 import and project review

The [samples from build 79](gpu-review-4-final) cover a Linux distribution executable extracted from a Debian package, SHA-256 `528be47cc36db30032f99741ae9b78f8c8e7cef6e45c8e6a9b8d54a3ea5dc180`. Recalculate with `python3 benchmarks/report.py benchmarks/gpu-review-4-final`.

| AMD graphics, one completed reply | T3 Code | G3 Code | Reduction |
| --- | ---: | ---: | ---: |
| Idle process-tree PSS, MiB | 504.72 | 73.81 | 85.38% |
| Palette median, ms | 81.86 | 19.79 | 75.83% |
| Settings median, ms | 53.63 | 19.68 | 63.31% |
| Sidebar median, ms | 30.82 | 8.49 | 72.47% |
| Combined median, ms | 45.97 | 17.86 | 61.15% |
| Combined p95, ms | 116.98 | 24.97 | 78.65% |

The sessions used a 1440 × 900 headless AMD Xwayland display, Openbox and 1100 × 780 windows. Both showed the Ready Reply conversation with Codex signed out and Supervised selected. Graphics engine counters increased in both processes. Reply punctuation, caret and updater state differed. This measures idle memory and time to the first visible change for three shortcuts. The 95th percentile for the sidebar alone improved 48.14%. The results do not establish a speedup for typing, streaming, Git, a physical display or macOS.

## December 13 visual review

The [AMD samples](gpu-review-4) compare T3 Code 0.1.15 with an intermediate Linux distribution build extracted from a Debian package. Its executable SHA-256 is `10789fa49cc84412b2c8c3bee04306cb5ba57221ef4cf41cf57c607e3cb572e8`. This build predates later changes to sign-in, compact windows, settings and menus. Recalculate with `python3 benchmarks/report.py benchmarks/gpu-review-4`.

| AMD graphics, one completed reply | T3 Code | G3 Code | Reduction |
| --- | ---: | ---: | ---: |
| Idle process-tree PSS, MiB | 532.11 | 72.00 | 86.47% |
| Palette median, ms | 70.58 | 19.23 | 72.76% |
| Settings median, ms | 52.18 | 18.39 | 64.77% |
| Sidebar median, ms | 31.08 | 7.11 | 77.13% |
| Combined median, ms | 42.28 | 14.70 | 65.24% |
| Combined p95, ms | 101.46 | 24.77 | 75.59% |

Both applications ran in separate sessions on one headless AMD Xwayland display with Openbox. The display was 1440 × 900 and the windows were 1100 × 780. Graphics engine time increased in both apps. After taking ten idle memory samples, we opened and closed each surface 23 times per app, excluding the first three pairs. The timer stops at the first visible change. The same prompt was on screen in both apps. The provider state displayed in the composer, reply punctuation, settled history, and updater state differed. Activity, long conversations, authentication, background tasks, feature coverage, physical display latency and macOS performance are outside this comparison. An earlier software-rendering run missed the memory target.

## Manual review build 0.1.0-3

The [review build samples](gpu-review-3) use the Linux desktop extracted from a Debian package with SHA-256 `c1a72d7667ee6c940b68f71c11b93380b3848b6d82459d70e9e50d14d01eb33a` for the executable. The measurements include the updated modal background blur. Recalculate with `python3 benchmarks/report.py benchmarks/gpu-review-3`.

| AMD display, one completed reply | T3 Code | G3 Code | Reduction |
| --- | ---: | ---: | ---: |
| Idle process-tree PSS, MiB | 624.79 | 79.31 | 87.31% |
| Pooled median, ms | 107.24 | 16.87 | 84.27% |
| Pooled p95, ms | 215.49 | 56.63 | 73.72% |
| Command palette median, ms | 181.96 | 25.49 | 85.99% |
| Settings median, ms | 126.22 | 31.37 | 75.15% |
| Sidebar median, ms | 62.12 | 16.01 | 74.23% |

T3 ran first and exited before G3 launched. Both processes increased AMD graphics engine time on the same virtual display. We opened Ready Reply in each, with Astra Low and Supervised. The G3 reply includes an extra period. The two apps showed different ages, settled counts and permission chip visibility. We collected ten idle memory readings per app. The latency figures pool 20 opening and 20 closing actions per shortcut after discarding three warm-up pairs for each. There were no timeouts. Median open latency was 156.81 ms in T3 and 36.82 ms in G3. Median close latency was 84.90 and 10.40 ms respectively.

The targets were met for this workload. The measurements cover first visible change, exclude VRAM and do not address completed animations, large threads, sustained agent activity or macOS. Feature sets still differ. The absolute T3 baseline varies across sessions. The [intermediate review run](gpu-review) used the earlier executable `e2a4d33976014ad8d7ed6fff7e1db799ede977db3bb9440bea93a7291d6d1d42` before the blur pass, provider health and commit menu. Its G3 pooled median was 15.01 ms and p95 was 21.83 ms. Both were lower before these changes. The earlier December 13 comparison below used a faster T3 session.

## Earlier December 13 Linux package

The updated G3 executable has SHA-256 `ac25480a4062bf7d14a429de52103a0ac93f39ddc7912b66117a1ce96244eec5`. It ran from an extracted amd64 Debian package. Recalculate the [AMD](gpu-audit) and [software](software-audit) measurements with `python3 benchmarks/report.py benchmarks/gpu-audit benchmarks/software-audit`.

| Display and metric | T3 Code | G3 Code | Reduction |
| --- | ---: | ---: | ---: |
| AMD process-tree PSS, MiB | 641.50 | 72.29 | 88.73% |
| AMD median, ms | 51.60 | 14.27 | 72.34% |
| AMD p95, ms | 104.65 | 19.79 | 81.09% |
| AMD palette median, ms | 86.88 | 14.76 | 83.01% |
| AMD settings median, ms | 51.60 | 10.47 | 79.71% |
| AMD sidebar median, ms | 31.00 | 7.82 | 74.78% |
| Xvfb process-tree PSS, MiB | 799.95 | 146.27 | 81.71% |
| Xvfb median, ms | 105.67 | 14.81 | 85.98% |
| Xvfb p95, ms | 210.81 | 21.38 | 89.86% |
| Xvfb palette median, ms | 174.92 | 15.32 | 91.24% |
| Xvfb settings median, ms | 105.67 | 15.49 | 85.34% |
| Xvfb sidebar median, ms | 37.65 | 9.95 | 73.56% |

The comparison used one completed reply in each app. Each app ran alone on the measured display, T3 first. Before sampling, T3 was relaunched with the installed Codex profile so the model control worked. Both showed Astra Low and ran under Supervised permissions. G3 hid the permission label because it matched its default. The answer differed by a period. Other differences included ages, settled count and update status.

Memory is the median of ten idle process-tree proportional set size readings. For each of Ctrl+K, Ctrl+comma and Ctrl+B the benchmark measured 23 pairs of open and close actions. It omitted the first three pairs per shortcut as warm-ups. The pooled median describes the time until the first visible change over 120 transitions. All four data sets contain ten memory readings and all 69 pairs, including the AMD G3 run where the surrounding shell returned 143 after the last recorded sample. No sample timed out.

Both runs cleared 80% lower memory and 50% lower pooled median latency. This result applies only to the measured workload. Some slower interactions missed 50%. For instance the AMD settings p95 improved by 34.95%, from 67.20 ms to 43.71 ms. These results do not cover startup, sustained streaming, larger histories, file review, terminals, completed animations, VRAM or macOS. The two applications have different feature sets.

## Earlier Linux package with Auto-settle

The [AMD](gpu-isolated) and [software](software-settle) samples used the preceding Debian executable. Its SHA-256 is `9eb7927004f74b595ea9ec5f3ebaced3ee9c351586d965eb8869e8de8fde5b82`. Both runs used the same one-turn conversation and controls as the scheduled task build below. The demos differed in age labels, punctuation, settled count and update status. Each app ran separately, T3 first. The measurement took ten process-tree memory samples before timing the first visible change for 120 shortcut transitions per app, after warm-up. The memory figures use proportional set size (PSS), which splits the cost of shared pages between processes.

| Display and metric | T3 Code | G3 Code | Reduction |
| --- | ---: | ---: | ---: |
| AMD process-tree PSS, MiB | 856.74 | 67.92 | 92.07% |
| AMD median, ms | 51.08 | 9.47 | 81.46% |
| AMD p95, ms | 99.32 | 19.58 | 80.29% |
| AMD palette median, ms | 84.83 | 9.53 | 88.76% |
| AMD settings median, ms | 51.08 | 9.30 | 81.79% |
| AMD sidebar median, ms | 31.08 | 12.55 | 59.64% |
| Xvfb process-tree PSS, MiB | 773.63 | 137.11 | 82.28% |
| Xvfb median, ms | 104.24 | 14.51 | 86.08% |
| Xvfb p95, ms | 179.90 | 21.28 | 88.17% |
| Xvfb palette median, ms | 152.02 | 15.24 | 89.98% |
| Xvfb settings median, ms | 104.24 | 15.62 | 85.02% |
| Xvfb sidebar median, ms | 37.83 | 9.46 | 74.98% |

Run `python3 benchmarks/report.py benchmarks/gpu-isolated benchmarks/software-settle` to recalculate these results. Both displays met the requested 80% memory reduction and 50% pooled median latency reduction for this workload. Every individual shortcut median also cleared 50% in these two runs. On AMD, the sidebar p95 fell 49.05%, from 38.96 ms to 19.85 ms. The T3 process count and memory differed across runs, and small changes in the baseline can affect whether a result meets a target.

These comparisons cover one stationary conversation and three controls. They do not establish performance for an entire session, agent streaming, a long transcript, terminal or diff rendering, startup, completed animation, graphics memory or macOS. T3 Code includes features G3 lacks.

An [additional AMD pass](gpu-settle) had a second copy of each app open on another display for manual comparisons. Its respective memory readings of 622.68 and 49.78 MiB are affected by sharing between copies. The table uses a complete repeat with the other copies closed.

## Earlier Linux build with the scheduled task editor

The [AMD](gpu-scheduled) and [software](software-scheduled) recordings used the preceding distribution build. Its SHA-256 is `7754eaf98650dfc480a828ac0e4655b2b1012b3f926b26c75cb9fbdd656564ab`. Each app opened a scratch thread with one completed Codex reply and matching model, effort and permission controls. G3's reply included a period. Ages, update status and settled counts differed. T3 ran first, closed and then G3 started on the same display. Between runs, startup and warm-up times varied.

| Display and metric | T3 Code | G3 Code | Reduction |
| --- | ---: | ---: | ---: |
| AMD process-tree PSS, MiB | 698.28 | 68.18 | 90.24% |
| AMD median, ms | 56.55 | 9.51 | 83.18% |
| AMD p95, ms | 101.35 | 19.96 | 80.31% |
| AMD palette median, ms | 85.94 | 9.93 | 88.45% |
| AMD settings median, ms | 56.49 | 9.34 | 83.47% |
| AMD sidebar median, ms | 31.25 | 7.07 | 77.36% |
| Xvfb process-tree PSS, MiB | 714.81 | 137.27 | 80.80% |
| Xvfb median, ms | 114.65 | 21.09 | 81.61% |
| Xvfb p95, ms | 223.18 | 47.97 | 78.51% |
| Xvfb palette median, ms | 150.80 | 16.11 | 89.32% |
| Xvfb settings median, ms | 114.09 | 32.79 | 71.26% |
| Xvfb sidebar median, ms | 38.26 | 24.01 | 37.26% |

Each run measured ten idle process-tree PSS readings **before** timing 23 open/close pairs each for Ctrl+K, Ctrl+comma and Ctrl+B. The first three pairs for each shortcut are warm-ups. The remaining 120 transitions per app measure time to the first visible change. Run `python3 benchmarks/report.py benchmarks/gpu-scheduled benchmarks/software-scheduled` for all percentiles by control.

Both display setups met the 80% memory reduction and 50% pooled median latency reduction thresholds on this workload. The Xvfb sidebar alone improved by 37.26%, below the 50% target. The desktop is incomplete. These numbers do not measure VRAM, startup, full animation time, long conversations, active agent output, file or diff rendering, or macOS. Earlier builds sometimes missed the memory target.

## Earlier build with side chat controls and voice playback

The [AMD](gpu-card) and [software](software-card) recordings used the same one-turn workload before the scheduled task editor and worktree changes. The distribution binary SHA-256 is `0e19d42b2b23ecfb3b6dcf9557ef17fadd0b5d6bbc777bfd9f78b76387b22a1f`. The AMD sidebar p95 dropped 49.96% even though each median cleared 50%.

| Display and metric | T3 Code | G3 Code | Reduction |
| --- | ---: | ---: | ---: |
| AMD process-tree PSS, MiB | 721.47 | 63.87 | 91.15% |
| AMD median, ms | 53.60 | 9.62 | 82.05% |
| AMD p95, ms | 99.48 | 19.71 | 80.18% |
| AMD palette median, ms | 83.87 | 9.93 | 88.16% |
| AMD settings median, ms | 51.42 | 9.40 | 81.71% |
| AMD sidebar median, ms | 30.66 | 7.32 | 76.11% |
| Xvfb process-tree PSS, MiB | 707.60 | 132.22 | 81.31% |
| Xvfb median, ms | 105.46 | 14.72 | 86.04% |
| Xvfb p95, ms | 178.12 | 21.33 | 88.03% |
| Xvfb palette median, ms | 145.52 | 15.40 | 89.42% |
| Xvfb settings median, ms | 105.46 | 15.87 | 84.95% |
| Xvfb sidebar median, ms | 36.75 | 9.41 | 74.40% |

Run `python3 benchmarks/report.py benchmarks/gpu-card benchmarks/software-card` for these samples.

## Earlier Linux build with file tabs and Markdown preview

The [AMD](gpu-reader) and [software](software-reader) samples used a previous distribution executable. Its SHA-256 is `bbd2a18a1dcc934e1f6e46428a4b5ecd040d7c5a8761bbf5614c4ae695b91492`. Each app showed a completed Codex turn with the same model, effort and permission controls. The reply punctuation, ages, update badge and number of settled threads differed. Each run covered 120 transitions and ten memory readings per app. T3 ran first on each display. The AMD timing process was terminated during the first attempt, after 14 of the 23 sidebar shortcut pairs in T3. The table uses a complete second run from the beginning in the same session. The software run started fresh.

| Display and metric | T3 Code | G3 Code | Reduction |
| --- | ---: | ---: | ---: |
| AMD process-tree PSS, MiB | 661.73 | 62.39 | 90.57% |
| AMD median, ms | 52.59 | 9.12 | 82.66% |
| AMD p95, ms | 98.00 | 19.61 | 79.99% |
| AMD palette median, ms | 86.42 | 9.33 | 89.21% |
| AMD settings median, ms | 52.59 | 9.31 | 82.30% |
| AMD sidebar median, ms | 30.79 | 6.43 | 79.11% |
| Xvfb process-tree PSS, MiB | 688.45 | 128.50 | 81.34% |
| Xvfb median, ms | 106.35 | 14.84 | 86.05% |
| Xvfb p95, ms | 184.05 | 21.10 | 88.54% |
| Xvfb palette median, ms | 157.15 | 14.64 | 90.68% |
| Xvfb settings median, ms | 106.35 | 15.10 | 85.80% |
| Xvfb sidebar median, ms | 37.22 | 9.28 | 75.06% |

Both runs cleared the 80% memory and 50% median latency reduction targets for these three shortcuts. The software memory margin was 1.34 percentage points. The preceding package missed that target on the same machine. No product-wide guarantee follows from either result.

Run `python3 benchmarks/report.py benchmarks/gpu-reader benchmarks/software-reader` to recompute the figures, including the p95 for each control. The threshold comparisons use the pooled median for the time to the first visible change and median process-tree PSS. Individual controls and percentiles can differ. For example, the AMD sidebar p95 fell from 38.82 to 20.07 ms, a 48.28% reduction. These runs covered the palette, settings and sidebar in a stationary conversation. Rendering a file or large conversation, streaming, startup, hardware memory and macOS were outside this workload.

## Previous build with sidebar customization

The [AMD](gpu-sidebar) and [software](software-sidebar) runs below used the previous package, before the file tab and Markdown changes. The software memory reduction missed the 80% target by 0.07 percentage points.

| Display and metric | T3 Code | G3 Code | Reduction |
| --- | ---: | ---: | ---: |
| AMD process-tree PSS, MiB | 666.41 | 69.75 | 89.53% |
| AMD median, ms | 53.89 | 9.20 | 82.93% |
| AMD p95, ms | 97.87 | 19.90 | 79.66% |
| Xvfb process-tree PSS, MiB | 673.54 | 135.21 | 79.93% |
| Xvfb median, ms | 106.31 | 14.93 | 85.96% |
| Xvfb p95, ms | 181.38 | 20.31 | 88.81% |

Run `python3 benchmarks/report.py benchmarks/gpu-sidebar benchmarks/software-sidebar` for those samples.

## Earlier packaged Linux build with an existing conversation

The [AMD](gpu-packaged) and [software-rendered](software-packaged) runs used the desktop binary in an earlier Debian package. For each run both apps started fresh on the same display. Each opened a scratch conversation with one completed Codex reply. The model and controls were visible. Screens differed in punctuation, elapsed time and update status. Measurements ran sequentially with T3 first. The host was shared with other processes, including unrelated builds during the AMD pass.

| Display and metric | T3 Code | G3 Code | Reduction |
| --- | ---: | ---: | ---: |
| AMD process-tree PSS, MiB | 672.71 | 64.61 | 90.40% |
| AMD median, ms | 104.96 | 17.98 | 82.87% |
| AMD p95, ms | 163.54 | 25.62 | 84.33% |
| AMD palette median, ms | 141.49 | 18.66 | 86.82% |
| AMD settings median, ms | 110.64 | 17.06 | 84.58% |
| AMD sidebar median, ms | 49.76 | 17.71 | 64.40% |
| Xvfb process-tree PSS, MiB | 702.72 | 128.57 | 81.70% |
| Xvfb median, ms | 105.84 | 14.75 | 86.06% |
| Xvfb p95, ms | 177.48 | 21.96 | 87.62% |
| Xvfb palette median, ms | 136.10 | 15.53 | 88.59% |
| Xvfb settings median, ms | 105.84 | 14.98 | 85.85% |
| Xvfb sidebar median, ms | 38.65 | 9.41 | 75.65% |

Both displays passed the requested reductions on this workload. The software result is sensitive to how the apps are started. The previous comparison below missed the memory target, with a substantially smaller T3 process tree. G3 itself used more memory in this software run than it did in that comparison. These measurements do not establish an improvement for every interaction or for identical feature sets.

Run `python3 benchmarks/report.py benchmarks/gpu-packaged benchmarks/software-packaged` to recompute the table.

## Earlier builds with an existing conversation

Both applications opened a scratch conversation with one real Codex reply. The prompt requested “Ready” without tools. The replies differed in punctuation, and the elapsed times and update badges differed. The apps were idle between shortcuts. No provider was streaming. The [previous AMD run](gpu-final) preceded the latest voice, panel and keyboard changes. The two earlier conversation passes predate changes to tooltips, shortcuts, attachments and project badges.

| Run and metric | T3 Code | G3 Code | Reduction |
| --- | ---: | ---: | ---: |
| Previous AMD process-tree PSS, MiB | 642.06 | 65.90 | 89.74% |
| Previous AMD median, ms | 61.97 | 14.40 | 76.76% |
| Previous AMD p95, ms | 103.83 | 20.40 | 80.35% |
| Previous AMD palette median, ms | 91.51 | 14.79 | 83.84% |
| Previous AMD settings median, ms | 56.83 | 14.79 | 73.99% |
| Previous AMD sidebar median, ms | 34.22 | 9.17 | 73.21% |
| [Earlier AMD](gpu-conversation) PSS, MiB | 660.22 | 66.77 | 89.89% |
| Earlier AMD median, ms | 52.21 | 8.66 | 83.41% |
| Earlier AMD p95, ms | 112.22 | 20.01 | 82.17% |
| [Software rendering](conversation) PSS, MiB | 417.65 | 118.14 | 71.71% |
| Software rendering median, ms | 111.41 | 14.38 | 87.09% |
| Software rendering p95, ms | 190.06 | 28.43 | 85.04% |

Both AMD passes cleared the requested 80% memory and 50% latency reductions for this workload. **The software pass missed the memory target.** T3 was already running in the software comparison, G3 was relaunched, and other builds were active during G3 sampling. Both AMD passes used fresh processes on the same headless hardware-accelerated display, with T3 measured first. The applications have different feature sets. The variation between runs is a reason to avoid treating the percentages as guarantees.

Run `python3 benchmarks/report.py benchmarks/gpu-final benchmarks/gpu-conversation benchmarks/conversation` to read all three sets of samples.

## Method

Each application was foregrounded in turn. The earlier empty-thread comparisons below used scratch conversations. In those earlier runs, the original had no enabled provider in its isolated profile. G3 had installed CLIs available but no agent running. Neither app was streaming or showing a terminal. The original stayed open for the first three software passes. G3 was relaunched for each build. The initial session had prior threads. The repeat and distribution passes began with empty data directories.

[latency.c](latency.c) uses XTest and a monotonic clock. It sends Ctrl+K, Ctrl+comma or Ctrl+B, then Escape for the two dialogs or Ctrl+B again for the sidebar. It polls an area of the window via XGetImage until at least 60 sampled pixels change by 16 levels in the blue channel. It allows 360 ms to settle before each key sequence. Each shortcut runs 23 pairs. Discarding the first three pairs gives 40 transitions per shortcut and 120 per app. The sidebar starts visible, so the first key hides it. The pooled median and nearest-rank p95 include both directions.

[memory.py](memory.py) samples the main process and all descendants using Linux smaps_rollup once per second for ten seconds. The early runs measured after the shortcuts and the latest runs measured before them. We report the median total proportional set size (PSS), counting shared pages proportionally. RSS counts shared pages repeatedly. Neither metric includes Xvfb or the window manager. The sampling tool uses non-interactive sudo for reading a sandboxed renderer's smaps only if the current user cannot read it. An unreadable process prevents a complete result.

The reduction is 100 × (1 − G3 / T3). Lower is better. This measures the first visible change, including compositor and sampling overhead. It cannot measure animation completion, sustained rendering, model response, startup, macOS, GPU memory or overall product speed. The apps differ in the number of features and amount of content rendered. These measurements apply to the specific workloads only.

## Reproduce

Install X11 development headers, libXtst, a C compiler, xdotool, Python and psutil. Open the two apps on an isolated X11 display. Set the DISPLAY environment variable, then run these commands once per app using its client window ID and a new output folder. Do not use the keyboard or mouse during sampling.

```sh
cc -O2 benchmarks/latency.c -o /tmp/g3-latency -lX11 -lXtst
mkdir -p /tmp/g3-samples
# Set app to original or native and window to its X11 client ID
xdotool windowactivate --sync "$window"
xdotool mousemove 1390 901
/tmp/g3-latency "$window" 23 > "/tmp/g3-samples/$app.csv"
python3 benchmarks/memory.py "$(xdotool getwindowpid "$window")" 10 > "/tmp/g3-samples/$app-memory.csv"
```

Run `python3 benchmarks/report.py benchmarks/initial benchmarks/repeat benchmarks/dist` from the repository root to summarize the retained samples. CSVs retain warm-ups. The first two passes used the regular release profile. The distribution profile sets size optimization, thin LTO and one code generation unit. Use `cargo build --workspace --locked --profile dist` and run `target/dist/g3code`.

## Earlier software-rendered builds

The initial release comparison measured 709.25 vs 140.10 MiB PSS (80.25% lower), and 102.25 vs 10.38 ms median latency (89.85% lower). After more features, the repeat release pass measured 726.03 vs 148.26 MiB PSS (79.58% lower), and 100.51 vs 10.97 ms median latency (89.08% lower). The repeat missed the requested 80% memory reduction.

The size-optimized distribution build achieved both thresholds on this workload.

| Metric | T3 Code | G3 Code dist | Reduction |
| --- | ---: | ---: | ---: |
| Process-tree PSS, MiB | 730.38 | 134.39 | 81.60% |
| Process-tree RSS, MiB | 1313.41 | 176.08 | 86.59% |
| All transitions, median ms | 102.83 | 11.84 | 88.49% |
| All transitions, p95 ms | 160.00 | 19.51 | 87.81% |
| Palette, median ms | 138.89 | 14.82 | 89.33% |
| Settings, median ms | 102.83 | 14.53 | 85.87% |
| Sidebar, median ms | 39.52 | 7.92 | 79.97% |


## Earlier distribution build with AMD graphics

Both apps ran on a fresh isolated display and fresh profiles. Weston used its headless OpenGL backend, with Xwayland DRI3 and Openbox. Weston reported AMD Radeon Graphics (Renoir). Linux DRM counters for the native process and the Electron GPU process both showed increasing graphics engine time on the amdgpu driver. The G3 process mapped the Radeon Vulkan driver. There was no physical monitor in the measurement path.

The [scratch session](gpu) used an empty conversation. For the [terminal session](gpu-visible-term) each app opened one terminal and ran `seq 1 5000`. Keyboard focus returned to the app while the terminal stayed visible. The terminal had finished printing before sampling. Both windows fit fully inside the display. The same three shortcuts, 120 retained transitions and ten memory samples per app were used in each comparison. The two apps were launched in the same session, then measured in sequence, T3 first. Separate G3 stability runs on Xvfb were active. PSS apportions shared pages across processes, including those unrelated to the two benchmark windows.

| Workload and metric | T3 Code | G3 Code | Reduction |
| --- | ---: | ---: | ---: |
| Scratch PSS, MiB | 687.56 | 67.11 | 90.24% |
| Scratch median, ms | 53.77 | 6.14 | 88.59% |
| Scratch p95, ms | 87.96 | 19.50 | 77.83% |
| Terminal PSS, MiB | 749.77 | 86.88 | 88.41% |
| Terminal median, ms | 54.16 | 7.58 | 86.01% |
| Terminal p95, ms | 89.89 | 19.81 | 77.96% |
| Terminal palette median, ms | 80.05 | 7.49 | 90.64% |
| Terminal settings median, ms | 51.80 | 7.62 | 85.29% |
| Terminal sidebar median, ms | 38.31 | 12.86 | 66.43% |

An [earlier terminal attempt](gpu-terminal) is retained separately. Part of the native window was below the display. Its 88.32% PSS and 85.90% median latency reductions are excluded from the table.

Run `python3 benchmarks/report.py benchmarks/gpu benchmarks/gpu-visible-term` for the full breakdown. The underlying application work differs because G3 implements a subset of T3. Neither result establishes an application-wide performance difference.


## Earlier stability observations

The standalone server and desktop were each sampled for twelve hours on Linux. The server started at 8,888 KiB RSS and ended at 5,044 KiB, peaking at 9,144 KiB. The desktop started at 179,892 KiB and ended at 88,540 KiB, peaking at 180,148 KiB. A second twelve-hour run used the earlier packaged binaries. The packaged desktop reached 185,140 KiB and ended at 86,556 KiB. These were process RSS observations, separate from the PSS comparisons. Neither run covered the revised interface. No macOS performance claim is made.
