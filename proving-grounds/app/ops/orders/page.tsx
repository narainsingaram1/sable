"use client";

import Link from "next/link";
import { useState } from "react";
import { ErrorText, useApi } from "@/components/ui.tsx";
import { money, type Order } from "@/lib/model.ts";

type Row = Order & { customer: string };
type Resp = { rows: Row[]; total: number; page: number; pages: number };

export default function Orders() {
  const [draft, setDraft] = useState("");
  const [q, setQ] = useState("");
  const [status, setStatus] = useState("All");
  const [sort, setSort] = useState("newest");
  const [page, setPage] = useState(1);
  const qs = new URLSearchParams({ q, status, sort, page: String(page) });
  const { data, error, loading } = useApi<Resp>(`/api/ops/orders?${qs}`);
  return (
    <>
      <h1>Orders</h1>
      <div className="row">
        <form role="search" className="row" onSubmit={(e) => { e.preventDefault(); setQ(draft); setPage(1); }}>
          <input type="search" aria-label="Search orders" placeholder="Order # or customer" value={draft} onChange={(e) => setDraft(e.target.value)} />
          <button type="submit">Search</button>
        </form>
        <label>
          Status
          <select value={status} onChange={(e) => { setStatus(e.target.value); setPage(1); }}>
            {["All", "Pending", "Paid", "Shipped", "Refunded", "Cancelled"].map((s) => <option key={s}>{s}</option>)}
          </select>
        </label>
        <label>
          Sort
          <select value={sort} onChange={(e) => { setSort(e.target.value); setPage(1); }}>
            <option value="newest">Newest first</option>
            <option value="oldest">Oldest first</option>
            <option value="total-desc">Total: high to low</option>
            <option value="total-asc">Total: low to high</option>
          </select>
        </label>
      </div>
      <ErrorText error={error} />
      {loading && <p aria-live="polite" className="muted">Loading…</p>}
      {data && (
        <>
          <p className="muted">{data.total} orders</p>
          <table aria-label="Orders">
            <thead><tr><th>Order</th><th>Date</th><th>Customer</th><th>Total</th><th>Status</th></tr></thead>
            <tbody>
              {data.rows.map((o) => (
                <tr key={o.id}>
                  <td><Link href={`/ops/orders/${o.id}`}>#{o.id}</Link></td>
                  <td>{o.createdAt}</td>
                  <td>{o.customer}</td>
                  <td>{money(o.total)}</td>
                  <td><span className={`badge ${o.status}`}>{o.status}</span></td>
                </tr>
              ))}
              {!data.rows.length && <tr><td colSpan={5}>No orders match.</td></tr>}
            </tbody>
          </table>
          <nav aria-label="Pagination" className="row">
            <button disabled={data.page <= 1} onClick={() => setPage(data.page - 1)}>Previous</button>
            <span>Page {data.page} of {data.pages}</span>
            <button disabled={data.page >= data.pages} onClick={() => setPage(data.page + 1)}>Next</button>
          </nav>
        </>
      )}
    </>
  );
}
