import { ok, store } from "@/lib/server.ts";

export async function GET(req: Request) {
  const s = await store();
  const q = (new URL(req.url).searchParams.get("q") ?? "").trim().toLowerCase();
  const rows = s.customers
    .filter((c) => !q || c.name.toLowerCase().includes(q) || c.email.toLowerCase().includes(q))
    .map((c) => ({ ...c, orders: s.orders.filter((o) => o.customerId === c.id).length }));
  return ok({ rows });
}
