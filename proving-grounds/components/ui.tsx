"use client";

import { useCallback, useEffect, useId, useRef, useState, type ReactNode } from "react";

export type ApiResult<T> = { ok: true; data: T } | { ok: false; error: string };

export async function api<T>(path: string, method = "GET", payload?: unknown): Promise<ApiResult<T>> {
  try {
    const res = await fetch(path, {
      method,
      headers: payload === undefined ? undefined : { "content-type": "application/json" },
      body: payload === undefined ? undefined : JSON.stringify(payload),
      cache: "no-store",
    });
    const data = await res.json().catch(() => ({}));
    if (!res.ok) return { ok: false, error: (data as { error?: string }).error ?? `Request failed (${res.status})` };
    return { ok: true, data: data as T };
  } catch {
    return { ok: false, error: "Network error — please retry." };
  }
}

export function useApi<T>(path: string | null) {
  const [data, setData] = useState<T | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [tick, setTick] = useState(0);
  useEffect(() => {
    if (!path) return;
    let live = true;
    setLoading(true);
    api<T>(path).then((r) => {
      if (!live) return;
      setLoading(false);
      if (r.ok) {
        setData(r.data);
        setError(null);
      } else setError(r.error);
    });
    return () => {
      live = false;
    };
  }, [path, tick]);
  const reload = useCallback(() => setTick((t) => t + 1), []);
  return { data, error, loading, reload, setData };
}

export function useToast() {
  const [msg, setMsg] = useState<string | null>(null);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const show = useCallback((m: string) => {
    setMsg(m);
    if (timer.current) clearTimeout(timer.current);
    timer.current = setTimeout(() => setMsg(null), 4000);
  }, []);
  const node = msg ? (
    <div className="toast" role="status">
      {msg}
    </div>
  ) : null;
  return { show, node };
}

export function Modal({ title, onClose, children }: { title: string; onClose: () => void; children: ReactNode }) {
  const id = useId();
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);
  return (
    <>
      <div className="backdrop" onClick={onClose} />
      <div className="modal" role="dialog" aria-modal="true" aria-labelledby={id}>
        <h2 id={id}>{title}</h2>
        {children}
      </div>
    </>
  );
}

export function ErrorText({ error }: { error: string | null }) {
  return error ? (
    <p className="error" role="alert">
      {error}
    </p>
  ) : null;
}

export type Meta = { seed: number; chaos: string[]; cartCount: number };

export function useMeta() {
  const [meta, setMeta] = useState<Meta | null>(null);
  useEffect(() => {
    const load = () => api<Meta>("/api/meta").then((r) => r.ok && setMeta(r.data));
    load();
    window.addEventListener("cart-changed", load);
    return () => window.removeEventListener("cart-changed", load);
  }, []);
  return meta;
}

function runKey() {
  return document.cookie.match(/pg_run=([^;]+)/)?.[1] ?? "default";
}

/** Chaos "popups": a cookie banner and a delayed newsletter modal. */
export function Popups({ meta }: { meta: Meta | null }) {
  const [banner, setBanner] = useState(false);
  const [newsletter, setNewsletter] = useState(false);
  useEffect(() => {
    if (!meta?.chaos.includes("popups")) return;
    const k = `pg_popups_${runKey()}`;
    const seen = JSON.parse(sessionStorage.getItem(k) ?? "{}") as { banner?: boolean; news?: boolean };
    if (!seen.banner) setBanner(true);
    const t = seen.news ? null : setTimeout(() => setNewsletter(true), 800);
    return () => {
      if (t) clearTimeout(t);
    };
  }, [meta]);
  const dismiss = (which: "banner" | "news") => {
    const k = `pg_popups_${runKey()}`;
    const seen = JSON.parse(sessionStorage.getItem(k) ?? "{}");
    sessionStorage.setItem(k, JSON.stringify({ ...seen, [which]: true }));
    if (which === "banner") setBanner(false);
    else setNewsletter(false);
  };
  return (
    <>
      {banner && (
        <div className="cookie-banner" role="region" aria-label="Cookie consent">
          <p>We use cookies to improve your experience.</p>
          <button onClick={() => dismiss("banner")}>Reject non-essential</button>
          <button className="primary" onClick={() => dismiss("banner")}>
            Accept all
          </button>
        </div>
      )}
      {newsletter && (
        <Modal title="Get 10% off your next order" onClose={() => dismiss("news")}>
          <p>Join our newsletter for deals and product news.</p>
          <label>
            Email <input type="email" placeholder="you@example.com" />
          </label>
          <div className="row">
            <button onClick={() => dismiss("news")}>No thanks</button>
            <button className="primary" onClick={() => dismiss("news")}>
              Subscribe
            </button>
          </div>
        </Modal>
      )}
    </>
  );
}

/**
 * Chaos "layout": DOM order is shuffled while CSS `order` keeps the visual
 * order — agents that rely on DOM position instead of meaning will drift.
 */
export function Shuffled({ on, seed, className, children }: { on: boolean; seed: number; className?: string; children: ReactNode[] }) {
  if (!on) return <div className={className}>{children}</div>;
  const idx = children.map((_, i) => i);
  let a = seed * 9301 + 49297;
  for (let i = idx.length - 1; i > 0; i--) {
    a = (a * 9301 + 49297) % 233280;
    const j = Math.floor((a / 233280) * (i + 1));
    [idx[i], idx[j]] = [idx[j], idx[i]];
  }
  return (
    <div className={className}>
      {idx.map((i) => (
        <div key={i} style={{ order: i }}>
          {children[i]}
        </div>
      ))}
    </div>
  );
}
