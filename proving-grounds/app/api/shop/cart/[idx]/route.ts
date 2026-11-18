import { bad, body, ok, store } from "@/lib/server.ts";
import { logAction } from "@/lib/store.ts";
import { cartView } from "@/lib/cart.ts";

export async function PATCH(req: Request, { params }: { params: Promise<{ idx: string }> }) {
  const s = await store();
  const i = Number((await params).idx);
  const line = s.cart[i];
  if (!line) return bad("Line not found", 404);
  const qty = Number((await body<{ qty: number }>(req)).qty);
  if (!(Number.isInteger(qty) && qty >= 1 && qty <= 10)) return bad("Quantity must be between 1 and 10.");
  line.qty = qty;
  logAction(s, "cart.qty", { i, qty });
  return ok(cartView(s));
}

export async function DELETE(_req: Request, { params }: { params: Promise<{ idx: string }> }) {
  const s = await store();
  const i = Number((await params).idx);
  if (!s.cart[i]) return bad("Line not found", 404);
  const [removed] = s.cart.splice(i, 1);
  logAction(s, "cart.remove", { i, name: removed.name });
  return ok(cartView(s));
}
