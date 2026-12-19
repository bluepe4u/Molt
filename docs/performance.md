# Performance checks

## Website preview — desktop file length

The [0.7 workbench preview at 4e833cc](https://github.com/bluepe4u/Molt/tree/4e833cc096c4ef01ed313d646051406bba6c6727) is separate from this branch and is not a published release. On 2026-12-19, macOS 26.3.1 arm64, Rust 1.99.0, a clean source export built with `cargo build --release --locked --offline` produced a stripped `target/release/molt` of **8,943,856 bytes (8.53 MiB)** (`stat -f %z`). This is the native desktop file alone, without the capture fixture, provider CLIs, local servers or model weights. It does not measure download size, memory or CPU.

## Release size — measured

macOS 26.3.1, arm64, Rust 1.99.0, `cargo build --release --locked`, Freehand Desktop 0.1.5. File lengths, **not** compressed downloads:

| Component | Bytes |
| --- | ---: |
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

## Offline live conversation replay

On macOS arm64 run `python3 scripts/replay-macos.py` (Python 3.12+, Cargo with both lockfiles cached and Git history containing `45a0b78`). Temporary copies of the 0.2 baseline and current sources build release-profile test binaries. The harness injects 200 text entries, warms five frames at 810 × 580 logical pixels and schedules 12 synthetic fragments at 50 ms intervals, with the identical final answer at 600 ms. Both builds get 60 Hz frame opportunities from 33 ms to 800 ms. Only 0.5 receives intermediate text. First visibility is the first egui text shape intersecting the transcript clip, not display scanout. Five trials per build alternate order. Peak RSS is `/usr/bin/time -l` for the test process. No model, CLI, project, shell, renderer subprocess or external service participates in a trial.

| Desktop fixture | Median first visible (µs) | Median peak RSS (bytes) |
| --- | ---: | ---: |
| 0.2 `45a0b78` | 621,960 | 19,415,040 |
| 0.5 development | 54,374 | 20,348,928 |

This tests delivery to a simulated UI with a deliberately delayed terminal event, **not** faster inference. The newer fixture used **933,888 more bytes** of peak RSS at the median. It neither measures real desktop memory nor establishes a CPU or RAM win.

## Matched desktop idle trials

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

Target lower mean CPU and RAM under matched idle conditions on each platform, **and** report matched active workloads separately. For active trials fix provider/model, task, project snapshot, expected outputs and decision times. Record total CPU seconds, wall time and peak summed RSS, including short-lived CLI and shell descendants. Use an OS process trace for those trials, not the stable-PID idle sampler. No paid task or Windows/Linux benchmark has been run here.
