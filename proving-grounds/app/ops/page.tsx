"use client";

import Link from "next/link";
import { ErrorText, useApi } from "@/components/ui.tsx";
import { money } from "@/lib/model.ts";

type Stats = { revenue: number; orders: number; customers: number; byStatus: Record<string, number>; lowStock: string[] };

export default function Dashboard() {
  const { data, error } = useApi<Stats>("/api/ops/stats");
  return (
    <>
      <h1>Dashboard</h1>
      <ErrorText error={error} />
      {!data ? (
        <p aria-live="polite">Loading…</p>
      ) : (
        <>
          <section className="kpis" aria-label="Key metrics">
            <div className="panel kpi"><div className="muted">Net revenue</div><div className="value">{money(data.revenue)}</div></div>
            <div className="panel kpi"><div className="muted">Orders</div><div className="value">{data.orders}</div></div>
            <div className="panel kpi"><div className="muted">Customers</div><div className="value">{data.customers}</div></div>
          </section>
          <section className="panel" aria-label="Orders by status">
            <h2>Orders by status</h2>
            <ul>
              {Object.entries(data.byStatus).map(([k, v]) => (
                <li key={k}>{k}: {v}</li>
              ))}
            </ul>
            <Link href="/ops/orders">View all orders</Link>
          </section>
          <section className="panel" aria-label="Low stock">
            <h2>Low stock</h2>
            {data.lowStock.length ? <ul>{data.lowStock.map((n) => <li key={n}>{n}</li>)}</ul> : <p className="muted">Nothing below threshold.</p>}
          </section>
        </>
      )}
    </>
  );
}
