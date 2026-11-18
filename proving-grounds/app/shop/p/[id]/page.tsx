"use client";

import Link from "next/link";
import { useParams } from "next/navigation";
import { useState } from "react";
import { ErrorText, api, useApi, useToast } from "@/components/ui.tsx";
import { money, type Product } from "@/lib/model.ts";

export default function ProductPage() {
  const { id } = useParams<{ id: string }>();
  const { data, error } = useApi<{ product: Product }>(`/api/shop/products/${id}`);
  const [color, setColor] = useState<string | null>(null);
  const [size, setSize] = useState("");
  const [qty, setQty] = useState("1");
  const [err, setErr] = useState<string | null>(null);
  const toast = useToast();
  if (error) return <ErrorText error={error} />;
  if (!data) return <p aria-live="polite">Loading…</p>;
  const p = data.product;
  const chosenColor = color ?? (p.colors.length === 1 ? p.colors[0] : null);
  return (
    <>
      <p><Link href="/shop">← Back to shop</Link></p>
      <h1>{p.name}</h1>
      <div className="row"><span className="price">{money(p.price)}</span><span>★ {p.rating}</span><span className="muted">{p.stock > 0 ? `${p.stock} in stock` : "Out of stock"}</span></div>
      <p>{p.description}</p>
      <form className="panel stack" aria-label="Add to cart" onSubmit={async (e) => {
        e.preventDefault();
        const r = await api("/api/shop/cart", "POST", { productId: p.id, color: chosenColor, size, qty: Number(qty) });
        if (r.ok) { setErr(null); toast.show(`Added ${p.name} to cart`); window.dispatchEvent(new Event("cart-changed")); } else setErr(r.error);
      }}>
        {p.colors.length > 1 && (
          <fieldset className="row">
            <legend>Color</legend>
            {p.colors.map((c) => (
              <label key={c}><input type="radio" name="color" value={c} checked={chosenColor === c} onChange={() => setColor(c)} /> {c}</label>
            ))}
          </fieldset>
        )}
        {p.sizes.length > 0 && (
          <label>
            Size
            <select value={size} onChange={(e) => setSize(e.target.value)}>
              <option value="">Choose size</option>
              {p.sizes.map((s) => <option key={s}>{s}</option>)}
            </select>
          </label>
        )}
        <label>Quantity<input type="number" min={1} max={10} value={qty} onChange={(e) => setQty(e.target.value)} /></label>
        <ErrorText error={err} />
        <div><button type="submit" className="primary" disabled={p.stock === 0}>Add to cart</button></div>
      </form>
      {toast.node}
    </>
  );
}
