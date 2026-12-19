# Performance checks

## Website preview — desktop file length

The [0.7 workbench preview at 4e833cc](https://github.com/bluepe4u/Molt/tree/4e833cc096c4ef01ed313d646051406bba6c6727) predates the cursor fix and is not a published release. On 2026-12-19, macOS 26.3.1 arm64, Rust 1.99.0, a clean source export built with `cargo build --release --locked --offline` produced a stripped `target/release/molt` of **8,943,856 bytes (8.53 MiB)** (`stat -f %z`). This is the native desktop file alone, without the capture fixture, provider CLIs, local servers or model weights. It does not measure download size, memory or CPU.

## 0.8 macOS qualification — separate from 0.7 results

[Hosted Mac, both orders](https://github.com/bluepe4u/Molt/actions/runs/50461725065/job/155702612021): macOS 26.7.3 arm64, release build of the published [Pip revision](https://github.com/bluepe4u/Molt/commit/857d726), with only initial dimensions adjusted to 900 × 640 for comparison. This is **not** the later working tree or a signed release. The [QA sampler](https://github.com/bluepe4u/Molt/blob/882ff1e/scripts/qualification/idle.py) checked visible window sizes, fresh profiles, an empty folder and stable PID sets, including Freehand’s detached service. Each launch had 15 s warmup and 31 one-second snapshots. CPU is cumulative process CPU time / elapsed time, as a percentage of one core. RSS is summed across processes and can double-count shared pages.

| Launch | Desktop | Processes | Elapsed s | Mean RSS MiB | Peak RSS MiB | CPU s | One core |
|---|---|---:|---:|---:|---:|---:|---:|
| 1A | Freehand 0.1.5 | 5 | 30.037 | 445.87 | 465.70 | 0.80280 | 2.673% |
| 1B | Molt | 1 | 30.060 | 120.85 | 120.92 | 0.00773 | 0.026% |
| 2A | Molt | 1 | 30.020 | 116.58 | 116.62 | 0.00192 | 0.006% |
| 2B | Freehand 0.1.5 | 5 | 30.179 | 511.34 | 514.70 | 0.77681 | 2.574% |

The equal-sample mean RSS was approximately **118.72 MiB for Molt vs 478.61 MiB for Freehand** (75.2% lower). Combined CPU seconds / combined elapsed seconds were **0.016% vs 2.623%**. Both idle orders completed. The overall run failed later during a separate Molt-only Ollama 0.40.22 `/api/version` timeout; no active results were taken from that step. Do not infer active resource savings from an idle result.

**[Synthetic active retry](https://github.com/bluepe4u/Molt/actions/runs/50462464963/job/155704955634)** — Molt only, same public desktop source on a fresh hosted Mac. [QA configuration](https://github.com/bluepe4u/Molt/tree/1f92db0) pinned checksum-verified Ollama 0.35.1, used the generated model and increased only the version probe timeout from 15 to 90 seconds. These two changes do not isolate a cause of the earlier timeout. The first turn was excluded. All five measured turns passed exact-answer verification and reported 502 input and 63 output tokens.

| Metric | Median | Observed range |
|---|---:|---:|
| First preview update | 102.75 ms | 91.02–112.47 ms |
| Answer wall time | 1.449 s | 0.981–2.204 s |
| Total CPU time | 3.806 s | 2.635–4.894 s |
| Sampled peak RSS | 220.38 MiB | 219.97–220.92 MiB |

The [workload](../scripts/active-macos.py) accounts for the desktop, isolated server, runner and `curl` child. CPU is summed across processes and cores; RSS is sampled, not an allocation maximum. This is not a matched active comparison with Freehand or the earlier physical M2 Pro trial. No production model or paid account was used.

## Release size — measured

macOS 26.3.1, arm64, Rust 1.99.0, `cargo build --release --locked`, Freehand Desktop 0.1.5. File lengths, **not** compressed downloads:

| Component | Bytes |
| --- | ---: |
| Molt 0.7.0 development (theme fix, default window) | 8,943,920 |
| Molt 0.7.0 development `4e833cc` (pre-fix desktop, default window) | 8,943,856 |
| Molt 0.5.0 with native API streaming and transcript polish | 8,497,168 |
| Molt 0.5.0 desktop with live previews and recovery | 8,462,800 |
| Molt 0.4.0 desktop with CLI API-equivalent reporting | 8,275,392 |
| Molt 0.4.0 headless with CLI API-equivalent reporting | 3,445,200 |
| Molt 0.4.0 desktop with direct HTTPS and native key storage | 8,258,160 |
| Molt 0.4.0 headless with direct HTTPS | 3,444,576 |
| Molt 0.4.0 desktop with native gateway protocols | 6,051,712 |
| Molt 0.4.0 headless example (no desktop feature) | 1,049,760 |
| Molt 0.3.0 desktop and independent harness | 5,863,504 |
| Molt 0.3.0 headless example (separate host, no desktop feature) | 894,480 |
| Molt 0.2.0 confirmed workflows and ChatGPT settings | 5,687,008 |
| Molt 0.2.0 grouped picker, Fable review and Codex | 5,653,808 |
| Molt 0.2.0 model picker and composer | 5,552,848 |
| Molt 0.2.0 UI polish pass | 5,536,336 |
| Molt 0.2.0 reference UI pass (UI, fonts, workbench and harness) | 5,503,024 |
| Molt 0.2.0 before the reference UI pass | 5,389,008 |
| Molt 0.1.0 native executable (previous milestone) | 4,977,552 |
| Freehand launcher stub | 52,560 |
| Freehand bundled agent executable | 14,261,520 |
| Freehand Electron framework executable | 207,568,272 |
| Claude Code 2.1.332, separate user installation | 383,795,280 |
| Codex CLI 0.178.0, separate executable | 294,045,600 |

The separate terminal example (0.85 MiB in 0.3, 1.00 MiB with gateway-only 0.4, 3.29 MiB with direct HTTPS) was built with `cargo build --release --locked --no-default-features --example headless`. It has no window, desktop store or Git workbench and is not a like-for-like desktop comparison. The 0.3 smoke test used a synthetic `curl` shim. The 0.4 smoke test used a temporary HTTP listener and the actual `curl` client. Neither used a live model. Account for `curl`, the gateway and any local inference workers in active trials; none is bundled.

The 5.59 MiB 0.3 client is smaller than Freehand’s agent alone. It is **not** smaller than the launcher stub. The installed Freehand `.app` occupied 332,992 KiB (`du -sk`). Molt needs no app bundle here, but a new installation of Claude Code adds significant disk use. These measurements do not show a smaller combined install for someone without the CLI. The optional local servers and their model weights are separate installations, not included here. Include the selected server and its workers during active trials.

## Desktop qualification — 0.7 development

The initial run tested desktop source [`4e833cc`](https://github.com/bluepe4u/Molt/commit/4e833cc) against Microsoft [Freehand Desktop 0.1.5](https://github.com/microsoft/FreeHand/releases/tag/v0.1.5). The [qualification scripts](https://github.com/bluepe4u/Molt/tree/61a62d4/scripts/qualification) and [runner setup](https://github.com/bluepe4u/Molt/blob/61a62d4/.github/workflows/ci.yml) are isolated from the app and normal build workflow. [Native build checks](https://github.com/bluepe4u/Molt/actions/runs/50444763753) and [interactive checks and measurements](https://github.com/bluepe4u/Molt/actions/runs/50446831213) are distinct.

### Window interactions

**Passed on macOS, Windows and Linux**, including an actual browser request on each (headless Chrome on Linux). A separate [X11 smoke test](../scripts/smoke-x11.py) exercised the unmodified Linux release under Openbox: type a draft, switch with Ctrl+3, type into Terminal, quit with Alt+F4 and verify the saved draft excludes terminal input.

The test driver ran a separate native window, starting at 810 × 580 and resizing to 900 × 640. It injected egui events at the input boundary, targeting labels in actual rendered layouts. It used an empty project and temporary home, no model and no live user data. It checked the terminal shortcut, literal folder/script review, cancel, repeated review, one-shot launch, line input and displayed response, interrupt, Stop, local browser preview, quitting with a live job, child exit and absence of the input marker in saved JSON. A loopback HTTP listener checked browser arrival separately from the emitted URL. This is automated interaction, not manual sign-off on keyboard layouts, accessibility or physical displays.

On Windows, an initial [PowerShell `Start-Sleep` trial](https://github.com/bluepe4u/Molt/actions/runs/50446385064/job/155654303869) was still live 18 seconds after Interrupt. The follow-up ConPTY fixture set `TreatControlCAsInput` and exited with status 42 only on character 3. It passed, as did Stop and quit. This demonstrates **delivery**, not that every foreground command will terminate on Ctrl+C. Use Stop for supervised job termination. The [Windows Server 2025 runner](https://github.com/bluepe4u/Molt/actions/runs/50446831213/job/155655701116) used Mesa software GL. There is no native Windows Freehand 0.1.5 desktop to compare; WSL is not a substitute.

### Matched measurements

Each pair ran sequentially on one fresh GitHub-hosted VM, one visible desktop at a time, same empty project, separate homes and Freehand profiles, opposite order for the second pair. Release builds only, no interaction driver. The reference archives were SHA-256 checked. After 15 seconds of warmup per launch, 31 snapshots at one-second intervals recorded summed resident bytes and cumulative user + system CPU time. Count the foreground process, descendants and the dedicated Freehand service (from the temporary profile); the repeat sampler also checks for detached helpers under the reference installation. Reject bad geometry, changing PID sets, zero RSS or decreasing CPU counters. No inference, CLI, shell command or project indexing workload was requested.

Means use all RSS samples, peaks are sampled maxima, and CPU is the change in summed process times divided by elapsed wall time (100% = one core). Summed RSS may count shared pages more than once. A zero CPU delta means below counter resolution. These virtual displays do not predict a physical GPU’s performance. Each row combines both launch orders. Compare apps within one host and workload, not different operating systems.

| Host / workload | Desktop | PIDs | Seconds | Mean RSS MiB | Peak RSS MiB | CPU seconds | One core |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| [Mac A · idle](https://github.com/bluepe4u/Molt/actions/runs/50446385064/job/155654303833) | Freehand | 5 | 60.188 | 485.60 | 522.39 | 1.759 | 2.92% |
| Mac A · idle | Molt | 1 | 60.248 | 121.26 | 121.33 | 6.076 | 10.08% |
| [Mac B · idle](https://github.com/bluepe4u/Molt/actions/runs/50446831213/job/155655701359) | Freehand | 5 | 60.378 | 505.73 | 518.69 | 1.332 | 2.21% |
| Mac B · idle | Molt | 1 | 60.194 | 121.15 | 123.88 | 5.979 | 9.93% |
| [Linux · idle](https://github.com/bluepe4u/Molt/actions/runs/50446831213/job/155655701389) | Freehand | 8 | 60.023 | 878.64 | 904.74 | 2.770 | 4.61% |
| Linux · idle | Molt | 1 | 60.006 | 136.49 | 136.53 | below resolution | below resolution |
| Linux · resize | Freehand | 8 | 60.032 | 872.99 | 886.14 | 4.850 | 8.08% |
| Linux · resize | Molt | 1 | 60.014 | 135.64 | 136.53 | 1.500 | 2.50% |

**macOS 26.7.3 arm64:** both windows were 900 × 640 (CoreGraphics). The runner clipped a requested 1280 × 840 Freehand window to 1024 × 677; that attempt was rejected. The measured Mac build changed only Molt’s initial dimensions. Mac A used the [earlier sampler](https://github.com/bluepe4u/Molt/blob/ff030aa/scripts/qualification/idle.py); both counted the same five Freehand processes. Molt averaged 75–76% less RSS but **failed the lower idle CPU target** on both hosts. A [separate diagnostic](https://github.com/bluepe4u/Molt/actions/runs/50447360501/job/155657388865) counted 45 calls to the native update path over approximately 20 seconds after warmup, with `ps` CPU time increasing from 4.64 to 6.63 seconds. The following retest isolates the timer and supersedes this CPU result.

**Ubuntu 26.04.1 x86-64:** X11 under Xvfb (1600 × 1000, 24 bit). Stock 1280 × 840 windows. After each idle interval, `xdotool` alternated between 900 × 640 and 1280 × 840 once a second for 30 seconds, verifying the X11 window ID and dimensions at each sample. Molt averaged 84.5% less summed RSS in both workloads. Idle CPU was below resolution; resizing took 1.50 CPU seconds against Freehand’s 4.85. This measures window redraw, **not** generation or tool use. The X server, sampler and input driver are not app descendants. The first Linux attempt was excluded: `libxkbcommon-x11.so` was missing and Molt failed to launch. No single-app result from that attempt enters the comparison.

### Idle retest — selected theme pinned

A light system appearance reported after startup selected egui’s unstyled light visual set. The focused composer then scheduled periodic redraws from `text_selection/visuals.rs` for its blinking cursor. Molt now selects its saved theme before installing its custom visuals. The regression test checks the focused window with both app appearances and changing or missing system appearances. No timer throttling or input filtering was added.

**[Hosted Mac retest](https://github.com/bluepe4u/Molt/actions/runs/50448266486/job/155660275694)** (macOS 26.7.3 arm64, same Mac B method, both launch orders, 900 × 640):

| Desktop | PIDs | Seconds | Mean RSS MiB | Peak RSS MiB | CPU seconds | One core |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Freehand 0.1.5 | 5 | 60.250 | 494.00 | 517.70 | 1.76177 | 2.924% |
| Molt 0.7 development | 1 | 60.167 | 108.27 | 118.12 | 0.01030 | 0.017% |

The independent pass counter stayed at 76 for 20 seconds after warmup (zero updates, formerly 45). The lower idle CPU and RSS goals passed **on this runner**, not necessarily on every Mac.

**Physical Mac observations:** Apple M2 Pro, macOS 26.3.1, arm64. To reproduce the light-theme path without changing the machine’s dark appearance, disposable release builds supplied `Theme::Light` through eframe’s input hook and logged each update. A separate launch used the unmodified release and actual OS appearance. Each window used its own empty project and home, 12 seconds of warmup, verified CoreGraphics bounds and 31 one-second `ps` observations. Only the launched Molt process was present in its tree. These are local observations, **not a matched Freehand trial**: the Mac also hosted the live Freehand development session, which was excluded.

| Build / appearance | Size | Elapsed s | Updates | Mean RSS MiB | Sampled peak MiB | CPU s | One core |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Before / light input | 900 × 640 | 30.021 | 383 | 91.86 | 99.70 | 0.31 | 1.03% |
| Fixed / light input | 900 × 640 | 30.021 | 9 | 89.59 | 113.53 | 0.02 | 0.067% |
| Fixed / light input | 900 × 640 | 30.017 | 0 | 102.38 | 117.19 | <0.01 | below resolution |
| Fixed / native dark | 1280 × 840 | 30.020 | not instrumented | 75.24 | 81.05 | <0.01 | below resolution |

The reverse-order baseline and a retry lost focus and were excluded. There is only one usable physical baseline. Update counts are not OS interrupt counts. The trace no longer showed the repeating caret cause; normal window events can still redraw Molt. Do not infer a local RAM improvement from these figures.

### Reproducible active inference — physical Apple Silicon

With macOS, Python 3.12+, Cargo dependencies already cached, `curl` and the `ollama` executable installed, run from the repository root:

```sh
python3 scripts/active-macos.py
```

Leave the test window untouched. Run one instance at a time. No login, downloaded weights or running Ollama service is needed. [The generator](../scripts/fixtures/model.py) constructs a deterministic one-layer 288,544-byte GGUF from scratch (SHA-256 `6a6e9b2b468d26fbc9cb138407733e02f489eeaeb023b62fc96e138c5deaf3b7`). The benchmark starts cloud-disabled Ollama with an empty model directory on an ephemeral loopback port. It checks the compiled endpoint and the listener’s owner before importing. Only a temporary source copy has the port override and [test driver](../scripts/fixtures/active.rs); the production desktop has no automatic submission path. Build artifacts are cached separately in `target/active-fixture/`.

- One excluded warmup, then five warm turns one second apart, each in a fresh Plan session in the same 900 × 640 release-profile desktop. Reduced motion, one empty project, one resident runner, one fixed model, temperature 0, seed 7, 4,096 context, maximum 80 generated tokens. The ordinary runtime envelope is included. No tools, prompts from the user, decisions or project files. Task: `Return the offline calibration sequence. No tools.` Expected: `ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789` and a clean stop (63 evaluated output tokens including EOS).
- Each measured turn must have an intermediate preview, one exact accepted answer and no outstanding approval. Times run from submission to the first update that consumes preview text and the update that accepts the final answer. These are UI update timings, **not** scanout or provider time to first token.
- The macOS sampler reads `proc_pid_rusage` and `proc_listchildpids` around each turn. It sums CPU deltas for the desktop, server and resident model worker, including cumulative reaped-child time for `curl`, and converts Mach ticks with `mach_timebase_info`. More than one core can work at once. Peak RSS is the largest simultaneous sum sampled at roughly 5 ms intervals, including the live `curl` client. Missed clients, unexpected process changes and invalid output fail the run. Shorter peaks and GPU allocation are not measured. The sampler and build are excluded.

**Observed on Apple M2 Pro, macOS 26.3.1, Ollama 0.35.1:** two independent launches with different ports and temporary homes. All ten measured turns returned 502 reported input tokens, 63 output tokens and the exact sequence. Each row is the median of five turns. CPU sums concurrent processes and can exceed wall time.

| Batch | First preview ms | Final answer ms | CPU ms | Sampled peak RSS MiB |
| --- | ---: | ---: | ---: | ---: |
| 1 | 46.368 | 100.267 | 275.821 | 235.95 |
| 2 | 51.149 | 102.713 | 299.458 | 238.61 |

Two early synthetic setup requests reached the stock local Ollama port and returned 404 because Cargo reused the production adapter. These were excluded. The final script uses a separate target directory, makes the private port a build dependency and refuses to launch if the binary has the default chat endpoint. This is a Molt-only streaming regression workload, not a comparison against Freehand, an evaluation of model quality or a prediction of production coding latency.

## Offline live conversation replay

On macOS arm64 run `python3 scripts/replay-macos.py` (Python 3.12+, Cargo with both lockfiles cached and Git history containing `45a0b78`). Temporary copies of the 0.2 baseline and current sources build release-profile test binaries. The harness injects 200 text entries, warms five frames at 810 × 580 logical pixels and schedules 12 synthetic fragments at 50 ms intervals, with the identical final answer at 600 ms. Both builds get 60 Hz frame opportunities from 33 ms to 800 ms. Only 0.5 receives intermediate text. First visibility is the first egui text shape intersecting the transcript clip, not display scanout. Five trials per build alternate order. Peak RSS is `/usr/bin/time -l` for the test process. No model, CLI, project, shell, renderer subprocess or external service participates in a trial.

| Desktop fixture | Median first visible (µs) | Median peak RSS (bytes) |
| --- | ---: | ---: |
| 0.2 `45a0b78` | 621,960 | 19,415,040 |
| 0.5 development | 54,374 | 20,348,928 |

This tests delivery to a simulated UI with a deliberately delayed terminal event, **not** faster inference. The newer fixture used **933,888 more bytes** of peak RSS at the median. It neither measures real desktop memory nor establishes a CPU or RAM win.

## Matched desktop idle trials — 0.5

macOS 26.3.1 arm64, Molt 0.5.0 release with SSE, installed Freehand 0.1.5. Two fresh, isolated launches in opposite order, same empty project within each trial, separate temporary homes and Freehand service/profile. Both windows were visible at 1280 × 840 logical pixels (CoreGraphics bounds verified before and after), without interaction. Launches were 2.5 seconds apart with at least 11 seconds of warmup after the second launch. Each run used 31 `ps` samples one second apart. PID sets were stable, all RSS samples nonzero and cumulative CPU times monotonic.

| First launched | Desktop | Processes | Seconds | Mean RSS MiB | Peak RSS MiB | CPU seconds | One core |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Freehand | Freehand | 5 | 30.027 | 574.21 | 612.28 | 1.15 | 3.83% |
| Freehand | Molt | 1 | 30.027 | 124.73 | 133.98 | 0.00 | below resolution |
| Molt | Freehand | 5 | 30.063 | 463.54 | 499.48 | 2.30 | 7.65% |
| Molt | Molt | 1 | 30.063 | 83.95 | 85.08 | 0.00 | below resolution |

Freehand includes the main app, renderer, two helpers and the detached service from the **temporary profile**. Count only the launched roots and their descendants, not the separate active development instance. No CLI or model process was needed at idle. RSS can double-count shared pages. CPU uses the delta of summed `ps time` (0.01 s resolution), not smoothed `%cpu`; 0.00 is not a claim of zero work. These are matched idle **observations** on a development machine with other processes running, not active inference, a clean-host comparison or a cross-platform guarantee.

## CPU and memory — acceptance pending

The local Freehand instance was actively hosting development. The 0.1 Molt measurement window exited early, leaving zero RSS and a reset CPU counter. The sampler rejects these runs; neither is a valid idle baseline. The `idle_window_has_no_repaint_timer` test checks egui scheduling after startup, **not** OS CPU or memory.

### Reproduce an idle run on macOS

1. Build the release. Start only the installed Freehand app from `/Applications`, not a dev copy. Use an empty project, no active sessions, visible windows at the same scale and dimensions (Molt defaults to 1280 × 840 logical pixels). Allow Freehand to settle. Run from a separate terminal, not a Freehand task.
2. Run `python3 scripts/measure-macos.py`. Leave both windows open and untouched. The helper launches Molt with a temporary home and empty project folder, waits eight seconds for startup, then takes 31 snapshots at one-second intervals and closes only that Molt instance. It does not start Claude Code.
3. The script groups app processes by PID including descendants and Freehand’s detached service. It prints per-PID tuples (RSS in KiB, cumulative CPU seconds, `ps` CPU %) and reports mean and peak summed RSS plus CPU time divided by elapsed time (100% = one core). Summed RSS can double-count shared pages. `ps` percentages are a secondary, smoothed indicator. Reject changing PID sets, counter resets and interrupted runs. Repeat on a quiet host, alternating foreground order.

### Remaining release gates

Target lower mean CPU and RAM under matched idle conditions on each platform, **and** report matched active workloads separately. For active trials fix provider/model, task, project snapshot, expected outputs and decision times. Record total CPU seconds, wall time and peak summed RSS, including short-lived CLI and shell descendants. Use an OS process trace for those trials, not the stable-PID idle sampler. No paid task, matched inference workload or native Windows head-to-head benchmark has been run here.
