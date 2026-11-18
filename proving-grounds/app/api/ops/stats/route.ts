import { ok, store } from "@/lib/server.ts";
import { round2 } from "@/lib/model.ts";

export async function GET() {
  const s = await store();
  const live = s.orders.filter((o) => o.status !== "Cancelled");
  const byStatus: Record<string, number> = {};
  for (const o of s.orders) byStatus[o.status] = (byStatus[o.status] ?? 0) + 1;
  return ok({
    revenue: round2(live.reduce((t, o) => t + o.total - o.refunded, 0)),
    orders: s.orders.length,
    customers: s.customers.length,
    byStatus,
    lowStock: s.products.filter((p) => p.stock < s.settings.lowStockThreshold).map((p) => p.name),
  });
}
