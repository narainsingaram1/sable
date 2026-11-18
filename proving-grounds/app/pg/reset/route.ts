import { NextResponse } from "next/server";
import { resetStore } from "@/lib/store.ts";
import { taskById } from "@/lib/tasks.ts";
import { ALL_CHAOS, type Chaos } from "@/lib/model.ts";

/**
 * Start a run: GET /pg/reset?run=abc&seed=1&task=ops-refund-full[&chaos=popups,latency][&next=/ops]
 * Creates a fresh store, applies the task's setup, sets the run cookie and
 * redirects to the task's start page (or `next`).
 */
export async function GET(req: Request) {
  const u = new URL(req.url);
  const run = u.searchParams.get("run") || crypto.randomUUID();
  const seed = Number(u.searchParams.get("seed") ?? 1) || 1;
  const task = u.searchParams.get("task") ?? undefined;
  const t = task ? taskById(task) : undefined;
  if (task && !t) return NextResponse.json({ error: `unknown task ${task}` }, { status: 404 });
  const extra = (u.searchParams.get("chaos") ?? "").split(",").filter((c): c is Chaos => ALL_CHAOS.includes(c as Chaos));
  const chaos = [...new Set([...(t?.chaos ?? []), ...extra])];
  const s = resetStore(run, seed, chaos, task);
  t?.setup?.(s);
  const next = u.searchParams.get("next") ?? t?.start ?? "/";
  const res = NextResponse.redirect(new URL(next.startsWith("/") ? next : "/", u.origin), 303);
  res.cookies.set("pg_run", run, { path: "/", httpOnly: false, sameSite: "lax" });
  return res;
}
