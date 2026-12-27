# /// script
# requires-python = "==3.12.*"
# dependencies = [
#     "harbor==0.31.0",
#     "freehand-ai @ git+https://github.com/microsoft/FreeHand@6812004f612c3814039ad331217360b39c3680c0",
# ]
# ///
"""Run the benchmark pilot on a Mac with Docker Desktop. bench/README.md has the rules.

    uv run bench/pilot.py rehearse              all three harnesses against a fake OpenAI
    uv run bench/pilot.py check [TASK ...]      each task's own solution, no model
    uv run bench/pilot.py names                 the 30 run names for the relay
    uv run bench/pilot.py run --ports FILE --log FILE    the runs named in FILE
    uv run bench/pilot.py report --log FILE     one table of every run

`run` skips every run that already has a result, so it can be started again. It never sees
the key: the relay runs in another terminal.
"""

import argparse
import contextlib
import http.client
import io
import json
import os
import re
import subprocess
import sys
import tempfile
import threading
from datetime import datetime
from decimal import Decimal
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from itertools import groupby
from pathlib import Path

import gateway
from molt_agent import COMMANDS, TASK, USAGE

ROOT = Path(__file__).resolve().parents[1]
RUNNER = ROOT / "target/bench/release/examples/bench"
JOBS = ROOT / "target/bench/jobs"
TASKS_DIR = ROOT.parent / "terminal-bench/tasks"
RELAY_HOST = "host.docker.internal"
TASKS = [
    "retro-console-soc",
    "vllm-deepseek-streaming",
    "cargo-flight-dispatch",
    "foodstuff-beta-activity",
    "photonic-waveguide-routing",
    "risk-scorer-replay",
    "production-planning",
    "roy-polymorph-cn",
    "bun-sourcemap-leak",
    "embedding-drift-monitor",
]
HARNESSES = ["molt", "codex", "freehand"]
# A second attempt under scoring rule 4 gets the run name <task>-<harness>-2.
RUN = re.compile(rf"(?P<task>.+)-(?P<harness>{'|'.join(HARNESSES)})(?P<attempt>-2)?")
LIMITS = [
    "--agent-timeout-multiplier", "0.125", "--extra-instruction",
    "The time limit for this run is 3600 seconds, not 28800. "
    "The model connection accepts text only, so do not attach images.",
]  # fmt: skip


def harbor(name, task, jobs, flags):
    """Start one Harbor job. Its output goes to a file beside the job's folder."""
    jobs.mkdir(parents=True, exist_ok=True)
    command = [
        Path(sys.executable).with_name("harbor"), "run", "--yes", "--quiet",
        "-p", task, "-o", jobs, "--job-name", name, *flags,
    ]  # fmt: skip
    env = {**os.environ, "PYTHONPATH": str(ROOT / "bench"), "HARBOR_TELEMETRY": "0"}
    # Codex insists on a key. The relay drops this one.
    env["OPENAI_API_KEY"] = "unused"
    with open(jobs / f"{name}.txt", "wb") as output:
        return subprocess.Popen(command, env=env, stdout=output, stderr=subprocess.STDOUT)


def agent(harness, port):
    api = f"http://{RELAY_HOST}:{port}/v1"
    return {
        "molt": [
            "-a", "molt_agent:MoltAgent", "-m", "gpt-6.2-sol", "--ak", "reasoning_effort=high",
            "--ak", f"binary={RUNNER}", "--ak", f"api_base={api}",
        ],
        "codex": [
            "-a", "codex", "-m", "openai/gpt-6.2-sol", "--ak", "reasoning_effort=high",
            "--ak", "version=0.180.0", "--ak", "disable_web_search=true", "--base-url", api,
        ],
        # Harbor refuses an effort option for this adapter. Its default is already high.
        "freehand": [
            "-a", "freehand.integrations.harbor:FreehandAgent", "-m", "gpt-6.2-sol",
            "--ak", f"api_base={api}",
        ],
    }[harness]  # fmt: skip


def result(jobs, name):
    """Harbor's record of the run, or None while there is none."""
    found = list(Path(jobs, name).glob("*/result.json"))
    return json.loads(found[0].read_text()) if len(found) == 1 else None


def reward(trial):
    return ((trial.get("verifier_result") or {}).get("rewards") or {}).get("reward")


def ending(trial):
    return (trial["exception_info"] or {}).get("exception_type", "finished")


def side_by_side(ports, tasks_dir, jobs, limits):
    """The same task for all harnesses at once, then the next task."""
    runs = [(RUN.fullmatch(name), port) for name, port in ports.items()]
    if not runs or not all(match for match, _ in runs):
        sys.exit("Expected run names like <task>-<harness>.")
    for (task, _), group in groupby(runs, lambda r: (r[0]["task"], r[0]["attempt"])):
        waiting = {m[0]: (m["harness"], port) for m, port in group if not result(jobs, m[0])}
        for name in waiting:
            if (jobs / name).exists():
                sys.exit(f"{jobs / name} has no result. Move it away, then start again.")
        started = {
            name: harbor(name, tasks_dir / task, jobs, [*agent(harness, port), *limits])
            for name, (harness, port) in waiting.items()
        }
        for process in started.values():
            process.wait()
        for name in started:
            trial = result(jobs, name)
            if not trial:
                sys.exit(f"Harbor gave no result. See {jobs / name}.txt")
            print(f"{name}: reward {reward(trial)}, {ending(trial)}", flush=True)
        yield task, list(started)


def check(tasks):
    failed = []
    for task in tasks:
        name = f"oracle-{task}"
        if not result(JOBS, name):
            harbor(name, TASKS_DIR / task, JOBS, ["-a", "oracle"]).wait()
        trial = result(JOBS, name)
        if not trial or reward(trial) != 1:
            failed.append(task)
        print(f"{task}: {'failed' if task in failed else 'solved'}", flush=True)
    if failed:
        sys.exit(f"Replace these, as the README says: {', '.join(failed)}")


def read_ports(path):
    lines = [line.split() for line in path.read_text().splitlines() if line.strip()]
    return {name: int(re.fullmatch(r"http://127\.0\.0\.1:(\d+)/v1", url)[1]) for name, url in lines}


def relay_answers(port):
    """The relay refuses a GET without passing anything on."""
    connection = http.client.HTTPConnection("127.0.0.1", port, timeout=10)
    try:
        connection.request("GET", "/")
        return connection.getresponse().status == 501
    except (OSError, http.client.HTTPException):
        return False


def run(ports, log):
    for name, port in ports.items():
        if not relay_answers(port):
            sys.exit(f"The relay does not answer for {name}. Is it running?")
    port = next(iter(ports.values()))
    for task, names in side_by_side(ports, TASKS_DIR, JOBS, LIMITS):
        if not relay_answers(port):
            sys.exit(f"The relay stopped during {task}. Check its log before going on.")
        # Without this, a reached spending cap would fail every remaining run.
        counted = totals(log)
        if cut := [n for n in names if cut_off(JOBS / n, result(JOBS, n), counted)]:
            sys.exit(
                f"{', '.join(cut)} made no call or ended on HTTP 429. Either the spending cap is "
                "reached, OpenAI is limiting requests, or an install failed. Look before going on."
            )


COUNTS = ["calls", "error_calls", "input", "cached_input", "output", "cost_usd"]


def totals(log):
    text = io.StringIO()
    # The relay holds the lock while it runs. Reading does not need it.
    with open(log, "rb") as rows, contextlib.redirect_stdout(text):
        gateway.print_totals(rows)
    return {row["run"]: row for row in map(json.loads, text.getvalue().splitlines())}


def cut_off(folder, trial, counted):
    """Whether the run made no call, or ended on HTTP 429 from the cap or from OpenAI.

    The relay does not log the calls that it refuses, so nothing tells the two apart.
    """
    error = trial["exception_info"] or {}
    if folder.name not in counted or error.get("exception_type") == "ApiRateLimitError":
        return True
    if "HTTP 429" in (error.get("exception_message") or ""):
        return True
    # Freehand reports no error to Harbor. Its journal ends with the reason.
    for journal in folder.glob("*/agent/harness/log/journal.jsonl"):
        lines = journal.read_text().splitlines()
        last = json.loads(lines[-1]) if lines else {}
        if last.get("status") == "error" and "HTTP 429" in last.get("summary", ""):
            return True
    return False


def minutes(trial):
    times = trial["agent_execution"] or {}
    if not times.get("started_at") or not times.get("finished_at"):
        return "?"
    start, end = (datetime.fromisoformat(times[key]) for key in ("started_at", "finished_at"))
    return f"{(end - start).total_seconds() / 60:.1f}"


def report(log):
    """Scoring rules 1 to 6. Money that the relay booked always counts, with or without a result."""
    counted = totals(log)
    folders = {p.name for p in JOBS.iterdir() if p.is_dir()} if JOBS.is_dir() else set()
    print("| Run | Reward | Ended | Minutes | Calls | Failed | Uncached | Cached | Output | USD |")
    print("| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |")
    tasks = {}
    for name in sorted(filter(RUN.fullmatch, folders | counted.keys())):
        row = counted.get(name) or dict.fromkeys(COUNTS, 0)
        cost, trial = Decimal(row["cost_usd"]), result(JOBS, name)
        score, ended, took, solved = "", "no result", "", None
        if trial:
            score, ended, took = reward(trial), ending(trial), minutes(trial)
            if cut_off(JOBS / name, trial, counted):
                ended += ", cut off"
            else:
                solved = score == 1
        cells = [
            name, score, ended, took, row["calls"], row["error_calls"],
            row["input"] - row["cached_input"], row["cached_input"], row["output"], f"{cost:.2f}",
        ]  # fmt: skip
        print(f"| {' | '.join(map(str, cells))} |")
        match = RUN.fullmatch(name)
        # Rule 4: "-2" sorts last, so the second attempt decides. Both attempts cost money.
        runs = tasks.setdefault(match["task"], {})
        spent = runs.get(match["harness"], (None, Decimal(0)))[1]
        runs[match["harness"]] = (solved, spent + cost)
    # Rule 5: compare only what all three finished.
    compared = [
        task for task, runs in tasks.items()
        if all(runs.get(harness, (None,))[0] is not None for harness in HARNESSES)
    ]  # fmt: skip
    print(f"\nCompared: {', '.join(compared) or 'nothing'}")
    if left_out := [task for task in dict.fromkeys([*TASKS, *tasks]) if task not in compared]:
        print(f"Not finished by all three, so not compared: {', '.join(left_out)}")
    for harness in HARNESSES:
        solved = sum(tasks[task][harness][0] for task in compared)
        cost = sum((tasks[task][harness][1] for task in compared), Decimal(0))
        total = sum((runs[harness][1] for runs in tasks.values() if harness in runs), Decimal(0))
        each = f"${cost / solved:.2f} per solved task" if solved else "no cost per solved task"
        print(f"{harness}: {solved} of {len(compared)} solved for ${cost:.2f}, {each}.", end=" ")
        print(f"All its runs: ${total:.2f}")


class FakeOpenAI(BaseHTTPRequestHandler):
    """Gives each harness the same two commands through its own tool, then an answer."""

    problems: list[str] = []

    def log_message(self, *args):
        pass

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if body.get("service_tier") != "default" or body["reasoning"]["effort"] != "high":
            self.problems.append("a request without the default tier or high effort")
        tools = [tool.get("name") for tool in body.get("tools", [])]
        step = sum(str(item.get("type")).endswith("_call_output") for item in body["input"])
        item = {"id": f"item_{step}", "call_id": f"call_{step}", "status": "completed"}
        if step >= len(COMMANDS):
            text = {"type": "output_text", "text": "Created hello.txt.", "annotations": []}
            item = {
                "type": "message", "id": "msg_1", "role": "assistant",
                "status": "completed", "content": [text],
            }  # fmt: skip
        elif tools in (["shell"], ["bash"]):
            arguments = {"command": COMMANDS[step]}
            if tools == ["shell"]:
                arguments["timeout_s"] = 10
            item |= {"type": "function_call", "name": tools[0], "arguments": json.dumps(arguments)}
        else:  # Codex 0.180.0 calls its tools from JavaScript.
            script = f"text(await tools.exec_command({json.dumps({'cmd': COMMANDS[step]})}))"
            item |= {
                "type": "custom_tool_call", "namespace": "functions", "name": "exec",
                "input": script,
            }  # fmt: skip
        reply = {
            "id": f"resp_{step}", "object": "response", "model": body["model"],
            "status": "completed", "service_tier": "default", "output": [item],
            "usage": {**USAGE, "total_tokens": USAGE["input_tokens"] + USAGE["output_tokens"]},
        }  # fmt: skip
        kind, data = "application/json", json.dumps(reply)
        if body.get("stream"):
            events = [
                {"type": "response.output_item.done", "output_index": 0, "item": item},
                {"type": "response.completed", "response": reply},
            ]
            kind = "text/event-stream"
            data = "".join(f"event: {e['type']}\ndata: {json.dumps(e)}\n\n" for e in events)
        self.send_response(200)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(data.encode())))
        self.end_headers()
        self.wfile.write(data.encode())


def rehearse():
    """The real relay, Harbor, containers and harnesses. Only OpenAI and the key are fake."""
    server = ThreadingHTTPServer(("127.0.0.1", 0), FakeOpenAI)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    gateway.openai = lambda: http.client.HTTPConnection("127.0.0.1", server.server_port)
    folder = Path(tempfile.mkdtemp(prefix="rehearsal-", dir=JOBS.parent))
    for name, text in TASK.items():
        path = folder / "rehearsal" / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)
    names = [f"rehearsal-{harness}" for harness in HARNESSES]
    log = folder / "relay.jsonl"
    with gateway.open_log(log) as rows:
        ledger = gateway.Ledger(rows, Decimal(50))
        with gateway.listen(ledger, names, "not-a-key", RELAY_HOST) as ports:
            if not all(map(relay_answers, ports.values())):
                sys.exit("The relay does not answer.")
            for _ in side_by_side(ports, folder, folder / "jobs", LIMITS[2:]):
                pass
    counted, problems = totals(log), list(set(FakeOpenAI.problems))
    for name in names:
        row = counted.get(name, {})
        found = {key: row.get(key) for key in ("calls", "estimates", "input", "output")}
        if found != {"calls": 3, "estimates": 0, "input": 300, "output": 30}:
            problems.append(f"{name}: the relay counted {found}")
        if reward(result(folder / "jobs", name)) != 1:
            problems.append(f"{name}: the task's check failed")
    if problems:
        sys.exit("Rehearsal failed. " + "; ".join(problems) + f". See {folder}")
    print("Rehearsal passed for all three. No live model was used.")


def main():
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("check").add_argument("tasks", nargs="*", default=TASKS)
    commands.add_parser("rehearse")
    commands.add_parser("names")
    runs = commands.add_parser("run")
    runs.add_argument("--ports", type=Path, required=True)
    for reader in (runs, commands.add_parser("report")):
        reader.add_argument("--log", type=Path, required=True, help="the relay's log")
    args = parser.parse_args()
    if args.command == "names":
        print(*(f"{task}-{harness}" for task in TASKS for harness in HARNESSES))
        return
    if args.command == "report":
        report(args.log)
        return
    if args.command != "check" and not RUNNER.is_file():
        sys.exit(f"Build the runner first: {RUNNER} is missing.")
    if sys.platform == "darwin":
        # Keep the Mac awake for as long as this script runs.
        subprocess.Popen(["caffeinate", "-ims", "-w", str(os.getpid())])
    if args.command == "check":
        check(args.tasks)
    elif args.command == "rehearse":
        rehearse()
    else:
        run(read_ports(args.ports), args.log)


if __name__ == "__main__":
    main()
