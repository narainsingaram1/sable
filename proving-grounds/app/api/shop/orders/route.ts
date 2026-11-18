import { ok, store } from "@/lib/server.ts";

export async function GET() {
  return ok({ rows: (await store()).shopOrders });
}
