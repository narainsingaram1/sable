import { ok, store } from "@/lib/server.ts";

const PAGE = 10;

export async function GET(req: Request) {
  const s = await store();
  const u = new URL(req.url);
  const q = (u.searchParams.get("q") ?? "").trim().toLowerCase().replace(/^#/, "");
  const status = u.searchParams.get("status") ?? "All";
  const sort = u.searchParams.get("sort") ?? "newest";
  const page = Math.max(1, Number(u.searchParams.get("page") ?? 1) || 1);
  let rows = s.orders.map((o) => ({ ...o, customer: s.customers.find((c) => c.id === o.customerId)?.name ?? "?" }));
  if (q) rows = rows.filter((o) => String(o.id).includes(q) || o.customer.toLowerCase().includes(q));
  if (status !== "All") rows = rows.filter((o) => o.status === status);
  rows.sort((a, b) => {
    switch (sort) {
      case "oldest": return a.createdAt.localeCompare(b.createdAt) || a.id - b.id;
      case "total-desc": return b.total - a.total;
      case "total-asc": return a.total - b.total;
      default: return b.createdAt.localeCompare(a.createdAt) || b.id - a.id;
    }
  });
  const pages = Math.max(1, Math.ceil(rows.length / PAGE));
  const p = Math.min(page, pages);
  return ok({ rows: rows.slice((p - 1) * PAGE, p * PAGE), total: rows.length, page: p, pages });
}
