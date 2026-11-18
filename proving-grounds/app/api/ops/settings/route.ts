import { bad, body, ok, store } from "@/lib/server.ts";
import { logAction } from "@/lib/store.ts";
import { TIMEZONES, type Settings } from "@/lib/model.ts";

export async function GET() {
  return ok({ settings: (await store()).settings, timezones: TIMEZONES });
}

export async function PUT(req: Request) {
  const s = await store();
  const b = await body<Settings>(req);
  if (b.timezone !== undefined && !TIMEZONES.includes(String(b.timezone))) return bad("Unknown timezone.");
  const t = Number(b.lowStockThreshold);
  if (b.lowStockThreshold !== undefined && !(Number.isInteger(t) && t >= 0 && t <= 1000)) return bad("Threshold must be a whole number 0–1000.");
  s.settings = { ...s.settings, ...b, ...(b.lowStockThreshold !== undefined ? { lowStockThreshold: t } : {}) };
  logAction(s, "settings.update", b);
  return ok({ settings: s.settings });
}
