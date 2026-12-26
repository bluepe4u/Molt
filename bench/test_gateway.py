"""Offline checks for the benchmark relay. All HTTP traffic stays on loopback."""

import getpass
import http.client
import io
import json
import os
import ssl
import sys
import tempfile
import threading
import unittest
import warnings
from contextlib import closing, contextmanager, redirect_stderr, redirect_stdout
from decimal import Decimal
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from unittest.mock import patch

import gateway
from gateway import MODELS, Ledger, Refusal, Usage, open_log, records, reservation


class PricingTests(unittest.TestCase):
    def test_catalog_threshold_and_subsets(self):
        model = MODELS["gpt-6.2-sol"]
        limit, higher = model["over"]
        for n, prices in [(limit, model["rates"]), (limit + 1, higher)]:
            with self.subTest(inputs=n):
                plain, read, write, out = prices
                usage = Usage(n, 40, cached_input=10, cache_write=3, reasoning=32)
                expected = ((n - 13) * plain + 10 * read + 3 * write + 40 * out)
                self.assertEqual(usage.cost(model), expected / Decimal(1_000_000))
                self.assertLessEqual(usage.cost(model), reservation(model, n, 40))


class LedgerTests(unittest.TestCase):
    def test_interrupted_reservation_and_out_of_order_completion(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "two runs.jsonl"
            with open_log(path) as log:
                self.assertEqual(path.stat().st_mode & 0o777, 0o600)
                with self.assertRaises(BlockingIOError):
                    with open_log(path):
                        self.fail("second writer opened the log")
                ledger = Ledger(log, Decimal("2"))
                ledger.reserve("first", "gpt-5.4", Decimal(1))
                second = ledger.reserve("second", "gpt-5.4", Decimal(1))
                ledger.finish(*second, 200, 0.1, Usage(5, 7))
            with open_log(path) as log:
                restarted = Ledger(log, Decimal("2"))
                self.assertEqual(restarted.spent, 1 + Usage(5, 7).cost(MODELS["gpt-5.4"]))
                with self.assertRaises(Refusal):
                    restarted.reserve("first", "gpt-5.4", Decimal(1))
                rows = list(records(log))
                self.assertTrue(rows[0]["estimated"])
                self.assertFalse(rows[1]["estimated"])

    def test_corrupt_log_fails_closed(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "log"
            with open_log(path) as log:
                Ledger(log, Decimal(1)).reserve("molt", "gpt-5.4", Decimal(1))
            good = path.read_bytes()
            for bad in [good[:-1], good.replace(b'"cost_usd":"1"', b'"cost_usd":"0"'),
                        b'{}\n', good + b'broken']:
                path.write_bytes(bad)
                with open_log(path) as log, self.assertRaises((ValueError, KeyError)):
                    Ledger(log, Decimal(1))
                self.assertEqual(path.read_bytes(), bad)


KEY = "sk-imaginary-private-gateway-key"
MARKER = "private-text-039fd0"
NAME = "gpt-6.2-sol"
MODEL = MODELS[NAME]
REQUEST = {"model": NAME, "input": MARKER, "max_output_tokens": 40}
USAGE = {"input_tokens": 32, "output_tokens": 20,
         "input_tokens_details": {"cached_tokens": 8, "cache_write_tokens": 4},
         "output_tokens_details": {"reasoning_tokens": 12}}
SUCCESS = {"status": "completed", "output": ["ordinary answer"], "usage": USAGE,
           "service_tier": "default"}


def dump(data):
    return json.dumps(data, ensure_ascii=False).encode()


def frame(kind, **data):
    return b"data: " + dump({"type": kind, **data}) + b"\r\n\r\n"


DELTA = frame("response.output_text.delta", delta="ordinary answer")
DONE = frame("response.completed", response=SUCCESS)


class Fake(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        fake = self.server
        body = self.rfile.read(int(self.headers["Content-Length"]))
        fake.calls.append((self.path, self.headers, body))
        self.send_response(fake.status, MARKER)
        self.send_header("X-Private", MARKER)
        self.send_header("Location", f"http://127.0.0.1:{fake.server_port}/{MARKER}")
        self.send_header("Content-Type", self.headers["Accept"])
        self.send_header("Content-Length", str(len(fake.first + fake.rest) + fake.missing))
        self.end_headers()
        self.wfile.write(fake.first)
        if fake.rest and fake.resume.wait(5):
            self.wfile.write(fake.rest)


class RelayTests(unittest.TestCase):
    def setUp(self):
        self.path = Path(self.enterContext(tempfile.TemporaryDirectory())) / "pilot.jsonl"
        self.stdout = self.enterContext(redirect_stdout(io.StringIO()))
        self.stderr = self.enterContext(redirect_stderr(io.StringIO()))
        self.replies = []
        self.addCleanup(self.check_privacy)
        fake = self.fake = self.enterContext(ThreadingHTTPServer(("127.0.0.1", 0), Fake))
        fake.calls, fake.status = [], 200
        fake.first, fake.rest, fake.missing = dump(SUCCESS), b"", 0
        fake.resume = threading.Event()
        threading.Thread(target=fake.serve_forever, args=(0.02,)).start()
        self.addCleanup(fake.shutdown)
        self.enterContext(patch("gateway.openai", lambda: self.connect(fake.server_port)))
        self.enterContext(patch("http.client.HTTPSConnection", side_effect=AssertionError("No TLS calls")))

    def check_privacy(self):
        private = self.path.read_bytes() + self.stdout.getvalue().encode() + self.stderr.getvalue().encode()
        self.assertNotIn(b"ordinary answer", private)
        for channel in [private, *self.replies]:
            for secret in (KEY, KEY[-12:], MARKER):
                self.assertNotIn(secret.encode(), channel)

    @contextmanager
    def relay(self, cap=Decimal(100), runs=("molt",), allow_host=None):
        with open_log(self.path) as log:
            with gateway.listen(Ledger(log, cap), runs, KEY, allow_host) as ports:
                self.ports = ports
                try:
                    yield
                finally:
                    self.fake.resume.set()

    def rows(self):
        return [json.loads(line) for line in self.path.read_bytes().splitlines()]

    @staticmethod
    def connect(port):
        return http.client.HTTPConnection("127.0.0.1", port, timeout=3)

    @contextmanager
    def request(self, data=REQUEST, *, run="molt", method="POST", path=gateway.PATH, headers=None):
        body = data if isinstance(data, bytes) else dump(data)
        with closing(self.connect(self.ports[run])) as client:
            client.request(method, path, body, headers or {})
            with client.getresponse() as reply:
                self.replies.extend([reply.reason.encode(), bytes(reply.headers)])
                yield reply

    def call(self, expected, *args, **kwargs):
        with self.request(*args, **kwargs) as reply:
            raw = reply.read()
            self.replies.append(raw)
            self.assertEqual(reply.status, expected)
            return raw

    def first_event(self, reply):
        data = reply.readline() + reply.readline()
        self.replies.append(data)
        self.assertEqual(data, DELTA)

    def test_whole_bytes_authorization_two_ports_and_totals(self):
        request = REQUEST | {"input": [{"role": "user", "content": MARKER + " 語"}],
                             "tools": [{"type": "function", "name": "shell"}],
                             "store": False, "service_tier": "default", "background": False}
        raw = b"  " + dump(request) + b"\n"
        with self.relay(runs=("molt", "codex")):
            self.assertNotEqual(*self.ports.values())
            for run in ("molt", "codex", "molt"):
                result = self.call(200, raw, run=run, headers={
                    "Authorization": "Bearer " + MARKER, "X-Other": MARKER,
                })
                self.assertEqual(result, dump(SUCCESS))
                path, headers, body = self.fake.calls[-1]
                self.assertEqual(path, "/v1/responses")
                self.assertEqual(body, raw)
                self.assertEqual(headers.get_all("Authorization"), ["Bearer " + KEY])
                self.assertNotIn(MARKER, str(headers))
        self.assertEqual([r["run"] for r in self.rows()], ["molt", "codex", "molt"])
        cost = Usage(32, 20, 8, 4, 12).cost(MODEL)
        for row in self.rows():
            self.assertFalse(row["estimated"])
            self.assertEqual(Decimal(row["cost_usd"]), cost)
            self.assertEqual(row["status"], 200)
        with patch.object(sys, "argv", ["gateway", "--totals", "--log", str(self.path)]):
            gateway.main()
        totals = {r["run"]: r for r in map(json.loads, self.stdout.getvalue().splitlines())}
        self.assertEqual(Decimal(totals["molt"]["cost_usd"]), 2 * cost)
        self.assertEqual(totals["codex"]["output"], 20)
        self.assertEqual(totals["molt"]["cache_write"], 8)
        self.assertEqual(totals["molt"]["cached_input"], 16)
        self.assertEqual(totals["molt"]["reasoning"], 24)

    def test_stream_arrives_while_another_run_cannot_overspend_then_restart(self):
        req = REQUEST | {"stream": True}
        reserved = reservation(MODEL, len(dump(req)), req["max_output_tokens"])
        cost = Usage(32, 20, 8, 4, 12).cost(MODEL)
        cap = reserved + cost
        self.fake.first, self.fake.rest = DELTA, DONE
        with self.relay(cap, runs=("molt", "freehand")):
            with self.request(req) as reply:
                self.first_event(reply)
                self.assertEqual(Decimal(self.rows()[0]["cost_usd"]), reserved)
                self.call(429, req, run="freehand")
                self.assertEqual(len(self.fake.calls), 1)
                self.fake.resume.set()
                self.replies.append(reply.read())
                self.assertEqual(self.replies[-1], DONE)
            self.assertEqual(Decimal(self.rows()[0]["cost_usd"]), cost)
            self.assertEqual(self.call(200, req, run="freehand"), DELTA + DONE)
        with self.relay(cap):
            self.call(429, req)
        self.assertEqual(len(self.fake.calls), 2)
        self.assertEqual([r["reasoning"] for r in self.rows()], [12, 12])

    def test_disconnected_client_does_not_cancel_accounting(self):
        self.fake.first, self.fake.rest = DELTA, DONE
        with self.relay():
            with self.request(REQUEST | {"stream": True}) as reply:
                self.first_event(reply)
            self.fake.resume.set()
        row, = self.rows()
        self.assertFalse(row["estimated"])
        self.assertEqual(row["output"], 20)
        self.assertEqual(len(self.fake.calls), 1)


if __name__ == "__main__":
    unittest.main()
