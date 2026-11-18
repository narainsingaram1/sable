import { rng } from "./rng.ts";
import type { Customer, Order, OrderStatus, Product, Store } from "./model.ts";

const FIRST = ["Ada", "Bo", "Cy", "Dana", "Eli", "Fay", "Gus", "Hana", "Ivo", "Jun", "Kai", "Lena", "Milo", "Nia", "Omar", "Pia", "Quin", "Rosa", "Sami", "Tess", "Uma", "Vic", "Wen", "Xavi", "Yara", "Zed"];
const LAST = ["Li", "Chen", "Diaz", "Okafor", "Novak", "Haddad", "Ivanova", "Kim", "Moreau", "Silva", "Tanaka", "Weber", "Young", "Patel", "Rossi", "Berg"];
const CITIES = ["Austin", "Berlin", "Lagos", "Lisbon", "Osaka", "Toronto", "Denver", "Seoul", "Dublin", "Lima"];

const CATALOG: [string, string, number, string[], string[]][] = [
  ["Trail Runner Shoes", "Shoes", 89.0, ["Black", "Blue", "Red"], ["S", "M", "L", "XL"]],
  ["City Sneakers", "Shoes", 64.5, ["White", "Black"], ["S", "M", "L"]],
  ["Hiking Boots", "Shoes", 129.0, ["Brown", "Black"], ["M", "L", "XL"]],
  ["Canvas Slip-ons", "Shoes", 39.99, ["Blue", "Green", "White"], ["S", "M", "L"]],
  ["Merino Hoodie", "Apparel", 74.0, ["Grey", "Navy", "Olive"], ["S", "M", "L", "XL"]],
  ["Rain Shell Jacket", "Apparel", 119.0, ["Yellow", "Black", "Blue"], ["S", "M", "L"]],
  ["Organic Tee", "Apparel", 24.0, ["White", "Black", "Blue", "Red"], ["S", "M", "L", "XL"]],
  ["Stretch Chinos", "Apparel", 58.0, ["Khaki", "Navy"], ["S", "M", "L", "XL"]],
  ["Wool Beanie", "Apparel", 19.5, ["Grey", "Red"], []],
  ["Noise-Cancelling Headphones", "Electronics", 199.0, ["Black", "Silver"], []],
  ["Bluetooth Speaker", "Electronics", 79.0, ["Black", "Blue", "Red"], []],
  ["USB-C Charger 65W", "Electronics", 35.0, ["White"], []],
  ["Smart Watch", "Electronics", 249.0, ["Black", "Silver", "Rose"], []],
  ["E-Reader", "Electronics", 139.0, ["Black"], []],
  ["Desk Lamp", "Home", 45.0, ["White", "Black"], []],
  ["Floor Lamp", "Home", 89.0, ["Black", "Brass"], []],
  ["Linen Throw", "Home", 49.0, ["Sand", "Grey", "Green"], []],
  ["Ceramic Mug Set", "Home", 32.0, ["White", "Blue"], []],
  ["Cast Iron Skillet", "Kitchen", 42.0, ["Black"], []],
  ["Chef's Knife", "Kitchen", 68.0, ["Steel"], []],
  ["Pour-Over Coffee Kit", "Kitchen", 54.0, ["Glass"], []],
  ["Bamboo Cutting Board", "Kitchen", 22.0, ["Natural"], []],
  ["Yoga Mat", "Outdoors", 36.0, ["Purple", "Blue", "Green"], []],
  ["Camping Lantern", "Outdoors", 29.0, ["Green", "Orange"], []],
];

const pad = (n: number) => String(n).padStart(2, "0");

export function generate(seed: number, run: string): Store {
  const r = rng(seed);
  const customers: Customer[] = [];
  const usedNames = new Set<string>();
  for (let id = 1; customers.length < 40; id++) {
    const name = `${r.pick(FIRST)} ${r.pick(LAST)}`;
    if (usedNames.has(name)) continue;
    usedNames.add(name);
    const handle = name.toLowerCase().replace(/[^a-z]+/g, ".");
    customers.push({
      id: customers.length + 1,
      name,
      email: `${handle}@example.test`,
      phone: `+1-555-${r.int(100, 999)}-${r.int(1000, 9999)}`,
      city: r.pick(CITIES),
      vip: r.chance(0.15),
    });
  }

  const products: Product[] = CATALOG.map(([name, category, price, colors, sizes], i) => ({
    id: i + 1,
    name,
    category,
    price,
    colors,
    sizes,
    rating: Math.round((3.2 + r.next() * 1.8) * 10) / 10,
    stock: r.int(0, 60),
    description: `${name} — a dependable ${category.toLowerCase()} pick.`,
  }));

  const statuses: OrderStatus[] = ["Pending", "Paid", "Paid", "Shipped", "Shipped", "Refunded", "Cancelled"];
  const orders: Order[] = [];
  for (let i = 0; i < 120; i++) {
    const n = r.int(1, 3);
    const items = Array.from({ length: n }, () => {
      const p = r.pick(products);
      return { productId: p.id, name: p.name, qty: r.int(1, 3), price: p.price };
    });
    const total = Math.round(items.reduce((s, it) => s + it.qty * it.price, 0) * 100) / 100;
    const status = r.pick(statuses);
    const day = 1 + (i % 28);
    const month = 9 + Math.floor(i / 40);
    orders.push({
      id: 1001 + i,
      customerId: r.int(1, customers.length),
      items,
      total,
      refunded: status === "Refunded" ? total : 0,
      status,
      createdAt: `2026-${pad(month)}-${pad(day)}`,
      notes: [],
      ...(status === "Shipped" ? { carrier: r.pick(["UPS", "FedEx", "DHL"]), tracking: `TRK${r.int(100000, 999999)}` } : {}),
    });
  }

  return {
    run,
    seed,
    chaos: [],
    customers,
    orders,
    products,
    cart: [],
    shopOrders: [],
    settings: { emailAlerts: true, smsAlerts: false, timezone: "UTC", lowStockThreshold: 10, weeklyReport: true },
    log: [],
    apiCalls: 0,
  };
}
