"""Meter OpenAI Responses calls for the benchmark pilot (Python 3.12, POSIX).

    python3 bench/gateway.py --log pilot.jsonl --cap 10.00 molt codex freehand
    python3 bench/gateway.py --log pilot.jsonl --totals

Enter the API key once at the hidden terminal prompt. Give each harness its
printed http://127.0.0.1:PORT/v1 base URL, never the key. Only POST /v1/responses
is supported. --allow-host host.docker.internal permits that additional Host
name with the same port, without changing the bind address. Use a trusted
machine: local processes can spend the shared USD cap. Stop with Ctrl-C, then
run --totals. Use a private directory outside the project for the log.

Each forwarded call occupies one checksummed JSON line. Cost is decimal USD,
input includes cache reads and writes, output includes reasoning. Reservations
use request bytes at the most expensive applicable input rate, plus the output
limit. Missing usage, failed or cut replies and unfinished calls retain their
reservation. Totals include that spend and count estimates separately. Resume
with the same log to keep the cap across runs. A non-default reply tier stops
that log permanently. Check actual billing before starting a new log.
"""

import argparse
import fcntl
import getpass
import hashlib
import http.client
import json
import os
import re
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
        if inputs > threshold:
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
        row.pop("sha256")
        if line != encode(row):
            raise ValueError("Damaged log")
        yield row


def print_totals(log):
    totals = defaultdict(lambda: dict.fromkeys((*TOKEN_FIELDS, "calls", "estimates"), 0)
                         | {"cost_usd": Decimal(0)})
    for row in records(log):
        total = totals[row["run"]]
        total["calls"] += 1
        total["estimates"] += row["estimated"]
        total["cost_usd"] += Decimal(row["cost_usd"])
        for field in TOKEN_FIELDS:
            total[field] += row[field] or 0
    for run, total in totals.items():
        print(json.dumps({"run": run, **total}, default=str))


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
        for row in records(log):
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

    def reserve(self, run, model, amount):
        with self.lock:
            if self.stopped:
                raise Refusal(503, "Relay stopped")
            if self.spent + amount > self.cap:
                raise Refusal(429, "Shared spending cap would be exceeded")
            row = dict(time=datetime.now(UTC).isoformat(), run=run, model=model,
                       status=0, duration_ms=0, **dict.fromkeys(TOKEN_FIELDS),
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
            if usage is not None and not row["unexpected_tier"]:
                cost = usage.cost(MODELS[row["model"]])
                row.update(vars(usage), cost_usd=str(cost), estimated=False)
            self.write(offset, row)
            self.spent += Decimal(row["cost_usd"]) - reserved
