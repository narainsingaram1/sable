import { bad, body, ok, store } from "@/lib/server.ts";
import { logAction } from "@/lib/store.ts";
import type { Customer } from "@/lib/model.ts";

export async function GET(_req: Request, { params }: { params: Promise<{ id: string }> }) {
  const s = await store();
  const id = Number((await params).id);
  const c = s.customers.find((x) => x.id === id);
  if (!c) return bad("Customer not found", 404);
  return ok({ customer: c, orders: s.orders.filter((o) => o.customerId === c.id) });
}

export async function PUT(req: Request, { params }: { params: Promise<{ id: string }> }) {
  const s = await store();
  const id = Number((await params).id);
  const c = s.customers.find((x) => x.id === id);
  if (!c) return bad("Customer not found", 404);
  const b = await body<Customer>(req);
  if (b.email !== undefined && !/^[^@\s]+@[^@\s]+\.[^@\s]+$/.test(String(b.email))) return bad("Enter a valid email address.");
  if (b.email !== undefined) c.email = String(b.email).trim();
  if (b.phone !== undefined) c.phone = String(b.phone).trim();
  if (b.city !== undefined) c.city = String(b.city).trim();
  if (b.vip !== undefined) c.vip = !!b.vip;
  logAction(s, "customer.update", { id: c.id, ...b });
  return ok({ customer: c });
}
