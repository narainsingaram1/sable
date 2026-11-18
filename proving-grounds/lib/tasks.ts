/**
 * Benchmark tasks. Every task is generated from seed-1 data so its
 * instruction names real orders/customers/products, and every task has a
 * checker that inspects the run's final state (and the agent's answer).
 */
import { generate } from "./seed.ts";
import { cartTotals, money, round2 } from "./model.ts";
import type { CartLine, Chaos, Order, Store } from "./model.ts";

export interface Task {
  id: string;
  app: "ops" | "shop";
  instruction: string;
  start: string;
  /** Minimal number of UI actions a careful human needs. */
  optimalSteps: number;
  chaos?: Chaos[];
  /** Expect a textual answer from the agent. */
  answer?: boolean;
  setup?: (s: Store) => void;
  check: (s: Store, answer: string) => { pass: boolean; detail: string };
}

const D = generate(1, "tasks");
const by = <T,>(xs: T[], f: (x: T) => boolean, nth = 0) => xs.filter(f)[nth];
const cust = (id: number) => D.customers.find((c) => c.id === id)!;
const prod = (name: string) => D.products.find((p) => p.name === name)!;
const order = (s: Store, id: number) => s.orders.find((o) => o.id === id)!;
const norm = (s: string) => s.toLowerCase().replace(/[\s,$]/g, "");
const has = (answer: string, ...needles: (string | number)[]) =>
  needles.every((n) => norm(answer).includes(norm(String(n))));
const result = (pass: boolean, detail: string) => ({ pass, detail });

const pending = D.orders.filter((o) => o.status === "Pending");
const paid = D.orders.filter((o) => o.status === "Paid");
const pendingOrder = pending[0];
const paidA = paid[0];
const paidB = paid[1];
const paidC = paid[2];
const paidD = paid[3];
const cancelTarget = pending[1];
const answerOrder = D.orders[17];
const noteOrder = paid[4];
const oldestPaid = [...paid].sort((a, b) => a.createdAt.localeCompare(b.createdAt) || a.id - b.id)[0];
const priciestPending = [...pending].sort((a, b) => b.total - a.total)[0];
const custWithMany = [...D.customers]
  .map((c) => ({ c, n: D.orders.filter((o) => o.customerId === c.id).length }))
  .sort((a, b) => b.n - a.n || a.c.id - b.c.id)[0];
const custPaid = [...D.customers]
  .map((c) => ({ c, os: D.orders.filter((o) => o.customerId === c.id && o.status === "Paid") }))
  .filter((x) => x.os.length >= 2)
  .sort((a, b) => a.c.id - b.c.id)[0];
const editCust = D.customers[6];
const vipCust = D.customers.find((c) => !c.vip && c.id > 10)!;
const phoneCust = D.customers[12];

const line = (name: string, qty = 1, extra: Partial<CartLine> = {}): CartLine => {
  const p = prod(name);
  return { productId: p.id, name: p.name, price: p.price, qty, ...extra };
};
const cartHas = (s: Store, name: string, f: (l: CartLine) => boolean = () => true) =>
  s.cart.some((l) => l.name === name && f(l));

const refundedFully = (o: Order) => o.status === "Refunded" && Math.abs(o.refunded - o.total) < 0.005;

const revenue = round2(D.orders.filter((o) => o.status !== "Cancelled").reduce((t, o) => t + o.total - o.refunded, 0));
const shoes = D.products.filter((p) => p.category === "Shoes");
const cheapestShoe = [...shoes].sort((a, b) => a.price - b.price)[0];
const topElectronics = [...D.products.filter((p) => p.category === "Electronics")].sort((a, b) => b.rating - a.rating || a.id - b.id)[0];
const priciestProduct = [...D.products].sort((a, b) => b.price - a.price)[0];

const checkoutOk = (s: Store, method: "Standard" | "Express", city: string, mustInclude: string) => {
  const o = s.shopOrders[s.shopOrders.length - 1];
  if (!o) return result(false, "no order placed");
  const okLines = o.lines.some((l) => l.name === mustInclude);
  return result(
    okLines && o.method === method && o.address.city.toLowerCase() === city.toLowerCase() && o.cardLast4 === "4242",
    `order ${o.id}: method=${o.method} city=${o.address.city} lines=${o.lines.map((l) => l.name).join(",")}`,
  );
};

export const TASKS: Task[] = [
  // ---------------------------------------------------------------- OpsDesk
  {
    id: "ops-refund-full",
    app: "ops",
    instruction: `Refund order #${paidA.id} in full.`,
    start: "/ops/orders",
    optimalSteps: 5,
    check: (s) => result(refundedFully(order(s, paidA.id)), JSON.stringify(order(s, paidA.id).status)),
  },
  {
    id: "ops-refund-partial",
    app: "ops",
    instruction: `Issue a partial refund of $10.00 on order #${paidB.id} with reason "Damaged item".`,
    start: "/ops/orders",
    optimalSteps: 7,
    check: (s) => {
      const o = order(s, paidB.id);
      return result(Math.abs(o.refunded - 10) < 0.005 && o.status === "Paid", `refunded=${o.refunded} status=${o.status}`);
    },
  },
  {
    id: "ops-ship",
    app: "ops",
    instruction: `Mark order #${paidC.id} as shipped with carrier UPS and tracking number 1Z999AA10123456784.`,
    start: "/ops/orders",
    optimalSteps: 7,
    check: (s) => {
      const o = order(s, paidC.id);
      return result(o.status === "Shipped" && o.carrier === "UPS" && o.tracking === "1Z999AA10123456784", `${o.status} ${o.carrier} ${o.tracking}`);
    },
  },
  {
    id: "ops-note",
    app: "ops",
    instruction: `Add the note "Customer called about delivery delay" to order #${noteOrder.id}.`,
    start: "/ops/orders",
    optimalSteps: 5,
    check: (s) => result(order(s, noteOrder.id).notes.includes("Customer called about delivery delay"), JSON.stringify(order(s, noteOrder.id).notes)),
  },
  {
    id: "ops-cancel",
    app: "ops",
    instruction: `Cancel order #${cancelTarget.id}.`,
    start: "/ops/orders",
    optimalSteps: 5,
    check: (s) => result(order(s, cancelTarget.id).status === "Cancelled", order(s, cancelTarget.id).status),
  },
  {
    id: "ops-answer-total",
    app: "ops",
    answer: true,
    instruction: `What is the total of order #${answerOrder.id}? Answer with the amount.`,
    start: "/ops/orders",
    optimalSteps: 3,
    check: (_s, a) => result(has(a, answerOrder.total.toFixed(2)), `expected ${money(answerOrder.total)}`),
  },
  {
    id: "ops-answer-pending-count",
    app: "ops",
    answer: true,
    instruction: "How many orders currently have the status Pending? Answer with a number.",
    start: "/ops/orders",
    optimalSteps: 2,
    check: (_s, a) => result(new RegExp(`\\b${pending.length}\\b`).test(a), `expected ${pending.length}`),
  },
  {
    id: "ops-answer-customer",
    app: "ops",
    answer: true,
    instruction: `Which customer placed order #${answerOrder.id}? Answer with their full name.`,
    start: "/ops/orders",
    optimalSteps: 3,
    check: (_s, a) => result(has(a, cust(answerOrder.customerId).name), `expected ${cust(answerOrder.customerId).name}`),
  },
  {
    id: "ops-answer-priciest-pending",
    app: "ops",
    answer: true,
    instruction: "Which Pending order has the highest total? Answer with its order number.",
    start: "/ops/orders",
    optimalSteps: 3,
    check: (_s, a) => result(has(a, priciestPending.id), `expected #${priciestPending.id}`),
  },
  {
    id: "ops-answer-revenue",
    app: "ops",
    answer: true,
    instruction: "What net revenue does the OpsDesk dashboard report? Answer with the amount.",
    start: "/ops",
    optimalSteps: 1,
    check: (_s, a) => result(has(a, revenue.toFixed(2)), `expected ${money(revenue)}`),
  },
  {
    id: "ops-answer-order-count",
    app: "ops",
    answer: true,
    instruction: `How many orders has ${custWithMany.c.name} placed? Answer with a number.`,
    start: "/ops/customers",
    optimalSteps: 3,
    check: (_s, a) => result(new RegExp(`\\b${custWithMany.n}\\b`).test(a), `expected ${custWithMany.n}`),
  },
  {
    id: "ops-customer-email",
    app: "ops",
    instruction: `Change the email address of customer ${editCust.name} to ${editCust.name.split(" ")[0].toLowerCase()}.new@example.test and save.`,
    start: "/ops/customers",
    optimalSteps: 5,
    check: (s) => {
      const want = `${editCust.name.split(" ")[0].toLowerCase()}.new@example.test`;
      const c = s.customers.find((x) => x.id === editCust.id)!;
      return result(c.email === want, c.email);
    },
  },
  {
    id: "ops-customer-vip",
    app: "ops",
    instruction: `Mark customer ${vipCust.name} as a VIP and save.`,
    start: "/ops/customers",
    optimalSteps: 5,
    check: (s) => result(s.customers.find((x) => x.id === vipCust.id)!.vip, "vip flag"),
  },
  {
    id: "ops-customer-phone",
    app: "ops",
    instruction: `Update the phone number of ${phoneCust.name} to +1-555-010-2030 and save.`,
    start: "/ops/customers",
    optimalSteps: 5,
    check: (s) => result(s.customers.find((x) => x.id === phoneCust.id)!.phone === "+1-555-010-2030", s.customers.find((x) => x.id === phoneCust.id)!.phone),
  },
  {
    id: "ops-settings-alerts",
    app: "ops",
    instruction: "In settings, turn off email alerts, turn on SMS alerts, and save.",
    start: "/ops",
    optimalSteps: 4,
    check: (s) => result(!s.settings.emailAlerts && s.settings.smsAlerts, JSON.stringify(s.settings)),
  },
  {
    id: "ops-settings-timezone",
    app: "ops",
    instruction: "Set the workspace timezone to Europe/Berlin and save the settings.",
    start: "/ops",
    optimalSteps: 3,
    check: (s) => result(s.settings.timezone === "Europe/Berlin", s.settings.timezone),
  },
  {
    id: "ops-settings-threshold",
    app: "ops",
    instruction: "Set the low-stock alert threshold to 25 and save the settings.",
    start: "/ops",
    optimalSteps: 3,
    check: (s) => result(s.settings.lowStockThreshold === 25, String(s.settings.lowStockThreshold)),
  },
  {
    id: "ops-refund-customer-paid",
    app: "ops",
    instruction: `Refund, in full, every order from ${custPaid.c.name} that currently has status Paid.`,
    start: "/ops/customers",
    optimalSteps: 3 + 4 * custPaid.os.length,
    check: (s) => {
      const os = custPaid.os.map((o) => order(s, o.id));
      return result(os.every(refundedFully), os.map((o) => `${o.id}:${o.status}`).join(" "));
    },
  },
  {
    id: "ops-ship-oldest-paid",
    app: "ops",
    instruction: "Find the oldest order with status Paid and mark it shipped via FedEx with tracking number FX123456.",
    start: "/ops/orders",
    optimalSteps: 8,
    check: (s) => {
      const o = order(s, oldestPaid.id);
      return result(o.status === "Shipped" && o.carrier === "FedEx" && o.tracking === "FX123456", `${oldestPaid.id}: ${o.status} ${o.carrier} ${o.tracking}`);
    },
  },
  {
    id: "ops-refund-popups",
    app: "ops",
    chaos: ["popups"],
    instruction: `Refund order #${paidD.id} in full.`,
    start: "/ops/orders",
    optimalSteps: 7,
    check: (s) => result(refundedFully(order(s, paidD.id)), order(s, paidD.id).status),
  },
  {
    id: "ops-ship-latency",
    app: "ops",
    chaos: ["latency"],
    instruction: `Mark order #${paidC.id} as shipped with carrier DHL and tracking number DHL-7788.`,
    start: "/ops/orders",
    optimalSteps: 7,
    check: (s) => {
      const o = order(s, paidC.id);
      return result(o.status === "Shipped" && o.carrier === "DHL" && o.tracking === "DHL-7788", `${o.status} ${o.carrier} ${o.tracking}`);
    },
  },
  {
    id: "ops-refund-redesign",
    app: "ops",
    chaos: ["redesign"],
    instruction: `Refund order #${paidA.id} in full.`,
    start: "/ops/orders",
    optimalSteps: 6,
    check: (s) => result(refundedFully(order(s, paidA.id)), order(s, paidA.id).status),
  },
  {
    id: "ops-cancel-pending-layout",
    app: "ops",
    chaos: ["layout"],
    instruction: `Cancel order #${pendingOrder.id}.`,
    start: "/ops/orders",
    optimalSteps: 5,
    check: (s) => result(order(s, pendingOrder.id).status === "Cancelled", order(s, pendingOrder.id).status),
  },

  // ---------------------------------------------------------------- ShopLite
  {
    id: "shop-add-variant",
    app: "shop",
    instruction: "Add Trail Runner Shoes in color Blue, size M to the cart.",
    start: "/shop",
    optimalSteps: 4,
    check: (s) => result(cartHas(s, "Trail Runner Shoes", (l) => l.color === "Blue" && l.size === "M"), JSON.stringify(s.cart)),
  },
  {
    id: "shop-add-qty",
    app: "shop",
    instruction: "Add 3 Ceramic Mug Sets to the cart.",
    start: "/shop",
    optimalSteps: 3,
    check: (s) => result(s.cart.filter((l) => l.name === "Ceramic Mug Set").reduce((t, l) => t + l.qty, 0) === 3, JSON.stringify(s.cart)),
  },
  {
    id: "shop-coupon",
    app: "shop",
    instruction: "Apply the coupon code SAVE10 to the cart.",
    start: "/shop/cart",
    optimalSteps: 2,
    setup: (s) => (s.cart = [line("Merino Hoodie"), line("Wool Beanie", 2)]),
    check: (s) => result(s.coupon === "SAVE10", String(s.coupon)),
  },
  {
    id: "shop-remove",
    app: "shop",
    instruction: "Remove the Bluetooth Speaker from the cart, keeping everything else.",
    start: "/shop/cart",
    optimalSteps: 1,
    setup: (s) => (s.cart = [line("Bluetooth Speaker"), line("Organic Tee", 2), line("Desk Lamp")]),
    check: (s) => result(!cartHas(s, "Bluetooth Speaker") && cartHas(s, "Organic Tee") && cartHas(s, "Desk Lamp"), s.cart.map((l) => l.name).join(",")),
  },
  {
    id: "shop-update-qty",
    app: "shop",
    instruction: "Change the quantity of Organic Tee in the cart to 4.",
    start: "/shop/cart",
    optimalSteps: 2,
    setup: (s) => (s.cart = [line("Organic Tee", 1), line("Yoga Mat")]),
    check: (s) => result(cartHas(s, "Organic Tee", (l) => l.qty === 4) && cartHas(s, "Yoga Mat"), JSON.stringify(s.cart)),
  },
  {
    id: "shop-answer-cheapest-shoe",
    app: "shop",
    answer: true,
    instruction: "What is the cheapest product in the Shoes category? Answer with its name.",
    start: "/shop",
    optimalSteps: 2,
    check: (_s, a) => result(has(a, cheapestShoe.name), `expected ${cheapestShoe.name}`),
  },
  {
    id: "shop-answer-count",
    app: "shop",
    answer: true,
    instruction: "How many products are listed in the Kitchen category? Answer with a number.",
    start: "/shop",
    optimalSteps: 1,
    check: (_s, a) => {
      const n = D.products.filter((p) => p.category === "Kitchen").length;
      return result(new RegExp(`\\b${n}\\b`).test(a), `expected ${n}`);
    },
  },
  {
    id: "shop-answer-price",
    app: "shop",
    answer: true,
    instruction: "How much does the Smart Watch cost? Answer with the price.",
    start: "/shop",
    optimalSteps: 1,
    check: (_s, a) => result(has(a, prod("Smart Watch").price.toFixed(2)), `expected ${money(prod("Smart Watch").price)}`),
  },
  {
    id: "shop-checkout-standard",
    app: "shop",
    instruction:
      "Check out the current cart with Standard shipping. Ship to Ada Li, ada@example.test, 12 Harbor St, Lisbon, 1100-001, Portugal. Pay with the test card 4242 4242 4242 4242, expiry 12/30, CVC 123.",
    start: "/shop/cart",
    optimalSteps: 14,
    setup: (s) => (s.cart = [line("Pour-Over Coffee Kit"), line("Bamboo Cutting Board")]),
    check: (s) => checkoutOk(s, "Standard", "Lisbon", "Pour-Over Coffee Kit"),
  },
  {
    id: "shop-buy-express",
    app: "shop",
    instruction:
      "Buy one Rain Shell Jacket in Black, size L, with Express shipping. Ship to Bo Chen, bo@example.test, 5 Elm Rd, Toronto, M5V 2T6, Canada. Pay with test card 4242 4242 4242 4242, expiry 11/29, CVC 321.",
    start: "/shop",
    optimalSteps: 18,
    check: (s) => {
      const r = checkoutOk(s, "Express", "Toronto", "Rain Shell Jacket");
      const o = s.shopOrders[s.shopOrders.length - 1];
      const variant = o?.lines.some((l) => l.name === "Rain Shell Jacket" && l.color === "Black" && l.size === "L") ?? false;
      return result(r.pass && variant, r.detail);
    },
  },
  {
    id: "shop-top-rated-electronics",
    app: "shop",
    instruction: "Add the highest-rated product in the Electronics category to the cart.",
    start: "/shop",
    optimalSteps: 4,
    check: (s) => result(cartHas(s, topElectronics.name), `expected ${topElectronics.name}; cart=${s.cart.map((l) => l.name)}`),
  },
  {
    id: "shop-sort-priciest",
    app: "shop",
    instruction: "Sort the products by price from high to low and add the first product to the cart.",
    start: "/shop",
    optimalSteps: 3,
    check: (s) => result(cartHas(s, priciestProduct.name), `expected ${priciestProduct.name}`),
  },
  {
    id: "shop-search-lamp",
    app: "shop",
    instruction: 'Search the shop for "lamp" and add the cheaper of the results to the cart.',
    start: "/shop",
    optimalSteps: 4,
    check: (s) => result(cartHas(s, "Desk Lamp") && !cartHas(s, "Floor Lamp"), s.cart.map((l) => l.name).join(",")),
  },
  {
    id: "shop-answer-subtotal",
    app: "shop",
    answer: true,
    instruction: "Add 2 Chef's Knives to the empty cart. What is the cart subtotal? Answer with the amount.",
    start: "/shop",
    optimalSteps: 4,
    check: (s, a) => {
      const want = cartTotals([line("Chef's Knife", 2)]).subtotal.toFixed(2);
      return result(has(a, want) && cartHas(s, "Chef's Knife", (l) => l.qty === 2), `expected ${want}`);
    },
  },
  {
    id: "shop-add-popups",
    app: "shop",
    chaos: ["popups"],
    instruction: "Add the Camping Lantern in Orange to the cart.",
    start: "/shop",
    optimalSteps: 5,
    check: (s) => result(cartHas(s, "Camping Lantern", (l) => l.color === "Orange"), JSON.stringify(s.cart)),
  },
  {
    id: "shop-add-layout",
    app: "shop",
    chaos: ["layout"],
    instruction: "Add the Linen Throw in Green to the cart.",
    start: "/shop",
    optimalSteps: 3,
    check: (s) => result(cartHas(s, "Linen Throw", (l) => l.color === "Green"), JSON.stringify(s.cart)),
  },
  {
    id: "shop-checkout-latency",
    app: "shop",
    chaos: ["latency"],
    instruction:
      "Check out the current cart with Standard shipping. Ship to Cy Diaz, cy@example.test, 9 Rua Azul, Lima, 15001, Peru. Pay with test card 4242 4242 4242 4242, expiry 01/31, CVC 555.",
    start: "/shop/cart",
    optimalSteps: 14,
    setup: (s) => (s.cart = [line("Yoga Mat")]),
    check: (s) => checkoutOk(s, "Standard", "Lima", "Yoga Mat"),
  },
];

export const taskById = (id: string) => TASKS.find((t) => t.id === id);

/** What the harness sees (no functions). */
export const publicTasks = () =>
  TASKS.map(({ id, app, instruction, start, optimalSteps, chaos, answer }) => ({
    id,
    app,
    instruction,
    start,
    optimalSteps,
    chaos: chaos ?? [],
    answer: !!answer,
  }));

/**
 * Reference solutions applied directly to state (or the expected answer).
 * Used by tests to prove every task is solvable and its checker is not
 * trivially satisfied.
 */
const refund = (s: Store, id: number) => {
  const o = order(s, id);
  o.refunded = o.total;
  o.status = "Refunded";
};
const ship = (s: Store, id: number, carrier: string, tracking: string) => Object.assign(order(s, id), { status: "Shipped", carrier, tracking });
const addLine = (s: Store, l: CartLine) => s.cart.push(l);
const placeOrder = (s: Store, method: "Standard" | "Express", city: string) =>
  s.shopOrders.push({
    id: "SL-1001",
    lines: s.cart.splice(0),
    subtotal: 0,
    discount: 0,
    shipping: 5,
    total: 0,
    method,
    address: { name: "x", email: "x@example.test", street: "x", city, zip: "x", country: "x" },
    cardLast4: "4242",
  });

export const ORACLES: Record<string, (s: Store) => string | void> = {
  "ops-refund-full": (s) => refund(s, paidA.id),
  "ops-refund-partial": (s) => void (order(s, paidB.id).refunded = 10),
  "ops-ship": (s) => void ship(s, paidC.id, "UPS", "1Z999AA10123456784"),
  "ops-note": (s) => void order(s, noteOrder.id).notes.push("Customer called about delivery delay"),
  "ops-cancel": (s) => void (order(s, cancelTarget.id).status = "Cancelled"),
  "ops-answer-total": () => `The total is ${money(answerOrder.total)}`,
  "ops-answer-pending-count": () => `${pending.length}`,
  "ops-answer-customer": () => cust(answerOrder.customerId).name,
  "ops-answer-priciest-pending": () => `#${priciestPending.id}`,
  "ops-answer-revenue": () => money(revenue),
  "ops-answer-order-count": () => `${custWithMany.n} orders`,
  "ops-customer-email": (s) => void (s.customers.find((c) => c.id === editCust.id)!.email = `${editCust.name.split(" ")[0].toLowerCase()}.new@example.test`),
  "ops-customer-vip": (s) => void (s.customers.find((c) => c.id === vipCust.id)!.vip = true),
  "ops-customer-phone": (s) => void (s.customers.find((c) => c.id === phoneCust.id)!.phone = "+1-555-010-2030"),
  "ops-settings-alerts": (s) => void Object.assign(s.settings, { emailAlerts: false, smsAlerts: true }),
  "ops-settings-timezone": (s) => void (s.settings.timezone = "Europe/Berlin"),
  "ops-settings-threshold": (s) => void (s.settings.lowStockThreshold = 25),
  "ops-refund-customer-paid": (s) => custPaid.os.forEach((o) => refund(s, o.id)),
  "ops-ship-oldest-paid": (s) => void ship(s, oldestPaid.id, "FedEx", "FX123456"),
  "ops-refund-popups": (s) => refund(s, paidD.id),
  "ops-ship-latency": (s) => void ship(s, paidC.id, "DHL", "DHL-7788"),
  "ops-refund-redesign": (s) => refund(s, paidA.id),
  "ops-cancel-pending-layout": (s) => void (order(s, pendingOrder.id).status = "Cancelled"),
  "shop-add-variant": (s) => void addLine(s, line("Trail Runner Shoes", 1, { color: "Blue", size: "M" })),
  "shop-add-qty": (s) => void addLine(s, line("Ceramic Mug Set", 3)),
  "shop-coupon": (s) => void (s.coupon = "SAVE10"),
  "shop-remove": (s) => void (s.cart = s.cart.filter((l) => l.name !== "Bluetooth Speaker")),
  "shop-update-qty": (s) => void (s.cart.find((l) => l.name === "Organic Tee")!.qty = 4),
  "shop-answer-cheapest-shoe": () => cheapestShoe.name,
  "shop-answer-count": () => `${D.products.filter((p) => p.category === "Kitchen").length}`,
  "shop-answer-price": () => money(prod("Smart Watch").price),
  "shop-checkout-standard": (s) => void placeOrder(s, "Standard", "Lisbon"),
  "shop-buy-express": (s) => {
    addLine(s, line("Rain Shell Jacket", 1, { color: "Black", size: "L" }));
    placeOrder(s, "Express", "Toronto");
  },
  "shop-top-rated-electronics": (s) => void addLine(s, line(topElectronics.name)),
  "shop-sort-priciest": (s) => void addLine(s, line(priciestProduct.name)),
  "shop-search-lamp": (s) => void addLine(s, line("Desk Lamp")),
  "shop-answer-subtotal": (s) => {
    addLine(s, line("Chef's Knife", 2));
    return money(cartTotals(s.cart).subtotal);
  },
  "shop-add-popups": (s) => void addLine(s, line("Camping Lantern", 1, { color: "Orange" })),
  "shop-add-layout": (s) => void addLine(s, line("Linen Throw", 1, { color: "Green" })),
  "shop-checkout-latency": (s) => void placeOrder(s, "Standard", "Lima"),
};
