import { NextResponse } from "next/server";
import { getStore } from "@/lib/store.ts";

/** Full run state for checkers / debugging: GET /pg/state?run=abc */
export async function GET(req: Request) {
  const run = new URL(req.url).searchParams.get("run") ?? "default";
  return NextResponse.json(getStore(run));
}
