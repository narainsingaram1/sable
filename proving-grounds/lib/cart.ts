import { cartTotals, type Store } from "./model.ts";

export const cartView = (s: Store) => ({ lines: s.cart, coupon: s.coupon ?? null, ...cartTotals(s.cart, s.coupon) });
