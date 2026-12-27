# Benchmark pilot

Runs Molt, Codex and Freehand on the same ten tasks with the same model, and compares score, tokens and cost. This is a research tool. Nothing in this folder or in `examples/bench.rs` ships in the app, and a result here does not describe Molt's interactive behavior: commands run without review.

No live run has happened yet. The tasks and rules below were fixed first, so that the results cannot shape them.

| File | What it does |
| --- | --- |
| `examples/bench.rs` | Runs one task with Molt's own loop, prompt and OpenAI requests, in Full access. It refuses to start outside a container. |
| `bench/molt_agent.py` | Lets [Harbor](https://harborframework.com/docs) start that runner in a task container and collect the numbers. |
| `bench/pilot.py` | Rehearses the pilot, runs its 30 runs and prints the table. |
| `bench/gateway.py` | The relay that holds the key, counts tokens and enforces the spending cap ([issue 36](https://github.com/bluepe4u/Molt/issues/36)). |

## Prepare

You need Docker with about 25 GB of free disk space (an estimate, not measured) and [uv](https://docs.astral.sh/uv/). Run everything from the repository root.

Build the runner as one static file that works in any Linux image. Docker builds it for the computer's own processor type:

```sh
docker run --rm -v "$PWD":/src -w /src -e MOLT_REVISION="$(git rev-parse HEAD)" rust:1.100-alpine \
  cargo build --release --locked --no-default-features --example bench --target-dir target/bench
```

Rehearse a small task against a stand-in model. This uses a real container and Harbor, but no key and no money:

```sh
uv run --no-project --python 3.12 --with harbor==0.31.0 bench/molt_agent.py target/bench/release/examples/bench
```

It must end with `Rehearsal passed`. Then rehearse all three harnesses with the real relay, Harbor and containers. Only OpenAI is fake, so this too costs nothing. It installs Freehand and Codex as the pilot will:

```sh
uv run bench/pilot.py rehearse
```

It must end with `Rehearsal passed for all three`. Run both on the computer that will run the pilot, because they also prove that containers there can reach a server on the computer's loopback address.

### On a Mac with an external SSD

Running from a folder on the SSD moves the job files there, but Docker's images and containers stay on the internal disk until you move them too.

1. **Format.** The SSD must be APFS, because Docker's disk image and Harbor's job folder need sparse files and Unix permissions, which exFAT lacks. `diskutil info /Volumes/<name>` shows the format. Formatting erases the disk. Do not use a Time Machine disk.
2. **Connection.** Use a USB 3 or Thunderbolt port and cable. A slow disk eats into the one-hour limit of all three harnesses.
3. **Docker.** In Docker Desktop, open **Settings → Resources → Advanced** and choose a folder on the SSD as the disk image location. Set the memory limit in the same visit. Applying restarts Docker and stops running containers. Never move the image in Finder.
4. **Files.** Clone Molt onto the SSD and run every command here from that clone. The runner, the tasks in `../terminal-bench` and Harbor's jobs in `target/bench/jobs` then all land on it. Docker Desktop shares `/Volumes` with containers by default.
5. **Rehearse** from there, with the commands above, before anything else.
6. **During the pilot,** keep the Mac on its charger with the lid open and the SSD connected. `bench/pilot.py` keeps it awake.
7. **Afterwards,** move Docker's disk image back before unplugging the SSD.

## The ten tasks

From [Terminal-Bench](https://github.com/harbor-framework/terminal-bench) 4.1.0, tag `v4.1.0`, commit `4070d6cef56a7d20cb5dc98d5e10ada88a6b9440`:

| # | Task | Category | Expert estimate |
| --- | --- | --- | --- |
| 1 | `retro-console-soc` | Hardware | 10 h |
| 2 | `vllm-deepseek-streaming` | ML | 2 h |
| 3 | `cargo-flight-dispatch` | Operations | 2.5 h |
| 4 | `foodstuff-beta-activity` | Science | 1.5 h |
| 5 | `photonic-waveguide-routing` | Software | 0.75 h |
| 6 | `risk-scorer-replay` | ML | 4 h |
| 7 | `production-planning` | Operations | 4 h |
| 8 | `roy-polymorph-cn` | Science | 3 h |
| 9 | `bun-sourcemap-leak` | Software | 1.5 h |
| 10 | `embedding-drift-monitor` | ML | 5 h |

A rule chose them, not a person's taste:

1. Keep the tasks that fit a laptop: no GPU, at most 2 CPUs and 4 GB of memory, one container, and no image tied to Intel processors. Leave out `music-harmony`, whose sheet music must be seen: Molt sends only text, and the relay refuses images. That leaves 20 of 66, none of them in Security or Media.
2. Go through the categories in alphabetical order and take the task with the shortest expert estimate from each. Repeat until there are ten.

Leaving out images hides something Molt cannot do and the other two can. The report must say so.

Shorter tasks were preferred on purpose. Freehand's authors report 29% to 35% for GPT-6 Sol on the full set, and ten tasks that everyone fails would show nothing. The scores are therefore **not comparable** with published Terminal-Bench scores.

**Check them first.** Before the first live run, run each task's own solution on the pilot computer with `uv run bench/pilot.py check`, which uses no model. It also builds the images, so that no run waits for them. If one fails there, put the next of these in its place in `bench/pilot.py`, check that one too and write down why: `fin-saccr-rwa`, `sound-change-cascade`, `mvcc-lsm-compaction`.

## The same conditions for all three

- **Model:** `gpt-6.2-sol` with `high` reasoning effort.
- **Time:** one hour per run, an eighth of what the tasks allow. That bounds the pilot at about ten hours, plus image builds and checks. The task texts say 28800 seconds, so every run gets the same two added sentences: the real limit, and that images are not accepted.
- **Load:** the three harnesses run the same task side by side, then the next task starts. Each container may use up to 4 GB of memory, so give Docker 12 GB if the computer allows it. With less, a container can run out of memory, which scoring rule 4 covers.
- **Once each:** no best of several attempts.
- **Relay:** one port per run. Molt sends no run name, so the port identifies it.
- **Web search off:** the relay refuses tools that OpenAI bills separately. Commands can still use the network inside the container, equally for all three.
- **Versions:** Harbor 0.31.0, Codex 0.180.0 and Freehand `6812004`. Record the Molt commit with the results.

Each harness otherwise keeps its normal behavior, and these differences belong in the report:

- Molt runs in Full access with the desktop's limit of 200 model calls per message. It streams, and it never retries a failed request.
- Codex streams and has its own retries.
- Freehand's adapter does not stream.

## Run

Get the tasks:

```sh
git clone --depth 1 --branch v4.1.0 https://github.com/harbor-framework/terminal-bench ../terminal-bench
```

Start the relay in its own terminal, with one run name per task and harness. It asks for the key at a hidden prompt and then writes one port per run to `ports.txt`. Its own instructions are at the top of `bench/gateway.py`:

```sh
uv run --no-project --python 3.12 bench/gateway.py --log ~/pilot.jsonl --cap 50 \
  --allow-host host.docker.internal $(uv run bench/pilot.py names) | tee target/bench/ports.txt
```

The cap is in dollars. Lower it by whatever other live tests have already spent.

The relay asks for the default service tier when a request names none, whatever the OpenAI project's settings say, and refuses any other tier. So never give Codex a fast mode or another service tier: its calls would be refused.

Run the pilot in a second terminal. It starts the three harnesses together on one task, then moves to the next, and prints each reward:

```sh
uv run bench/pilot.py run --ports target/bench/ports.txt --log ~/pilot.jsonl
uv run bench/pilot.py report --log ~/pilot.jsonl
```

- **Stopped halfway?** Start the relay again with the same names and the same log, then `run` again. Runs with a result are skipped. The relay picks new ports at every start.
- **A second attempt** under scoring rule 4: start the relay with the same log and only that run name plus `-2`, such as `cargo-flight-dispatch-molt-2`, then `run` again.
- **It stops by itself** when the relay stops, and when a run made no call or ended on HTTP 429. That happens when the spending cap is reached or OpenAI limits requests. Find out which before you `run` again.

The report follows the scoring rules below. It compares only the tasks that all three finished, and names the others. Money that the relay booked counts even for a run without a result.

The script gives Codex a placeholder key, because Codex insists on one. The relay drops it and adds the real key itself. Never put the real key in the environment.

Molt's runner also saves every request it makes, byte for byte, in the trial's `agent/molt/requests/` folder. Molt lets the model edit its own working context, and `history.json` shows the whole conversation, not what an edit left in it. Only these files show what each call was given, so keep them after a paid run.

Freehand gets no effort option, because Harbor 0.31.0 refuses it for that adapter. Its default is already `high`.

`rehearse` has passed on Linux, with a changed address for the relay. Codex 0.180.0 was already in the container's image there. In the pilot, Harbor installs it in each container over the network, which has not been tried.

On Linux, containers cannot reach the computer's loopback address, so the relay needs another way in there. The pilot computer is a Mac.

## Scoring

Fixed before the first live run. Changing any of it afterwards means starting again.

1. **Score:** the number of tasks, out of ten, where the task's own checks give a reward of exactly 1. Partial rewards count as 0.
2. **Tokens and cost:** from the relay's log only, for all three: uncached input, cached input, output and dollars. What a harness reports about itself is a cross-check.
3. **The files decide, not how the run ended.** Harbor also checks the task after a timeout, a crash, an invalid reply or a harness limit, for all three alike. If the checks pass, the task counts as solved, and the table says how the run ended. Tokens and cost of failed runs stay in the totals.
4. **One rerun, only for trouble outside the harness:** an error from OpenAI, the relay, Harbor or Docker, including a container that ran out of memory. Report both attempts. The second one counts for the score, and the cost of both is shown.
5. **If the spending cap stops the pilot,** only tasks that all three harnesses finished are compared. The report says which are missing. A run that made no call or ended on HTTP 429 is not finished, whether the cap or OpenAI refused the request, because the relay's log cannot tell the two apart. The cap can end the pilot early, because each request that OpenAI refuses stays booked at its highest possible cost, about $1.30 or more.
6. **Report** every run in one table: reward, tokens, cost, time and how it ended. Then the totals per harness, and cost per solved task.
7. **What it may claim:** ten tasks run once show direction and find problems. A difference of one or two solved tasks is noise. No public claim follows from this pilot.

Harbor marks a run that ended on a failed provider request as `ApiError`, and any other early end of Molt's runner as `NonZeroAgentExitCodeError`. The first may qualify for rule 4 and the second never does. Freehand reports no error to Harbor when a request is refused. So decide from the relay's log, not from Harbor's status: its totals count failed calls per run.

Task files, answers and transcripts stay in `target/`, which Git ignores. Do not commit them: the benchmark's authors ask that its content stays out of training data.
