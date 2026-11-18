"""Build Messages API requests with the defaults this project relies on."""

from __future__ import annotations

from typing import Any, Protocol

FALLBACK_BETA = "server-side-fallback-2026-07-01"
# Models that accept the server-side `fallbacks` parameter.
FALLBACK_MODELS = {"claude-fable-5-2", "claude-opus-5-5", "claude-sonnet-5-5"}


class LLM(Protocol):
    def create(self, **kwargs: Any) -> Any: ...


class AnthropicLLM:
    """Real client. Credentials come from the environment
    (ANTHROPIC_API_KEY or an `ant auth login` profile)."""

    def __init__(self) -> None:
        import anthropic

        self.client = anthropic.Anthropic(max_retries=4)

    def create(self, **kwargs: Any) -> Any:
        return self.client.beta.messages.create(**kwargs)


def request(model: str, effort: str, system: str, tools: list, messages: list, max_tokens: int = 16000) -> dict:
    kw: dict[str, Any] = {
        "model": model,
        "max_tokens": max_tokens,
        "system": system,
        "tools": tools,
        "messages": messages,
        # Cache the whole prefix up to the latest message every turn: the
        # history is append-only, so each call re-reads the previous one.
        "cache_control": {"type": "ephemeral"},
        "output_config": {"effort": effort},
        "betas": [],
    }
    if model in FALLBACK_MODELS:
        # On a safety decline, re-run on a fallback model inside the same call.
        kw["betas"].append(FALLBACK_BETA)
        kw["fallbacks"] = "default"
    if not kw["betas"]:
        del kw["betas"]
    return kw
