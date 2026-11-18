"use client";

import Link from "next/link";
import { useApi } from "@/components/ui.tsx";
import { money, type ShopOrder } from "@/lib/model.ts";

export default function Orders() {
  const { data } = useApi<{ rows: ShopOrder[] }>("/api/shop/orders");
  return (
    <>
      <h1>Your orders</h1>
      {!data ? <p aria-live="polite">Loading…</p> : !data.rows.length ? <p>No orders yet.</p> : (
        <table aria-label="Your orders">
          <thead><tr><th>Order</th><th>Items</th><th>Total</th></tr></thead>
          <tbody>{data.rows.map((o) => (
            <tr key={o.id}><td><Link href={`/shop/orders/${o.id}`}>{o.id}</Link></td><td>{o.lines.length}</td><td>{money(o.total)}</td></tr>
          ))}</tbody>
        </table>
      )}
    </>
  );
}
