"use client";

import Link from "next/link";
import { useRouter } from "next/navigation";
import { useState, type ReactNode } from "react";
import { Popups, useMeta } from "@/components/ui.tsx";

export default function ShopLayout({ children }: { children: ReactNode }) {
  const meta = useMeta();
  const router = useRouter();
  const [q, setQ] = useState("");
  return (
    <div className="shop">
      <header>
        <Link className="brand" href="/shop">ShopLite</Link>
        <form role="search" className="row" onSubmit={(e) => { e.preventDefault(); router.push(`/shop?q=${encodeURIComponent(q)}`); }}>
          <input type="search" aria-label="Search products" placeholder="Search products" value={q} onChange={(e) => setQ(e.target.value)} />
          <button type="submit">Search</button>
        </form>
        <Link href="/shop/cart">Cart ({meta?.cartCount ?? 0})</Link>
        <Link href="/shop/orders">Orders</Link>
      </header>
      <main>{children}</main>
      <Popups meta={meta} />
    </div>
  );
}
