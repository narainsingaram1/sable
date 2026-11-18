import { bad, ok, store } from "@/lib/server.ts";

export async function GET(_req: Request, { params }: { params: Promise<{ id: string }> }) {
  const s = await store();
  const id = Number((await params).id);
  const o = s.orders.find((x) => x.id === id);
  if (!o) return bad("Order not found", 404);
  return ok({ order: o, customer: s.customers.find((c) => c.id === o.customerId) });
}
