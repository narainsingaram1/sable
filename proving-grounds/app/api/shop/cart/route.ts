import { bad, body, ok, store } from "@/lib/server.ts";
import { logAction } from "@/lib/store.ts";
import { cartView } from "@/lib/cart.ts";

export async function GET() {
  return ok(cartView(await store()));
}

type Add = { productId: number; qty: number; color: string; size: string };

export async function POST(req: Request) {
  const s = await store();
  const b = await body<Add>(req);
  const p = s.products.find((x) => x.id === Number(b.productId));
  if (!p) return bad("Product not found", 404);
  const qty = Number(b.qty ?? 1);
  if (!(Number.isInteger(qty) && qty >= 1 && qty <= 10)) return bad("Quantity must be between 1 and 10.");
  if (p.sizes.length && !p.sizes.includes(String(b.size))) return bad("Please choose a size.");
  if (p.colors.length > 1 && !p.colors.includes(String(b.color))) return bad("Please choose a color.");
  const color = p.colors.length > 1 ? String(b.color) : p.colors[0];
  const size = p.sizes.length ? String(b.size) : undefined;
  const existing = s.cart.find((l) => l.productId === p.id && l.color === color && l.size === size);
  if (existing) existing.qty += qty;
  else s.cart.push({ productId: p.id, name: p.name, price: p.price, qty, color, ...(size ? { size } : {}) });
  logAction(s, "cart.add", { productId: p.id, qty, color, size });
  return ok(cartView(s));
}
