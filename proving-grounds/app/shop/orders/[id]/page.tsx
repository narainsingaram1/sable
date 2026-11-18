"use client";

import Link from "next/link";
import { useParams } from "next/navigation";
import { useApi } from "@/components/ui.tsx";
import { money, type ShopOrder } from "@/lib/model.ts";

export default function Confirmation() {
  const { id } = useParams<{ id: string }>();
  const { data } = useApi<{ rows: ShopOrder[] }>("/api/shop/orders");
  if (!data) return <p aria-live="polite">Loading…</p>;
  const o = data.rows.find((x) => x.id === id);
  if (!o) return <p>Order not found.</p>;
  return (
    <>
      <h1>Thank you! Order {o.id} is confirmed</h1>
      <section className="panel stack" aria-label="Order summary">
        <div>Ship to {o.address.name}, {o.address.street}, {o.address.city} {o.address.zip}, {o.address.country}</div>
        <div>{o.method} shipping · card ending {o.cardLast4}</div>
        <ul>{o.lines.map((l, i) => <li key={i}>{l.qty} × {l.name}{l.color ? ` (${[l.color, l.size].filter(Boolean).join(" / ")})` : ""}</li>)}</ul>
        <div>Total paid: <strong>{money(o.total)}</strong></div>
      </section>
      <Link href="/shop">Continue shopping</Link>
    </>
  );
}
