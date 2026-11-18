import { cookies } from "next/headers";
import { NextResponse } from "next/server";
import { getStore } from "./store.ts";
import { rng } from "./rng.ts";
import type { Store } from "./model.ts";

export async function runId(): Promise<string> {
  return (await cookies()).get("pg_run")?.value ?? "default";
}

/** Load the caller's store and apply chaos latency (deterministic per call). */
export async function store(): Promise<Store> {
  const s = getStore(await runId());
  s.apiCalls++;
  if (s.chaos.includes("latency")) {
    const r = rng(s.seed * 7919 + s.apiCalls);
    await new Promise((res) => setTimeout(res, r.int(80, 1200)));
  }
  return s;
}

export const ok = (data: unknown) => NextResponse.json(data);
export const bad = (message: string, status = 400) => NextResponse.json({ error: message }, { status });

export async function body<T>(req: Request): Promise<Partial<T>> {
  try {
    return (await req.json()) as Partial<T>;
  } catch {
    return {};
  }
}
