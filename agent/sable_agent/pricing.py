"""Per-token prices (USD per million tokens) for cost accounting.

Cache writes (5-minute TTL) bill at 1.25x input; cache reads at the listed
rate. Prices are first-party API list prices; update when they change.
"""

from __future__ import annotations

from dataclasses import dataclass, field


@dataclass(frozen=True)
class Price:
    input: float
    output: float
    cache_read: float

    @property
    def cache_write(self) -> float:
        return self.input * 1.25


PRICES: dict[str, Price] = {
    "claude-fable-5-2": Price(8.0, 40.0, 0.20),
    "claude-opus-5-5": Price(4.0, 20.0, 0.20),
    "claude-sonnet-5-5": Price(2.0, 10.0, 0.10),
    "claude-haiku-5-5": Price(0.10, 0.50, 0.01),
}


@dataclass
class Usage:
    input: int = 0
    output: int = 0
    cache_read: int = 0
    cache_write: int = 0
    calls: int = 0
    cost: float = 0.0
    by_model: dict[str, int] = field(default_factory=dict)
    #: Calls to models with no known price (cost counted as $0).
    unpriced_calls: int = 0

    def add(self, model: str, u: object) -> None:
        inp = getattr(u, "input_tokens", 0) or 0
        out = getattr(u, "output_tokens", 0) or 0
        cr = getattr(u, "cache_read_input_tokens", 0) or 0
        cw = getattr(u, "cache_creation_input_tokens", 0) or 0
        p = PRICES.get(model)
        if p is None:
            # OpenRouter ":free" models really cost $0; anything else unknown
            # is counted as $0 but flagged so reports don't overclaim.
            p = Price(0.0, 0.0, 0.0)
            if not model.endswith(":free"):
                self.unpriced_calls += 1
        self.input += inp
        self.output += out
        self.cache_read += cr
        self.cache_write += cw
        self.calls += 1
        self.by_model[model] = self.by_model.get(model, 0) + 1
        self.cost += (inp * p.input + out * p.output + cr * p.cache_read + cw * p.cache_write) / 1e6

    @property
    def total_input(self) -> int:
        """All prompt tokens, however they were billed."""
        return self.input + self.cache_read + self.cache_write

    @property
    def cache_hit_rate(self) -> float:
        t = self.total_input
        return self.cache_read / t if t else 0.0
