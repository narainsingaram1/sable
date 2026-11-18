import { bad, body, ok, store } from "@/lib/server.ts";
import { logAction } from "@/lib/store.ts";
import { COUPONS } from "@/lib/model.ts";
import { cartView } from "@/lib/cart.ts";

export async function POST(req: Request) {
  const s = await store();
  const code = String((await body<{ code: string }>(req)).code ?? "").trim().toUpperCase();
  if (!COUPONS[code]) return bad(`Coupon "${code}" is not valid.`);
  if (!s.cart.length) return bad("Your cart is empty.");
  s.coupon = code;
  logAction(s, "cart.coupon", { code });
  return ok(cartView(s));
}
