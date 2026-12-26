"""Offline checks for the benchmark relay."""

import tempfile
import unittest
from pathlib import Path
from decimal import Decimal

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


if __name__ == "__main__":
    unittest.main()
