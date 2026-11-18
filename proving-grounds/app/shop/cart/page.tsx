"use client";

import Link from "next/link";
import { useEffect, useState } from "react";
import { ErrorText, api, useApi } from "@/components/ui.tsx";
import { money, type CartLine } from "@/lib/model.ts";

type Cart = { lines: CartLine[]; coupon: string | null; subtotal: number; discount: number; total: number };

export default function CartPage() {
  const { data, error, setData } = useApi<Cart>("/api/shop/cart");
  const [qtys, setQtys] = useState<string[]>([]);
  const [code, setCode] = useState("");
  const [err, setErr] = useState<string | null>(null);
  useEffect(() => { if (data) setQtys(data.lines.map((l) => String(l.qty))); }, [data]);
  const apply = (r: Awaited<ReturnType<typeof api<Cart>>>) => {
    if (r.ok) { setData(r.data); setErr(null); window.dispatchEvent(new Event("cart-changed")); } else setErr(r.error);
  };
  if (error) return <ErrorText error={error} />;
  if (!data) return <p aria-live="polite">Loading…</p>;
  if (!data.lines.length) return (<><h1>Your cart</h1><p>Your cart is empty.</p><Link href="/shop">Continue shopping</Link></>);
  return (
    <>
      <h1>Your cart</h1>
      <table aria-label="Cart">
        <thead><tr><th>Product</th><th>Price</th><th>Quantity</th><th>Total</th><th></th></tr></thead>
        <tbody>
          {data.lines.map((l, i) => {
            const variant = [l.color, l.size].filter(Boolean).join(" / ");
            return (
              <tr key={`${l.productId}-${l.color}-${l.size}`}>
                <td>{l.name}{variant && <div className="muted">{variant}</div>}</td>
                <td>{money(l.price)}</td>
                <td>
                  <form className="row" onSubmit={async (e) => { e.preventDefault(); apply(await api<Cart>(`/api/shop/cart/${i}`, "PATCH", { qty: Number(qtys[i]) })); }}>
                    <input type="number" min={1} max={10} style={{ width: 70 }} aria-label={`Quantity for ${l.name}`} value={qtys[i] ?? ""} onChange={(e) => setQtys(qtys.map((q, j) => (j === i ? e.target.value : q)))} />
                    <button type="submit">Update</button>
                  </form>
                </td>
                <td>{money(l.price * l.qty)}</td>
                <td><button aria-label={`Remove ${l.name}`} onClick={async () => apply(await api<Cart>(`/api/shop/cart/${i}`, "DELETE"))}>Remove</button></td>
              </tr>
            );
          })}
        </tbody>
      </table>
      <form className="row" aria-label="Coupon" onSubmit={async (e) => { e.preventDefault(); apply(await api<Cart>("/api/shop/coupon", "POST", { code })); }}>
        <input aria-label="Coupon code" placeholder="Coupon code" value={code} onChange={(e) => setCode(e.target.value)} />
        <button type="submit">Apply</button>
        {data.coupon && <span className="badge">Coupon {data.coupon} applied</span>}
      </form>
      <ErrorText error={err} />
      <section className="panel" aria-label="Totals">
        <div>Subtotal: {money(data.subtotal)}</div>
        {data.discount > 0 && <div>Discount: −{money(data.discount)}</div>}
        <div><strong>Total: {money(data.total)}</strong></div>
      </section>
      <div><Link className="button primary" href="/shop/checkout">Proceed to checkout</Link></div>
    </>
  );
}
