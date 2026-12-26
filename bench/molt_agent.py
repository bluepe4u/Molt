"""Run Molt inside a Harbor task container. A research tool that never ships in the app.

`MoltAgent` is a Harbor agent: pass `-a molt_agent:MoltAgent` with this folder on
PYTHONPATH. It copies the static runner built from `examples/bench.rs` into the container
and starts it there. Every command runs without review, so the runner refuses to start
outside a container.

Run this file itself to rehearse one small task against a stand-in model, with no key and
no cost. `bench/README.md` has the commands.
"""

import argparse
import json
import os
import re
import shlex
import subprocess
import sys
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from harbor.agents.base import BaseAgent
from harbor.agents.capabilities import AgentCapabilities
from harbor.agents.installed.base import ApiError, NonZeroAgentExitCodeError
from harbor.agents.options import AgentOptions

RUNNER = "/usr/local/bin/molt-bench"
# Molt's own words for a failure of the provider or the relay, not of the harness.
PROVIDER_FAILURE = re.compile(r"API (returned HTTP|connection failed|idle time|total time)")


class MoltOptions(AgentOptions):
    binary: str
    api_base: str
    max_calls: int | None = None


class MoltAgent(BaseAgent):
    capabilities = AgentCapabilities(reasoning_effort=True)
    options_model = MoltOptions

    def __init__(self, *args, **kwargs):
        super().__init__(*args, **kwargs)
        address = re.fullmatch(r"http://([a-z0-9.-]+:[0-9]+)/v1/?", self.options.api_base)
        if not address:
            raise ValueError("api_base must look like http://host:port/v1, without a key.")
        if not self.model_name or not self.options.reasoning_effort:
            raise ValueError("Molt needs -m <model> and --ak reasoning_effort=<level>.")
        if not Path(self.options.binary).is_file():
            raise ValueError("binary must be the static runner. See bench/README.md.")
        self.relay = address[1]

    @staticmethod
    def name():
        return "molt"

    def version(self):
        return None

    async def setup(self, environment):
        await environment.upload_file(self.options.binary, RUNNER)
        result = await environment.exec(
            f"chmod 755 {RUNNER} && command -v bash", user="root"
        )
        if result.return_code:
            raise RuntimeError("Molt needs bash in the task image.")

    async def run(self, instruction, environment, context):
        logs = self.environment_logs_dir
        task = self.logs_dir / "task.md"
        task.write_text(instruction)
        await environment.upload_file(task, f"{logs}/task.md")
        await environment.exec(f"chmod 644 {logs}/task.md", user="root")
        flags = {
            "relay": self.relay,
            "model": self._parsed_model_name,
            "effort": self.options.reasoning_effort,
            "task": f"{logs}/task.md",
            "logs": f"{logs}/molt",
        }
        if self.options.max_calls is not None:
            flags["max-calls"] = str(self.options.max_calls)
        command = " ".join(f"--{k} {shlex.quote(v)}" for k, v in flags.items())
        # The image decides the working directory and the user, as for any other agent.
        done = await environment.exec(f'{RUNNER} --workdir "$PWD" {command} 2>&1')
        (self.logs_dir / "molt.txt").write_text(done.stdout or "")
        if done.return_code:
            message = (done.stdout or "No output").strip()[-500:]
            failed = PROVIDER_FAILURE.search(message)
            raise (ApiError if failed else NonZeroAgentExitCodeError)(message)

    def populate_context_post_run(self, context):
        """Also runs after a timeout: the runner saves its numbers after every step."""
        path = self.logs_dir / "molt" / "result.json"
        if not path.is_file():
            return
        result = json.loads(path.read_text())
        usage = result["usage"]
        # Harbor counts cached tokens as input. Molt reports them separately.
        context.n_input_tokens = usage["input"] + usage["read"] + usage["write"]
        context.n_cache_tokens = usage["read"]
        context.n_output_tokens = usage["output"]
        context.metadata = {
            key: result[key]
            for key in ("status", "calls", "commands", "elapsed_s", "effort", "revision")
        }


# The rehearsal: a real container, Harbor, the real runner and a scripted model.

TASK = {
    "instruction.md": "Create the file /app/hello.txt containing the word hello.\n",
    "task.toml": 'schema_version = "2.0"\n[task]\nname = "molt/rehearsal"\n'
    "[agent]\ntimeout_sec = 120\n[verifier]\ntimeout_sec = 60\n",
    "environment/Dockerfile": "FROM debian:bookworm-slim\nWORKDIR /app\n",
    "tests/test.sh": "#!/bin/bash\n"
    'if [ "$(cat /app/hello.txt)" = hello ]; then echo 1; else echo 0; fi'
    " > /logs/verifier/reward.txt\n",
}
COMMANDS = ["printf 'hello\\n' > hello.txt", "cat hello.txt"]
USAGE = {
    "input_tokens": 100,
    "input_tokens_details": {"cached_tokens": 40},
    "output_tokens": 10,
    "output_tokens_details": {"reasoning_tokens": 4},
}


class StandIn(BaseHTTPRequestHandler):
    """Answers with two commands and then a final message. It checks what Molt sends."""

    problems: list[str] = []
    bodies: list[bytes] = []
    calls = 0
    fail_with = None

    def log_message(self, *args):
        pass

    def do_POST(self):
        cls = type(self)
        step, cls.calls = cls.calls, cls.calls + 1
        raw = self.rfile.read(int(self.headers["Content-Length"]))
        cls.bodies.append(raw)
        body = json.loads(raw)
        outputs = [i["output"] for i in body["input"] if i.get("type") == "function_call_output"]
        expected = {
            "the path": self.path == "/v1/responses",
            "the Host header": self.headers["Host"] == f"127.0.0.1:{self.server.server_port}",
            "no key": self.headers["Authorization"] is None,
            "streaming": body["stream"] is True,
            "one shell tool": [t["name"] for t in body["tools"]] == ["shell"],
            "one result per command": len(outputs) == step,
            "the file's content": step < 2 or "hello" in outputs[-1],
        }
        cls.problems += [f"call {step + 1}: {k}" for k, ok in expected.items() if not ok]
        if cls.fail_with:
            self.send_error(cls.fail_with)
            return
        if step < len(COMMANDS):
            arguments = json.dumps({"command": COMMANDS[step], "timeout_s": 10})
            item = {
                "type": "function_call", "id": f"fc_{step}", "call_id": f"call_{step}",
                "name": "shell", "arguments": arguments, "status": "completed",
            }  # fmt: skip
        else:
            text = {"type": "output_text", "text": "Created hello.txt.", "annotations": []}
            item = {
                "type": "message", "id": "msg_1", "role": "assistant",
                "status": "completed", "content": [text],
            }  # fmt: skip
        reply = {"id": f"resp_{step}", "status": "completed", "output": [item], "usage": USAGE}
        event = json.dumps({"type": "response.completed", "response": reply})
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        self.wfile.write(f"data: {event}\n\n".encode())


def host_address():
    """How a container reaches this computer, and the address to listen on for that."""
    if sys.platform != "linux":
        return "host.docker.internal", "127.0.0.1"
    gateway = subprocess.run(
        ["docker", "network", "inspect", "bridge", "-f", "{{(index .IPAM.Config 0).Gateway}}"],
        check=True, capture_output=True, text=True,
    ).stdout.strip()  # fmt: skip
    return gateway, gateway


def rehearse(binary, fail_with=None):
    host, listen = host_address()
    server = ThreadingHTTPServer((listen, 0), StandIn)
    StandIn.problems, StandIn.bodies, StandIn.calls, StandIn.fail_with = [], [], 0, fail_with
    threading.Thread(target=server.serve_forever, daemon=True).start()
    with tempfile.TemporaryDirectory() as folder:
        for name, text in TASK.items():
            path = Path(folder, "task", name)
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text)
        done = subprocess.run(
            [
                Path(sys.executable).with_name("harbor"), "run", "--yes", "--quiet",
                "-p", f"{folder}/task", "-o", f"{folder}/jobs", "--job-name", "rehearsal",
                "-a", "molt_agent:MoltAgent", "-m", "gpt-6.2-sol",
                "--ak", "reasoning_effort=high", "--ak", f"binary={Path(binary).resolve()}",
                "--ak", f"api_base=http://{host}:{server.server_port}/v1",
            ],
            env={**os.environ, "PYTHONPATH": str(Path(__file__).parent), "HARBOR_TELEMETRY": "0"},
            capture_output=True, text=True,
        )  # fmt: skip
        server.shutdown()
        trials = [json.loads(p.read_text()) for p in Path(folder, "jobs").glob("*/*/result.json")]
        saved = sorted(Path(folder, "jobs").glob("*/*/agent/molt/requests/*.http"))
        if [p.read_bytes().partition(b"\r\n\r\n")[2] for p in saved] != StandIn.bodies:
            StandIn.problems.append("the saved requests differ from the received ones")
    if done.returncode or len(trials) != 1:
        sys.exit(f"Harbor did not finish the rehearsal.\n{done.stdout}\n{done.stderr}")
    return trials[0], StandIn.calls, StandIn.problems


def main():
    parser = argparse.ArgumentParser(description="Rehearse one task against a stand-in model.")
    parser.add_argument("binary", help="the static runner, see bench/README.md")
    binary = parser.parse_args().binary

    trial, calls, problems = rehearse(binary)
    agent = trial["agent_result"]
    found = {
        "reward": (trial.get("verifier_result") or {}).get("rewards"),
        "calls": calls,
        "input tokens": agent["n_input_tokens"],
        "cached tokens": agent["n_cache_tokens"],
        "output tokens": agent["n_output_tokens"],
        "metadata": agent["metadata"],
        "error": trial["exception_info"],
        "unexpected requests": problems,
    }
    print(json.dumps(found, indent=2))
    passed = (
        found["reward"] == {"reward": 1.0} and calls == 3 and not problems
        and (agent["n_input_tokens"], agent["n_cache_tokens"], agent["n_output_tokens"])
        == (300, 120, 30) and agent["metadata"]["status"] == "answered"
    )  # fmt: skip

    trial, calls, problems = rehearse(binary, fail_with=429)
    error = (trial["exception_info"] or {}).get("exception_type")
    print(f"A refused call: {calls} request, recorded as {error}")
    if not passed or problems or (calls, error) != (1, "ApiError"):
        sys.exit("Rehearsal failed.")
    print("Rehearsal passed. No live model was used.")


if __name__ == "__main__":
    main()
