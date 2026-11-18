"use client";

import Link from "next/link";
import { useState } from "react";
import { ErrorText, useApi } from "@/components/ui.tsx";
import type { Customer } from "@/lib/model.ts";

type Row = Customer & { orders: number };

export default function Customers() {
  const [q, setQ] = useState("");
  const { data, error } = useApi<{ rows: Row[] }>(`/api/ops/customers?q=${encodeURIComponent(q)}`);
  return (
    <>
      <h1>Customers</h1>
      <input type="search" aria-label="Search customers" placeholder="Name or email" value={q} onChange={(e) => setQ(e.target.value)} />
      <ErrorText error={error} />
      <table aria-label="Customers">
        <thead><tr><th>Name</th><th>Email</th><th>City</th><th>Orders</th><th>VIP</th></tr></thead>
        <tbody>
          {data?.rows.map((c) => (
            <tr key={c.id}>
              <td><Link href={`/ops/customers/${c.id}`}>{c.name}</Link></td>
              <td>{c.email}</td>
              <td>{c.city}</td>
              <td>{c.orders}</td>
              <td>{c.vip ? "★ VIP" : ""}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </>
  );
}
