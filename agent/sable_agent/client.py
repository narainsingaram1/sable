"""Thin HTTP client for sable-server."""

from __future__ import annotations

from typing import Any

import httpx


class SableError(RuntimeError):
    pass


class SableClient:
    def __init__(self, base_url: str = "http://127.0.0.1:7400", timeout: float = 120.0):
        self.http = httpx.Client(base_url=base_url, timeout=timeout)

    def _req(self, method: str, path: str, **kw: Any) -> dict:
        r = self.http.request(method, path, **kw)
        try:
            data = r.json()
        except ValueError:
            data = {"error": r.text}
        if r.status_code >= 400:
            raise SableError(data.get("error") or r.text)
        return data

    def create_session(self) -> str:
        return self._req("POST", "/v1/sessions")["session_id"]

    def close(self, sid: str) -> None:
        try:
            self._req("DELETE", f"/v1/sessions/{sid}")
        except SableError:
            pass

    def navigate(self, sid: str, url: str) -> dict:
        return self._req("POST", f"/v1/sessions/{sid}/navigate", json={"url": url})

    def observe(self, sid: str, mode: str = "auto") -> dict:
        return self._req("GET", f"/v1/sessions/{sid}/observe", params={"mode": mode})

    def act(self, sid: str, ops: list[dict]) -> dict:
        return self._req("POST", f"/v1/sessions/{sid}/act", json={"ops": ops})

    def look(self, sid: str, element_id: str) -> dict:
        return self._req("POST", f"/v1/sessions/{sid}/look", json={"id": element_id})

    def screenshot(self, sid: str) -> dict:
        return self._req("GET", f"/v1/sessions/{sid}/screenshot")

    def raw(self, sid: str, **action: Any) -> dict:
        return self._req("POST", f"/v1/sessions/{sid}/raw", json=action)
