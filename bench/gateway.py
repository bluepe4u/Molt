"""Local OpenAI Responses relay for the benchmark pilot (Python 3.12)."""

import json
from dataclasses import dataclass
from decimal import Decimal
from pathlib import Path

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
