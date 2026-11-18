import { bad, body, ok, store } from "@/lib/server.ts";
import { logAction } from "@/lib/store.ts";
import { CARRIERS, round2 } from "@/lib/model.ts";

type Payload = { amount: number | string; reason: string; carrier: string; tracking: string; text: string };

export async function POST(req: Request, { params }: { params: Promise<{ id: string; action: string }> }) {
  const s = await store();
  const { id: rawId, action } = await params;
  const o = s.orders.find((x) => x.id === Number(rawId));
  if (!o) return bad("Order not found", 404);
  const b = await body<Payload>(req);
  switch (action) {
    case "refund": {
      if (o.status !== "Paid" && o.status !== "Shipped") return bad(`Only paid or shipped orders can be refunded (this one is ${o.status}).`);
      const amount = round2(Number(b.amount));
      const remaining = round2(o.total - o.refunded);
      if (!(amount > 0)) return bad("Enter a refund amount greater than $0.00.");
      if (amount > remaining + 0.001) return bad(`Amount exceeds the refundable balance of $${remaining.toFixed(2)}.`);
      o.refunded = round2(o.refunded + amount);
      if (Math.abs(o.refunded - o.total) < 0.005) o.status = "Refunded";
      if (b.reason) o.notes.push(`Refund $${amount.toFixed(2)}: ${b.reason}`);
      break;
    }
    case "ship": {
      if (o.status !== "Paid") return bad(`Only paid orders can be shipped (this one is ${o.status}).`);
      if (!CARRIERS.includes(String(b.carrier))) return bad("Choose a carrier.");
      if (!String(b.tracking ?? "").trim()) return bad("Enter a tracking number.");
      o.status = "Shipped";
      o.carrier = String(b.carrier);
      o.tracking = String(b.tracking).trim();
      break;
    }
    case "note": {
      const text = String(b.text ?? "").trim();
      if (!text) return bad("Note cannot be empty.");
      o.notes.push(text);
      break;
    }
    case "cancel": {
      if (o.status !== "Pending") return bad(`Only pending orders can be cancelled (this one is ${o.status}).`);
      o.status = "Cancelled";
      break;
    }
    default:
      return bad("Unknown action", 404);
  }
  logAction(s, `order.${action}`, { id: o.id, ...b });
  return ok({ order: o });
}
