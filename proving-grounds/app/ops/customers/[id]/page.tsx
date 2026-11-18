"use client";

import Link from "next/link";
import { useParams } from "next/navigation";
import { useEffect, useState } from "react";
import { ErrorText, api, useApi, useToast } from "@/components/ui.tsx";
import { money, type Customer, type Order } from "@/lib/model.ts";

export default function CustomerPage() {
  const { id } = useParams<{ id: string }>();
  const { data, error } = useApi<{ customer: Customer; orders: Order[] }>(`/api/ops/customers/${id}`);
  const [form, setForm] = useState<Customer | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const toast = useToast();
  useEffect(() => { if (data) setForm(data.customer); }, [data]);
  if (error) return <ErrorText error={error} />;
  if (!data || !form) return <p aria-live="polite">Loading…</p>;
  const set = (k: keyof Customer, v: string | boolean) => setForm({ ...form, [k]: v });
  return (
    <>
      <p><Link href="/ops/customers">← All customers</Link></p>
      <h1>{form.name}</h1>
      <form className="panel stack" aria-label="Customer details" onSubmit={async (e) => {
        e.preventDefault();
        const r = await api(`/api/ops/customers/${id}`, "PUT", { email: form.email, phone: form.phone, city: form.city, vip: form.vip });
        if (r.ok) { setErr(null); toast.show("Customer saved"); } else setErr(r.error);
      }}>
        <label>Email<input type="email" value={form.email} onChange={(e) => set("email", e.target.value)} /></label>
        <label>Phone<input type="tel" value={form.phone} onChange={(e) => set("phone", e.target.value)} /></label>
        <label>City<input value={form.city} onChange={(e) => set("city", e.target.value)} /></label>
        <label><input type="checkbox" checked={form.vip} onChange={(e) => set("vip", e.target.checked)} /> VIP customer</label>
        <ErrorText error={err} />
        <div><button type="submit" className="primary">Save changes</button></div>
      </form>
      <h2>Orders ({data.orders.length})</h2>
      <table aria-label="Customer orders">
        <thead><tr><th>Order</th><th>Date</th><th>Total</th><th>Status</th></tr></thead>
        <tbody>
          {data.orders.map((o) => (
            <tr key={o.id}>
              <td><Link href={`/ops/orders/${o.id}`}>#{o.id}</Link></td>
              <td>{o.createdAt}</td>
              <td>{money(o.total)}</td>
              <td><span className={`badge ${o.status}`}>{o.status}</span></td>
            </tr>
          ))}
        </tbody>
      </table>
      {toast.node}
    </>
  );
}
