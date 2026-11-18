import { bad, body, ok, store } from "@/lib/server.ts";
import { logAction } from "@/lib/store.ts";
import { SHIPPING, TEST_CARD, cartTotals, round2, type Address } from "@/lib/model.ts";

type Checkout = { address: Address; method: "Standard" | "Express"; card: { number: string; expiry: string; cvc: string } };

export async function POST(req: Request) {
  const s = await store();
  const b = await body<Checkout>(req);
  if (!s.cart.length) return bad("Your cart is empty.");
  const a = b.address;
  if (!a || !a.name || !a.email || !a.street || !a.city || !a.zip || !a.country) return bad("Shipping address is incomplete.");
  if (b.method !== "Standard" && b.method !== "Express") return bad("Choose a shipping method.");
  const num = String(b.card?.number ?? "").replace(/\s+/g, "");
  if (num !== TEST_CARD) return bad("Card declined. Use the test card 4242 4242 4242 4242.");
  if (!/^\d{2}\/\d{2}$/.test(String(b.card?.expiry ?? ""))) return bad("Expiry must look like MM/YY.");
  if (!/^\d{3,4}$/.test(String(b.card?.cvc ?? ""))) return bad("CVC must be 3 or 4 digits.");
  const t = cartTotals(s.cart, s.coupon);
  const shipping = SHIPPING[b.method];
  const order = {
    id: `SL-${1000 + s.shopOrders.length + 1}`,
    lines: s.cart.map((l) => ({ ...l })),
    subtotal: t.subtotal,
    discount: t.discount,
    shipping,
    total: round2(t.total + shipping),
    method: b.method,
    address: { ...a },
    cardLast4: num.slice(-4),
    ...(s.coupon ? { coupon: s.coupon } : {}),
  };
  s.shopOrders.push(order);
  s.cart = [];
  s.coupon = undefined;
  logAction(s, "checkout", { id: order.id });
  return ok({ order });
}
