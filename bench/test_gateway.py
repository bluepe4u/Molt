"""Offline checks for the benchmark relay."""

import unittest
from decimal import Decimal

from gateway import MODELS, Usage, reservation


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


if __name__ == "__main__":
    unittest.main()
