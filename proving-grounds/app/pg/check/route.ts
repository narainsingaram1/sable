import { NextResponse } from "next/server";
import { getStore } from "@/lib/store.ts";
import { taskById } from "@/lib/tasks.ts";

/** Grade a run: GET /pg/check?run=abc&task=ops-refund-full&answer=... */
export async function GET(req: Request) {
  const u = new URL(req.url);
  const run = u.searchParams.get("run") ?? "default";
  const t = taskById(u.searchParams.get("task") ?? "");
  if (!t) return NextResponse.json({ error: "unknown task" }, { status: 404 });
  const s = getStore(run);
  const r = t.check(s, u.searchParams.get("answer") ?? "");
  return NextResponse.json({ task: t.id, run, ...r, apiCalls: s.apiCalls, actions: s.log.length });
}
