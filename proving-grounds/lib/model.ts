export type OrderStatus = "Pending" | "Paid" | "Shipped" | "Refunded" | "Cancelled";

export interface Customer {
  id: number;
  name: string;
  email: string;
  phone: string;
  city: string;
  vip: boolean;
}

export interface OrderItem {
  productId: number;
  name: string;
  qty: number;
  price: number;
}

export interface Order {
  id: number;
  customerId: number;
  items: OrderItem[];
  total: number;
  refunded: number;
  status: OrderStatus;
  createdAt: string; // YYYY-MM-DD
  notes: string[];
  carrier?: string;
  tracking?: string;
}

export interface Product {
  id: number;
  name: string;
  category: string;
  price: number;
  colors: string[];
  sizes: string[];
  rating: number;
  stock: number;
  description: string;
}

export interface CartLine {
  productId: number;
  name: string;
  price: number;
  qty: number;
  color?: string;
  size?: string;
}

export interface Address {
  name: string;
  email: string;
  street: string;
  city: string;
  zip: string;
  country: string;
}

export interface ShopOrder {
  id: string;
  lines: CartLine[];
  subtotal: number;
  discount: number;
  shipping: number;
  total: number;
  method: "Standard" | "Express";
  address: Address;
  cardLast4: string;
  coupon?: string;
}

export interface Settings {
  emailAlerts: boolean;
  smsAlerts: boolean;
  timezone: string;
  lowStockThreshold: number;
  weeklyReport: boolean;
}

export type Chaos = "latency" | "popups" | "layout" | "redesign";
export const ALL_CHAOS: Chaos[] = ["latency", "popups", "layout", "redesign"];

export interface Store {
  run: string;
  seed: number;
  chaos: Chaos[];
  task?: string;
  customers: Customer[];
  orders: Order[];
  products: Product[];
  cart: CartLine[];
  coupon?: string;
  shopOrders: ShopOrder[];
  settings: Settings;
  /** Every mutating API call, for debugging and checkers. */
  log: { at: number; action: string; detail: unknown }[];
  apiCalls: number;
}

export const COUPONS: Record<string, number> = { SAVE10: 0.1, SAVE20: 0.2 };
export const SHIPPING = { Standard: 5, Express: 15 } as const;
export const TIMEZONES = ["UTC", "America/New_York", "America/Los_Angeles", "Europe/London", "Europe/Berlin", "Asia/Tokyo"];
export const CARRIERS = ["UPS", "FedEx", "DHL", "USPS"];
export const TEST_CARD = "4242424242424242";

export const money = (n: number) => `$${n.toFixed(2)}`;
export const round2 = (n: number) => Math.round(n * 100) / 100;

export function cartTotals(cart: CartLine[], coupon?: string) {
  const subtotal = round2(cart.reduce((s, l) => s + l.price * l.qty, 0));
  const discount = round2(coupon && COUPONS[coupon] ? subtotal * COUPONS[coupon] : 0);
  return { subtotal, discount, total: round2(subtotal - discount) };
}
