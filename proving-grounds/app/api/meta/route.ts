import { NextResponse } from "next/server";
import { getStore } from "@/lib/store.ts";
import { runId } from "@/lib/server.ts";

export async function GET() {
  const s = getStore(await runId());
  return NextResponse.json({ seed: s.seed, chaos: s.chaos, cartCount: s.cart.reduce((t, l) => t + l.qty, 0) });
}
