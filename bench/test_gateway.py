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
DEFAULT_TIER = b'"service_tier":"default",'
USAGE = {"input_tokens": 32, "output_tokens": 20,
         "input_tokens_details": {"cached_tokens": 8, "cache_write_tokens": 4},
         "output_tokens_details": {"reasoning_tokens": 12}}
SUCCESS = {"status": "completed", "output": ["ordinary answer"], "usage": USAGE,
           "service_tier": "default"}


def dump(data):
    return json.dumps(data, ensure_ascii=False).encode()


def expected_reservation(request):
    size = len(dump(request)) + len(DEFAULT_TIER)
    return reservation(MODEL, size, request["max_output_tokens"])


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
        if fake.silent:
            # No status line. The relay's read deadline must close this socket.
            self.connection.settimeout(5)
            self.connection.recv(1)
            return
        self.send_response(fake.status, MARKER)
        self.send_header("X-Private", MARKER)
        self.send_header("Location", f"http://127.0.0.1:{fake.server_port}/{MARKER}")
        self.send_header("Content-Type", self.headers["Accept"])
        if fake.chunked:
            self.send_header("Transfer-Encoding", "chunked")
            self.end_headers()
            for part in [fake.first[:7], fake.first[7:], fake.rest]:
                if part == fake.rest and not fake.resume.wait(5):
                    return
                self.wfile.write(b"%x\r\n%s\r\n" % (len(part), part))
            if not fake.missing:
                self.wfile.write(b"0\r\n\r\n")
            return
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
        fake.chunked = fake.silent = False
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
        totals = self.totals()
        self.assertEqual(Decimal(totals["molt"]["cost_usd"]), 2 * cost)
        self.assertEqual(totals["codex"]["output"], 20)
        self.assertEqual(totals["molt"]["cache_write"], 8)
        self.assertEqual(totals["molt"]["cached_input"], 16)
        self.assertEqual(totals["molt"]["reasoning"], 24)

    def test_default_tier_preserves_other_bytes(self):
        start = b" \t\r\n{"
        rest = (b'\n "model" : ' + dump(NAME) + b', "max_output_tokens":40, '
                + '"input":"語 { } \\u0021"  }\r\n '.encode())
        explicit = start + b'"service\\u005ftier" : "default", ' + rest
        self.fake.first = b"{}"  # Keep the reservation for each body.
        with self.relay():
            for raw, expected in [(start + rest, start + DEFAULT_TIER + rest),
                                  (explicit, explicit)]:
                self.call(200, raw)
                self.assertEqual(self.fake.calls[-1][2], expected)
                self.assertEqual(Decimal(self.rows()[-1]["cost_usd"]),
                                 reservation(MODEL, len(expected), 40))

    def test_stream_arrives_while_another_run_cannot_overspend_then_restart(self):
        req = REQUEST | {"stream": True}
        reserved = expected_reservation(req)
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


    def test_bad_routes_headers_and_bodies_never_reach_upstream(self):
        with self.relay():
            for method in ["PUT", "HEAD", "OPTIONS", "DELETE", "PATCH", "CONNECT", MARKER]:
                self.call(501, method=method)
            self.call(501, method="GET", path="/v1/models")
            with self.request(b"", method="GET", headers={"Upgrade": "websocket"}) as reply:
                self.replies.append(reply.read())
                self.assertEqual((reply.version, reply.status, reply.reason),
                                 (11, 426, "Upgrade Required"))
            for path in ["/", "/v1/models", "//v1/responses", "/v1/responses/",
                         "/v1/responses?" + MARKER, "https://example.invalid/v1/responses"]:
                self.call(404, path=path)
            for headers in [{"Origin": ""}, {"Origin": "null"}, {"Origin": "https://example.invalid"},
                            {"Host": "127.0.0.1:1"}, {"Host": "example.invalid"},
                            {"Host": f"host.docker.internal:{self.ports['molt']}"}]:
                self.call(403, headers=headers)
            self.call(413, headers={"Content-Length": str(gateway.MAX_REQUEST + 1)})
            self.call(400, headers={"Transfer-Encoding": "chunked"})
            self.call(400, headers={"Content-Encoding": "gzip"})
            for raw in [b"", b"\xff", b"{", b"[]", b'{"n":NaN}',
                        dump(REQUEST)[:-1] + b',"max_output_tokens":1}']:
                self.call(400, raw)
        self.assertEqual(self.fake.calls, [])
        self.assertEqual(self.rows(), [])

    def test_unbounded_requests_give_reasons_without_dispatch(self):
        cases = [
            ({"model": "unlisted"}, "model"),
            ({"model": "claude-sonnet-5-5"}, "model"),
            ({"previous_response_id": "resp_1"}, "previous_response_id"),
            ({"conversation": {"id": "conv_1"}}, "conversation"),
            ({"prompt": {"id": "pmpt_1"}}, "prompt"),
            ({"background": True}, "background"),
            ({"context_management": [{"type": "compaction"}]}, "context_management"),
            ({"input": [{"type": "additional_tools", "role": "developer",
                         "tools": [{"type": "web_search"}]}]}, "hosted"),
            ({"input": [{"type": "tool_search_output",
                         "tools": [{"type": "code_interpreter"}]}]}, "hosted"),
            ({"tool_choice": {"type": "web_search"}}, "hosted"),
            ({"tools": [{"type": "namespace", "tools": [{"type": "file_search"}]}]}, "hosted"),
            ({"input": "https://example.invalid"}, "file"),
            ({"input": "file-1"}, "file"),
            ({"input": [{"type": "item_reference", "id": "msg_1"}]}, "inline"),
        ]
        for tier in ("auto", None, "priority", "flex", "unknown"):
            cases.append(({"service_tier": tier}, "tier"))
        for field in ("file_id", "file_url", "image_url", "url"):
            part = {field: "file-1" if field == "file_id" else "https://example.invalid"}
            cases.append(({"input": [{"role": "user", "content": [part]}]}, "file"))
        for kind in ("web_search", "web_search_preview", "image_generation", "code_interpreter",
                     "file_search", "mcp", "computer_use_preview", "unknown"):
            cases.append(({"tools": [{"type": kind}]}, "hosted"))
        for invalid in (-1, 0, True, "3", 1.5, None, MODEL["output"] + 1):
            cases.append(({"max_output_tokens": invalid}, "max_output_tokens"))
        with self.relay():
            for fields, reason in cases:
                with self.subTest(fields=fields):
                    raw = self.call(400, REQUEST | fields)
                    self.assertIn(reason, json.loads(raw)["error"]["message"].lower())
                    self.assertEqual(self.fake.calls, [])

    def test_opt_in_host_only_for_this_port(self):
        with self.relay(allow_host="host.docker.internal"):
            host = f"host.docker.internal:{self.ports['molt']}"
            self.call(403, headers={"Host": host, "Origin": "null"})
            self.call(403, headers={"Host": "host.docker.internal:1"})
            self.assertEqual(self.fake.calls, [])
            self.call(200, headers={"Host": host})
        self.assertEqual(len(self.fake.calls), 1)

    def test_added_tier_crosses_price_threshold_before_dispatch(self):
        limit, higher = MODEL["over"]
        raw = dump(REQUEST).ljust(limit + 1 - len(DEFAULT_TIER))
        self.assertLess(len(raw), limit)
        amount = ((limit + 1) * max(higher[:3]) + REQUEST["max_output_tokens"] * higher[3])
        amount /= Decimal(1_000_000)
        with self.relay(amount - Decimal("0.000000001")):
            self.call(429, raw)
        self.assertEqual(self.fake.calls, [])
        self.fake.first = b"{}"
        with self.relay(amount):
            self.call(200, raw)
        self.assertEqual(len(self.fake.calls[0][2]), limit + 1)
        self.assertEqual(Decimal(self.rows()[0]["cost_usd"]), amount)

    def test_long_input_and_missing_output_limit(self):
        limit, higher = MODEL["over"]
        data = {"model": NAME, "input": "語" * (limit // 3 + 1)}
        size = len(dump(data)) + len(DEFAULT_TIER)
        self.assertGreater(size, limit)
        maximum = (size * max(higher[:3]) + MODEL["output"] * higher[3]) / Decimal(1_000_000)
        with self.relay(maximum - Decimal("0.000000001")):
            self.call(429, data)
        self.assertEqual(self.fake.calls, [])
        self.fake.first = dump({"usage": USAGE | {"input_tokens": limit + 1}})
        with self.relay(maximum):
            self.call(200, data)
        row, = self.rows()
        self.assertEqual(Decimal(row["cost_usd"]), Usage(limit + 1, 20, 8, 4, 12).cost(MODEL))

    def test_missing_bad_usage_and_cut_stream_retain_reservation(self):
        cases = [
            (False, dump({"status": "completed"}), 0, 200),
            (False, dump({"usage": USAGE | {"input_tokens": 1}}), 0, 200),
            (False, dump({"usage": USAGE | {"output_tokens": -2}}), 0, 200),
            (False, dump(SUCCESS), 3, 502),
            (True, DELTA, 0, 200),
            (True, DELTA + DONE[:-2], 0, 200),
            (True, DELTA + DONE, 3, 200),
            (True, DELTA + DONE + DONE, 0, 200),
            (True, DELTA + frame("response.completed", response={}), 0, 200),
        ]
        with self.relay():
            for stream, data, missing, status in cases:
                with self.subTest(data=data, missing=missing):
                    req = REQUEST | {"stream": stream}
                    self.fake.first, self.fake.missing = data, missing
                    self.call(status, req)
                    row = self.rows()[-1]
                    self.assertTrue(row["estimated"])
                    self.assertIsNone(row["input"])
                    expected = expected_reservation(req)
                    self.assertEqual(Decimal(row["cost_usd"]), expected)
        self.assertEqual(len(self.rows()), len(cases))

    def test_client_errors_redirects_and_private_answers(self):
        error = {"message": f"{MARKER} {KEY} {KEY[-12:]}"}
        self.fake.first = dump({"error": error, "output": [MARKER]})
        with self.relay():
            for status in (307, 401, 429, 500):
                self.fake.status = status
                raw = self.call(status)
                self.assertEqual(json.loads(raw)["error"]["message"], "Upstream request failed")
            self.fake.status = 200
            self.call(502)
            self.fake.first = frame("error", message=MARKER + KEY[-12:])
            self.call(502, REQUEST | {"stream": True})
            self.fake.first = DELTA + frame("response.failed", response={"error": error})
            self.assertEqual(self.call(200, REQUEST | {"stream": True}), DELTA)
            self.fake.first = dump(SUCCESS | {"output": [KEY]})
            self.call(502)
        self.assertEqual([r["status"] for r in self.rows()], [307, 401, 429, 500] + [502] * 4)
        self.assertTrue(all(r["estimated"] for r in self.rows()))
        self.assertEqual(len(self.fake.calls), 8)

    def test_unexpected_tier_stops_all_runs_and_survives_restart(self):
        self.fake.first = dump(SUCCESS | {"service_tier": "priority"})
        with self.relay(runs=("molt", "codex")):
            self.call(200)
            self.call(503, run="codex")
        row, = self.rows()
        self.assertTrue(row["unexpected_tier"])
        self.assertEqual(row["input"], 32)
        self.assertTrue(row["estimated"])
        with self.assertRaises(ValueError), self.relay():
            self.fail("restarted a stopped log")
        self.assertEqual(len(self.fake.calls), 1)

    def test_tier_on_an_early_event_stops_admission_immediately(self):
        self.fake.first = frame("response.created", response={"service_tier": "flex"})
        self.fake.rest = DONE
        with self.relay(), self.request(REQUEST | {"stream": True}) as reply:
            self.replies.append(reply.readline() + reply.readline())
            self.call(503)
            self.fake.resume.set()
            self.replies.append(reply.read())
        self.assertTrue(self.rows()[0]["unexpected_tier"])
        self.assertEqual(len(self.fake.calls), 1)

    def test_concurrency_bound_is_shared(self):
        self.fake.first, self.fake.rest = DELTA, DONE
        with patch("gateway.MAX_CALLS", 1), self.relay(runs=("molt", "codex")):
            with self.request(REQUEST | {"stream": True}) as reply:
                self.first_event(reply)
                self.call(503, run="codex")
                self.fake.resume.set()
                self.replies.append(reply.read())
        self.assertEqual(len(self.fake.calls), 1)

    def test_inline_client_tools_and_provisional_tiers(self):
        tools = [{"type": "namespace", "name": "client", "tools": [
            {"type": "function", "name": "shell",
             "parameters": {"properties": {"url": {}, "service_tier": {"type": "string"}}}},
            {"type": "custom", "name": "apply_patch"},
        ]}]
        req = REQUEST | {"stream": True, "input": [
            {"type": "additional_tools", "role": "developer", "tools": tools}
        ]}
        opening = (frame("response.created", response={"service_tier": "auto"})
                   + frame("response.in_progress", response={"service_tier": "auto"})
                   + frame("response.in_progress", response={"service_tier": None}))
        with self.relay():
            self.fake.first = opening + DONE
            self.assertEqual(self.call(200, req), self.fake.first)
            self.assertEqual(self.fake.calls[0][2], b"{" + DEFAULT_TIER + dump(req)[1:])
            nullable = SUCCESS | {"service_tier": None}
            self.fake.first = frame("response.completed", response=nullable)
            self.call(200, req)
            self.fake.first = dump(nullable)
            self.call(200)
            self.fake.first = opening + frame("response.completed",
                                              response=SUCCESS | {"service_tier": "priority"})
            self.call(200, req)
            self.call(503)
        self.assertEqual([r["unexpected_tier"] for r in self.rows()], [False] * 3 + [True])
        self.assertEqual(len(self.fake.calls), 4)

    def test_final_auto_tier_is_not_provisional(self):
        self.fake.first = frame("response.completed", response=SUCCESS | {"service_tier": "auto"})
        with self.relay():
            self.call(200, REQUEST | {"stream": True})
            self.call(503)
        self.assertTrue(self.rows()[0]["unexpected_tier"])
        self.assertEqual(len(self.fake.calls), 1)

    def test_silent_upstream_times_out_and_keeps_the_estimate(self):
        self.fake.silent = True
        self.assertEqual(gateway.READ_TIMEOUT, 3600)
        with patch("gateway.READ_TIMEOUT", 0.05), self.relay():
            self.call(502)
        self.assertTrue(self.rows()[0]["estimated"])
        self.assertEqual(len(self.fake.calls), 1)

    def test_shutdown_blocks_new_work_before_waiting_on_other_ports(self):
        self.fake.first, self.fake.rest = DELTA, DONE
        shutdown = gateway.Listener.shutdown
        statuses = []

        def during_shutdown(server):
            try:
                if server.run == "b":
                    for _ in range(3):
                        with self.request(REQUEST | {"stream": True}, run="a") as reply:
                            statuses.append(reply.status)
                            self.replies.append(reply.readline())
            finally:
                self.fake.resume.set()
                shutdown(server)

        with open_log(self.path) as log, patch.object(gateway.Listener, "shutdown", during_shutdown):
            with gateway.listen(Ledger(log, Decimal(100)), ("a", "b"), KEY) as self.ports:
                with self.request(REQUEST | {"stream": True}, run="b") as reply:
                    self.first_event(reply)
        self.assertEqual(statuses, [503, 503, 503])
        self.assertEqual(len(self.fake.calls), 1)
        self.assertEqual(self.rows()[0]["output"], 20)
        self.fake.first, self.fake.rest = dump(SUCCESS), b""
        with self.relay():
            self.call(200)

    def totals(self):
        with redirect_stdout(io.StringIO()) as output, patch.object(
            sys, "argv", ["gateway", "--totals", "--log", str(self.path)]
        ):
            gateway.main()
        self.stdout.write(output.getvalue())
        return {row["run"]: row for row in map(json.loads, output.getvalue().splitlines())}

    def test_cap_explains_error_holds_once_and_restores_them(self):
        amount = expected_reservation(REQUEST)
        cap = 3 * amount
        self.fake.status = 429
        self.fake.first = dump({"error": {"message": KEY + MARKER}})
        for attempt in range(2):
            with self.relay(cap, runs=("molt", "codex")):
                if not attempt:
                    for run in ("molt", "molt", "codex"):
                        self.call(429, run=run)
                for _ in range(2):
                    message = json.loads(self.call(429))["error"]["message"]
                    self.assertIn("3 OpenAI error replies", message)
                    self.assertIn(f"${cap:f}", message)
                    self.assertIn("more than half", message)
                self.assertEqual(self.stderr.getvalue().splitlines(), [message] * (attempt + 1))
                self.assertEqual(len(self.fake.calls), 3)
            totals = self.totals()
            for run, count in (("molt", 2), ("codex", 1)):
                self.assertEqual(totals[run]["error_calls"], count)
                self.assertEqual(Decimal(totals[run]["error_held_usd"]), count * amount)
                self.assertEqual(Decimal(totals[run]["cost_usd"]), count * amount)

    def test_real_usage_gets_the_ordinary_cap_message(self):
        cap = expected_reservation(REQUEST)
        for attempt in range(2):
            with self.relay(cap):
                if not attempt:
                    self.call(200)
                message = json.loads(self.call(429))["error"]["message"]
                self.assertEqual(message, "Shared spending cap would be exceeded")
                self.assertEqual(len(self.fake.calls), 1)
            self.assertEqual(self.totals()["molt"]["error_calls"], 0)
        self.assertEqual(self.stderr.getvalue(), "")

    def test_local_502_and_cut_stream_do_not_count_as_openai_errors(self):
        amount = expected_reservation(REQUEST)
        with self.relay(2 * amount):
            self.fake.status = 502
            self.call(502)
            self.fake.status = 200
            self.fake.silent = True
            with patch("gateway.READ_TIMEOUT", 0.05):
                self.call(502)
            message = json.loads(self.call(429))["error"]["message"]
            self.assertEqual(message, "Shared spending cap would be exceeded")  # exactly half
            self.assertEqual(len(self.fake.calls), 2)
        self.fake.silent = False
        self.fake.first = DELTA
        with self.relay():
            self.call(200, REQUEST | {"stream": True})
        self.assertEqual([r["status"] for r in self.rows()], [502, 502, 502])
        self.assertEqual([r["upstream_status"] for r in self.rows()], [502, None, 200])
        total = self.totals()["molt"]
        self.assertEqual(total["error_calls"], 1)
        self.assertEqual(Decimal(total["error_held_usd"]), amount)
        self.assertEqual(self.stderr.getvalue(), "")


    def test_chunked_stream_waits_for_clean_eof_to_release_reservation(self):
        self.fake.chunked = True
        self.fake.first, self.fake.rest = DELTA, b"event: response.completed\r\n" + DONE
        data = REQUEST | {"stream": True}
        with self.relay():
            with self.request(data) as reply:
                self.first_event(reply)
                self.fake.resume.set()
                self.replies.append(reply.read())
                self.assertEqual(self.replies[-1], self.fake.rest)
            self.fake.missing = 1
            self.call(200, data)
        self.assertEqual([r["estimated"] for r in self.rows()], [False, True])

    def test_log_sync_failure_stops_further_dispatch(self):
        with self.relay():
            with patch("gateway.os.fsync", side_effect=OSError(MARKER)):
                self.call(503)
            self.call(503)
        self.assertEqual(self.fake.calls, [])


class StartupTests(unittest.TestCase):
    def test_fixed_verified_destination_ignores_proxy_and_base_url(self):
        env = {"HTTPS_PROXY": "http://example.invalid", "OPENAI_BASE_URL": "http://example.invalid"}
        with patch.dict(os.environ, env), patch("http.client.HTTPSConnection") as connection:
            gateway.openai()
            connection.assert_called_once()
            self.assertEqual(connection.call_args.args, ("api.openai.com",))
            self.assertLessEqual(connection.call_args.kwargs["timeout"], 30)
            context = connection.call_args.kwargs["context"]
            self.assertTrue(context.check_hostname)
            self.assertEqual(context.verify_mode, ssl.CERT_REQUIRED)

    def test_hidden_prompt_only_once_and_never_falls_back(self):
        def echo_warning(*args):
            warnings.warn("Cannot hide input", getpass.GetPassWarning)

        with patch.dict(os.environ, OPENAI_API_KEY=MARKER), patch("sys.stdin.isatty", return_value=True):
            with patch("getpass.getpass", return_value=KEY) as prompt:
                self.assertEqual(gateway.prompt_key(), KEY)
                prompt.assert_called_once()
            with patch("getpass.getpass", echo_warning), self.assertRaises(getpass.GetPassWarning):
                gateway.prompt_key()
        with patch("sys.stdin.isatty", return_value=False), self.assertRaises(ValueError):
            gateway.prompt_key()

    def test_no_key_or_destination_option(self):
        for flag in ("--key=", "--base-url="):
            args = ["gateway", "--log", "unused", "--cap", "1", "molt", flag + KEY]
            with patch.object(sys, "argv", args), redirect_stderr(io.StringIO()) as stderr:
                with self.assertRaises(SystemExit) as error:
                    gateway.main()
                self.assertEqual(error.exception.code, 2)
                self.assertNotIn(KEY, stderr.getvalue())

    def test_unsafe_log_paths(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "unsafe"
            path.touch(mode=0o600)
            link = path.with_suffix(".link")
            link.symlink_to(path)
            with self.assertRaises(OSError), open_log(link):
                self.fail("followed a symlink")
            path.chmod(0o644)
            with self.assertRaises(ValueError), open_log(path):
                self.fail("accepted a world-readable log")


if __name__ == "__main__":
    unittest.main()
