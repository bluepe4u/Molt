"""Meter OpenAI Responses calls for the benchmark pilot (Python 3.12, POSIX).

    python3 bench/gateway.py --log ~/pilot.jsonl --cap 10.00 molt codex freehand
    python3 bench/gateway.py --log ~/pilot.jsonl --totals

Enter the API key once at the hidden terminal prompt. Give each harness its
printed http://127.0.0.1:PORT/v1 base URL, never the key. Only POST /v1/responses
is supported, with uncompressed JSON and Content-Length (4 MiB, eight calls
at once across all ports). --allow-host host.docker.internal permits that additional Host
name with the same port, without changing the bind address. Use a trusted
machine: local processes can spend the shared USD cap. Stop with Ctrl-C, then
run --totals. Use a private directory outside the project for the log.

Only the default service tier is supported. If the top-level service_tier is
absent, the relay inserts "service_tier":"default" and preserves every other
byte. Reservations use the forwarded byte count, including that addition,
at the most expensive applicable input rate, plus the output limit.

Each forwarded call occupies one checksummed JSON line. Cost is decimal USD,
input includes cache reads and writes, output includes reasoning.
Missing usage, failed or cut replies and unfinished calls retain their
reservation. Totals include that spend. error_calls and error_held_usd count
reservations from upstream HTTP errors, which need not be actual charges.
Resume with the same log to keep the cap across runs. An unexpected serving
tier stops that log permanently. Check billing before starting a new log.
"""

import argparse
import fcntl
import getpass
import hashlib
import http.client
import json
import os
import re
import socket
import ssl
import stat
import sys
import threading
import time
import warnings
from collections import defaultdict
from contextlib import ExitStack, closing, contextmanager, suppress
from dataclasses import dataclass
from datetime import UTC, datetime
from decimal import Decimal
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
from socketserver import ThreadingMixIn

CATALOG = Path(__file__).resolve().parents[1] / "src/provider/api/models.json"
MODELS = {
    model["id"]: model
    for model in json.loads(CATALOG.read_text(encoding="utf-8"), parse_float=Decimal)
    if model["protocol"] == "OpenAI"
}


def rates(model, inputs):
    if "over" in model:
        threshold, higher = model["over"]
        if inputs >= threshold:
            return higher
    return model["rates"]


def reservation(model, size, output):
    # A cache write can cost more than an uncached token.
    *inputs, out = rates(model, size)
    return (size * max(r for r in inputs if r is not None) + output * out) / Decimal(1_000_000)


@dataclass(frozen=True)
class Usage:
    # OpenAI includes cache hits in input and reasoning in output.
    input: int
    output: int
    cached_input: int = 0
    cache_write: int = 0
    reasoning: int = 0

    def __post_init__(self):
        if any(type(n) is not int or not 0 <= n <= 2**63 - 1 for n in vars(self).values()):
            raise ValueError("Invalid token count")
        if self.cached_input + self.cache_write > self.input or self.reasoning > self.output:
            raise ValueError("Inconsistent token counts")

    def cost(self, model):
        plain = self.input - self.cached_input - self.cache_write
        counts = plain, self.cached_input, self.cache_write, self.output
        total = Decimal(0)
        for count, rate in zip(counts, rates(model, self.input), strict=True):
            if count and rate is None:
                raise ValueError("Missing price")
            if count:
                total += count * rate
        return total / 1_000_000


TOKEN_FIELDS = tuple(Usage.__annotations__)
LINE_SIZE = 640


def encode(row):
    # Fixed-width lines let concurrent calls settle in any order. A torn
    # overwrite must fail validation, even if the result is still valid JSON.
    data = json.dumps(row, separators=(",", ":")).encode("ascii")
    digest = hashlib.sha256(data).hexdigest()
    line = data[:-1] + b',"sha256":"' + digest.encode("ascii") + b'"}'
    if len(line) >= LINE_SIZE:
        raise ValueError("Oversized log record")
    return line.ljust(LINE_SIZE - 1) + b"\n"


@contextmanager
def open_log(path, *, create=True):
    flags = os.O_RDWR | os.O_NOFOLLOW | os.O_NONBLOCK
    fd = os.open(path, flags | os.O_CREAT if create else flags, 0o600)
    with os.fdopen(fd, "r+b", buffering=0) as log:
        info = os.fstat(fd)
        if (not stat.S_ISREG(info.st_mode) or info.st_nlink != 1
                or info.st_uid != os.getuid() or info.st_mode & 0o077):
            raise ValueError("Expected a private log")
        fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        yield log


def records(log):
    log.seek(0)
    while line := log.read(LINE_SIZE):
        row = json.loads(line)
        if not isinstance(row, dict) or "sha256" not in row:
            raise ValueError("Invalid log record")
        del row["sha256"]
        if line != encode(row):
            raise ValueError("Damaged log")
        yield row


@dataclass
class ErrorHolds:
    error_calls: int = 0
    error_held_usd: Decimal = Decimal(0)

    def add(self, row):
        # Earlier logs combined local and upstream 502s. Don't attribute
        # an ambiguous 502 to OpenAI, but keep its full cost in the ledger.
        status = row.get("upstream_status", None if row["status"] == 502 else row["status"])
        if status is not None and 400 <= status < 600:
            self.error_calls += 1
            self.error_held_usd += Decimal(row["cost_usd"])


def print_totals(log):
    errors = defaultdict(ErrorHolds)
    totals = defaultdict(lambda: dict.fromkeys((*TOKEN_FIELDS, "calls", "estimates"), 0)
                         | {"cost_usd": Decimal(0)})
    for row in records(log):
        errors[row["run"]].add(row)
        total = totals[row["run"]]
        total["calls"] += 1
        total["estimates"] += row["estimated"]
        total["cost_usd"] += Decimal(row["cost_usd"])
        for field in TOKEN_FIELDS:
            total[field] += row[field] or 0
    for run, total in totals.items():
        print(json.dumps({"run": run, **total, **vars(errors[run])}, default=str))


class Refusal(Exception):
    def __init__(self, status, reason):
        self.status = status
        self.reason = reason


class Ledger:
    def __init__(self, log, cap):
        self.log = log
        self.cap = cap
        self.spent = Decimal(0)
        self.lock = threading.Lock()
        self.stopped = False
        self.errors = ErrorHolds()
        self.warned = False
        for row in records(log):
            self.errors.add(row)
            self.spent += Decimal(row["cost_usd"])
            if row["unexpected_tier"]:
                raise ValueError("Unexpected service tier in log")

    def write(self, offset, row):
        try:
            self.log.seek(offset)
            if self.log.write(encode(row)) != LINE_SIZE:
                raise OSError("Short log write")
            os.fsync(self.log.fileno())
        except (ValueError, OSError):
            self.stopped = True
            raise Refusal(503, "Log unavailable") from None

    def cap_message(self):
        message = "Shared spending cap would be exceeded"
        if 2 * self.errors.error_held_usd > self.spent:
            count = self.errors.error_calls
            replies = "reply" if count == 1 else "replies"
            message += (f". Reservations for {count} OpenAI error {replies} hold "
                        f"${self.errors.error_held_usd:f}, more than half the booked amount.")
            if not self.warned:
                self.warned = True
                print(message, file=sys.stderr)
        return message

    def reserve(self, run, model, amount):
        with self.lock:
            if self.stopped:
                raise Refusal(503, "Relay stopped")
            if self.spent + amount > self.cap:
                raise Refusal(429, self.cap_message())
            row = dict(time=datetime.now(UTC).isoformat(), run=run, model=model,
                       status=0, upstream_status=None, duration_ms=0,
                       **dict.fromkeys(TOKEN_FIELDS),
                       cost_usd=str(amount), estimated=True, unexpected_tier=False)
            offset = self.log.seek(0, os.SEEK_END)
            self.write(offset, row)
            self.spent += amount
            return offset, row

    def unexpected_tier(self, offset, row):
        with self.lock:
            self.stopped = True
            row["unexpected_tier"] = True
            self.write(offset, row)

    def finish(self, offset, row, status, elapsed, usage):
        with self.lock:
            row.update(status=status, duration_ms=round(elapsed * 1000))
            reserved = Decimal(row["cost_usd"])
            if usage is not None:
                row.update(vars(usage))
                # A model can lack a rate for a reported cache bucket.
                if not row["unexpected_tier"]:
                    with suppress(ValueError):
                        cost = usage.cost(MODELS[row["model"]])
                        row.update(cost_usd=str(cost), estimated=False)
            self.write(offset, row)
            self.spent += Decimal(row["cost_usd"]) - reserved
            self.errors.add(row)


PATH = "/v1/responses"
MAX_REQUEST = 4 * 1024 * 1024
MAX_REPLY = 16 * 1024 * 1024
MAX_CALLS = 8
READ_TIMEOUT = 3600


def unique_object(pairs):
    obj = dict(pairs)
    if len(obj) != len(pairs):
        raise ValueError("Duplicate field")
    return obj


def invalid_number(_):
    raise ValueError("Non-finite number")


def decode(data):
    return json.loads(data.decode("utf-8"), object_pairs_hook=unique_object,
                      parse_constant=invalid_number)


def check_input(item):
    if isinstance(item, str) and re.fullmatch(r"(?:https?://|file-)\S+", item.strip(), re.I):
        raise Refusal(400, "File IDs and URLs cannot be metered")
    if isinstance(item, list):
        for value in item:
            check_input(value)
    elif isinstance(item, dict):
        if item.keys() & {"file_id", "file_url", "file_data", "image_url", "url"}:
            raise Refusal(400, "File IDs and URLs cannot be metered")
        if item.get("type") in ("input_file", "input_image", "input_audio", "item_reference"):
            raise Refusal(400, "Only inline text input can be metered")
        if "id" in item and item.keys() <= {"id", "type"}:
            raise Refusal(400, "Stored items cannot be metered")
        # Codex can send additional_tools and tool_search_output items.
        # A tool's parameter schema describes data, not inline attachments.
        if "tools" in item:
            check_tools(item["tools"])
        for field, value in item.items():
            if field != "tools" and isinstance(value, (list, dict)):
                check_input(value)


def check_tools(tools):
    if not isinstance(tools, list):
        raise Refusal(400, "Invalid tools")
    for tool in tools:
        kind = tool.get("type") if isinstance(tool, dict) else None
        if kind in ("namespace", "allowed_tools"):
            check_tools(tool.get("tools"))
        elif kind not in ("function", "custom"):
            raise Refusal(400, "Hosted tools cannot be metered")


def prepare_request(body):
    data = decode(body)
    if not isinstance(data, dict):
        raise Refusal(400, "Expected a JSON object")
    name = data.get("model")
    if not isinstance(name, str) or name not in MODELS:
        raise Refusal(400, "Unknown OpenAI model")
    for field in ("previous_response_id", "conversation", "prompt", "prompt_id"):
        if field in data:
            raise Refusal(400, f"Stored context ({field}) cannot be metered")
    if "context_management" in data:
        raise Refusal(400, "Extra context_management passes cannot be metered")
    if data.get("background", False) is not False:
        raise Refusal(400, "Background calls cannot be metered")
    if "service_tier" not in data:
        # An omitted tier inherits the project's pricing. The validated object
        # contains at least "model", so we can insert before its first member.
        body = body.replace(b"{", b'{"service_tier":"default",', 1)
    elif data["service_tier"] != "default":
        raise Refusal(400, "Only the default service tier can be metered")
    check_input(data.get("input"))
    check_tools(data.get("tools", []))
    choice = data.get("tool_choice", "auto")
    if choice not in ("auto", "none", "required"):
        check_tools([choice])
    model = MODELS[name]
    output = data.get("max_output_tokens", model["output"])
    if type(output) is not int or not 0 < output <= model["output"]:
        raise Refusal(400, "Invalid max_output_tokens")
    stream = data.get("stream", False)
    if type(stream) is not bool:
        raise Refusal(400, "Invalid stream flag")
    return body, name, reservation(model, len(body), output), stream


def openai():
    # No URL resolution, environment proxies, redirect handler or retry loop.
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
    context.load_default_certs()
    return http.client.HTTPSConnection("api.openai.com", timeout=15, context=context)


def measured(response):
    """Incomplete or inconsistent usage must never free a reservation."""
    try:
        counts = response["usage"]
        inputs = counts.get("input_tokens_details", {})
        outputs = counts.get("output_tokens_details", {})
        writes = inputs.get("cache_write_tokens", inputs.get("cache_creation_tokens", 0))
        return Usage(counts["input_tokens"], counts["output_tokens"],
                     inputs.get("cached_tokens", 0), writes, outputs.get("reasoning_tokens", 0))
    except (AttributeError, KeyError, TypeError, ValueError):
        return None


def events(reply):
    # HTTPResponse.readline() can mask a missing final HTTP chunk as EOF.
    # read1() propagates IncompleteRead and returns without filling a buffer.
    boundary = re.compile(rb"\r?\n\r?\n")
    pending = bytearray()
    while chunk := reply.read1(64 * 1024):
        search_from = max(0, len(pending) - 3)
        pending.extend(chunk)
        start = 0
        for end in boundary.finditer(pending, search_from):
            raw = bytes(pending[start:end.end()])
            start = end.end()
            if len(raw) > MAX_REPLY:
                raise ValueError("Oversized event")
            yield raw, parse_event(raw)
        del pending[:start]
        if len(pending) > MAX_REPLY:
            raise ValueError("Oversized event")
    if pending or reply.length:
        raise ValueError("Cut stream")


def parse_event(raw):
    # Inspect one complete event before forwarding. Errors can contain
    # credentials even on an HTTP 200 stream.
    data = []
    for line in raw.splitlines():
        if line.startswith(b"data:"):
            data.append(line[5:].lstrip(b" "))
        elif line.startswith(b"event:"):
            if line[6:].strip() in (b"error", b"response.failed"):
                raise ValueError("Upstream error")
        elif line and not line.startswith((b":", b"id:", b"retry:")):
            raise ValueError("Invalid event")
    payload = b"\n".join(data)
    return decode(payload) if payload and payload != b"[DONE]" else {}


class Handler(BaseHTTPRequestHandler):
    started = False

    def log_message(self, *args):
        # BaseHTTPRequestHandler otherwise prints request lines and errors.
        pass

    def send_error(self, code, *args, **kwargs):
        self.refuse(code, "Request refused")

    def refuse(self, status, reason):
        if not self.started:
            self.start(status, "application/json")
            self.write(json.dumps({"error": {"message": reason}}).encode())

    def start(self, status, content_type):
        self.started = True
        self.send_response_only(status)
        self.send_header("Content-Type", content_type)
        self.send_header("Connection", "close")
        with suppress(OSError):
            self.end_headers()

    def write(self, data):
        # Keep draining upstream after a client disconnect so we still meter it.
        with suppress(OSError):
            self.wfile.write(data)

    def read_body(self):
        # parse_request normalizes leading //, so match the original target.
        if self.requestline.split()[1] != PATH:
            raise Refusal(404, "Only POST /v1/responses is supported")
        if "Origin" in self.headers:
            raise Refusal(403, "Origin is not allowed")
        hosts = self.headers.get_all("Host", [])
        if len(hosts) != 1 or hosts[0].lower() not in self.server.hosts:
            raise Refusal(403, "Unexpected Host")
        if (self.headers.defects or "Transfer-Encoding" in self.headers
                or "Content-Encoding" in self.headers):
            raise Refusal(400, "Expected a plain, fixed-length JSON request")
        lengths = self.headers.get_all("Content-Length", [])
        if len(lengths) != 1 or not re.fullmatch(r"[0-9]+", lengths[0]):
            raise Refusal(411, "One Content-Length is required")
        size = int(lengths[0])
        if size > MAX_REQUEST:
            raise Refusal(413, "Request too large")
        body = self.rfile.read(size)
        if len(body) != size:
            raise Refusal(400, "Incomplete request")
        return body

    def do_GET(self):
        if self.requestline.split()[1] == PATH:
            # Codex probes for WebSocket support before falling back to POST.
            self.protocol_version = "HTTP/1.1"
            self.refuse(426, "Use POST /v1/responses")
        else:
            self.refuse(501, "Request refused")

    def do_POST(self):
        try:
            try:
                body, model, amount, stream = prepare_request(self.read_body())
            except (ValueError, RecursionError) as exc:
                raise Refusal(400, "Invalid JSON request") from exc
            self.forward(body, model, amount, stream)
        except Refusal as exc:
            self.refuse(exc.status, exc.reason)
        except (OSError, http.client.HTTPException, ValueError, RecursionError):
            self.refuse(502, "Upstream request failed")

    def forward(self, body, model, amount, stream):
        ledger = self.server.ledger
        started = time.monotonic()
        offset, row = ledger.reserve(self.server.run, model, amount)
        status, usage = 502, None
        accept = "text/event-stream" if stream else "application/json"
        try:
            with closing(openai()) as conn:
                conn.request("POST", PATH, body, {
                    "Content-Type": "application/json", "Accept": accept,
                    "Authorization": "Bearer " + self.server.key,
                })
                # A non-streamed answer can be silent for the entire run.
                conn.sock.settimeout(READ_TIMEOUT)
                with conn.getresponse() as reply:
                    row["upstream_status"] = reply.status
                    if reply.status != 200:
                        status = reply.status
                        raise Refusal(status, "Upstream request failed")
                    if stream:
                        result = self.stream_reply(reply, offset, row)
                    else:
                        raw = reply.read(MAX_REPLY + 1)
                        if len(raw) > MAX_REPLY or reply.length:
                            raise ValueError("Invalid reply length")
                        result = decode(raw)
                        self.inspect_reply(raw, result, offset, row)
                        self.start(200, accept)
                        self.write(raw)
                    usage = measured(result)
                    status = 200
        finally:
            ledger.finish(offset, row, status, time.monotonic() - started, usage)

    def inspect_reply(self, raw, data, offset, row, *, final=True):
        if not isinstance(data, dict):
            raise ValueError("Invalid reply")
        # Opening events can echo the requested tier before assignment.
        tier = data.get("service_tier")
        if (tier not in (None, "default") and (final or tier != "auto")
                and not row["unexpected_tier"]):
            self.server.ledger.unexpected_tier(offset, row)
        if (data.get("error") is not None or data.get("status") == "failed"
                or data.get("type") in ("error", "response.failed")
                or self.server.key.encode() in raw):
            raise ValueError("Unsafe reply")

    def stream_reply(self, reply, offset, row):
        result = None
        for raw, event in events(reply):
            final = isinstance(event, dict) and event.get("type") in (
                "response.completed", "response.incomplete"
            )
            self.inspect_reply(raw, event, offset, row, final=final)
            if "response" in event:
                self.inspect_reply(raw, event["response"], offset, row, final=final)
            if final:
                if result is not None or "response" not in event:
                    raise ValueError("Invalid stream completion")
                result = event["response"]
            if not self.started:
                self.start(200, "text/event-stream")
            self.write(raw)
        if result is None:
            raise ValueError("Missing stream completion")
        return result


class Listener(ThreadingMixIn, HTTPServer):
    def process_request(self, request, address):
        request.settimeout(30)
        if not self.slots.acquire(blocking=False):
            with suppress(OSError):
                request.sendall(b"HTTP/1.0 503 Busy\r\nConnection: close\r\n\r\n")
                # A full close can reset a client between headers and body,
                # losing the 503. Half-close, then briefly drain its upload.
                request.shutdown(socket.SHUT_WR)
                deadline = time.monotonic() + 0.1
                request.settimeout(0.1)
                while time.monotonic() < deadline and request.recv(65536):
                    pass
            self.close_request(request)
            return
        try:
            super().process_request(request, address)
        except Exception:
            self.slots.release()
            raise

    def process_request_thread(self, request, address):
        try:
            super().process_request_thread(request, address)
        finally:
            self.slots.release()

    def handle_error(self, *args):
        # Never dump exceptions from client or provider data.
        print("Relay request failed", file=sys.stderr)


@contextmanager
def listen(ledger, runs, key, allow_host=None):
    slots = threading.BoundedSemaphore(MAX_CALLS)
    hosts = {"127.0.0.1", "localhost"}
    if allow_host:
        hosts.add(allow_host.lower())
    ports = {}
    with ExitStack() as stack:
        for run in runs:
            server = stack.enter_context(Listener(("127.0.0.1", 0), Handler))
            server.slots, server.ledger = slots, ledger
            server.run, server.key = run, key
            port = ports[run] = server.server_port
            server.hosts = {f"{host}:{port}" for host in hosts}
            threading.Thread(target=server.serve_forever, args=(0.05,)).start()
            stack.callback(server.shutdown)
        try:
            yield ports
        finally:
            # Stop all ports before waiting for any in-flight call to finish.
            with ledger.lock:
                ledger.stopped = True


def prompt_key():
    if not sys.stdin.isatty():
        raise ValueError("Interactive terminal required")
    with warnings.catch_warnings():
        # Disable getpass's fallback to an echoed read.
        warnings.simplefilter("error", getpass.GetPassWarning)
        key = getpass.getpass("OpenAI API key: ")
    if not re.fullmatch(r"[!-~]+", key):
        raise ValueError("Invalid API key")
    return key


def main():
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--log", required=True, type=Path)
    parser.add_argument("--cap", help="Shared USD limit")
    parser.add_argument("--allow-host", help="One additional Host name without a port")
    parser.add_argument("--totals", action="store_true")
    parser.add_argument("runs", nargs="*")
    args, unknown = parser.parse_known_args()
    if unknown:
        # Don't echo a credential mistakenly passed as an option.
        parser.error("Unrecognized arguments. Enter the API key only at the hidden prompt.")
    if args.totals:
        with open_log(args.log, create=False) as log:
            print_totals(log)
        return
    if not re.fullmatch(r"[0-9]+(?:\.[0-9]+)?", args.cap or "") or Decimal(args.cap) <= 0:
        parser.error("Supply a positive USD --cap")
    if (not args.runs or len(set(args.runs)) != len(args.runs)
            or any(not re.fullmatch(r"[A-Za-z0-9_.-]{1,64}", run) for run in args.runs)):
        parser.error("Use unique run names (1-64 letters, digits, dots, dashes or underscores)")
    if args.allow_host is not None and not re.fullmatch(r"[a-zA-Z0-9.-]+", args.allow_host):
        parser.error("Supply one additional host name without a port")
    with open_log(args.log) as log:
        ledger = Ledger(log, Decimal(args.cap))
        with listen(ledger, args.runs, prompt_key(), args.allow_host) as ports:
            for run, port in ports.items():
                print(f"{run} http://127.0.0.1:{port}/v1", flush=True)
            threading.Event().wait()


if __name__ == "__main__":
    try:
        main()
    except KeyboardInterrupt:
        pass
    except (OSError, ValueError, KeyError, TypeError, RecursionError, EOFError,
            getpass.GetPassWarning):
        sys.exit("Cannot start relay. Check the private log and interactive terminal.")
