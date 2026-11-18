"use client";

import { useRouter } from "next/navigation";
import { useState } from "react";
import { ErrorText, api, useApi } from "@/components/ui.tsx";
import { SHIPPING, money, type Address, type CartLine, type ShopOrder } from "@/lib/model.ts";

const COUNTRIES = ["Canada", "Germany", "Japan", "Nigeria", "Peru", "Portugal", "South Korea", "United Kingdom", "United States"];
type Cart = { lines: CartLine[]; subtotal: number; discount: number; total: number };

export default function Checkout() {
  const router = useRouter();
  const { data } = useApi<Cart>("/api/shop/cart");
  const [step, setStep] = useState(1);
  const [addr, setAddr] = useState<Address>({ name: "", email: "", street: "", city: "", zip: "", country: "" });
  const [method, setMethod] = useState<"Standard" | "Express" | "">("");
  const [card, setCard] = useState({ number: "", expiry: "", cvc: "" });
  const [err, setErr] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  if (!data) return <p aria-live="polite">Loading…</p>;
  if (!data.lines.length) return <p>Your cart is empty.</p>;
  const f = (k: keyof Address, label: string, type = "text") => (
    <label>{label}<input type={type} value={addr[k]} onChange={(e) => setAddr({ ...addr, [k]: e.target.value })} /></label>
  );
  return (
    <>
      <h1>Checkout</h1>
      <div className="steps" aria-label="Progress">
        {["Address", "Shipping", "Payment"].map((s, i) => <span key={s} aria-current={step === i + 1 ? "step" : undefined}>{i + 1}. {s}</span>)}
      </div>
      {step === 1 && (
        <form className="panel stack" aria-label="Shipping address" onSubmit={(e) => {
          e.preventDefault();
          if (Object.values(addr).some((v) => !v.trim())) return setErr("Please fill in every field.");
          setErr(null); setStep(2);
        }}>
          {f("name", "Full name")}{f("email", "Email", "email")}{f("street", "Street address")}{f("city", "City")}{f("zip", "ZIP / Postal code")}
          <label>
            Country
            <select value={addr.country} onChange={(e) => setAddr({ ...addr, country: e.target.value })}>
              <option value="">Choose country</option>
              {COUNTRIES.map((c) => <option key={c}>{c}</option>)}
            </select>
          </label>
          <ErrorText error={err} />
          <div><button type="submit" className="primary">Continue to shipping</button></div>
        </form>
      )}
      {step === 2 && (
        <form className="panel stack" aria-label="Shipping method" onSubmit={(e) => {
          e.preventDefault();
          if (!method) return setErr("Choose a shipping method.");
          setErr(null); setStep(3);
        }}>
          <fieldset className="stack">
            <legend>Shipping method</legend>
            <label><input type="radio" name="method" checked={method === "Standard"} onChange={() => setMethod("Standard")} /> Standard — {money(SHIPPING.Standard)} (5–7 days)</label>
            <label><input type="radio" name="method" checked={method === "Express"} onChange={() => setMethod("Express")} /> Express — {money(SHIPPING.Express)} (1–2 days)</label>
          </fieldset>
          <ErrorText error={err} />
          <div className="row"><button type="button" onClick={() => setStep(1)}>Back</button><button type="submit" className="primary">Continue to payment</button></div>
        </form>
      )}
      {step === 3 && (
        <form className="panel stack" aria-label="Payment" onSubmit={async (e) => {
          e.preventDefault();
          setBusy(true);
          const r = await api<{ order: ShopOrder }>("/api/shop/checkout", "POST", { address: addr, method, card });
          setBusy(false);
          if (r.ok) { window.dispatchEvent(new Event("cart-changed")); router.push(`/shop/orders/${r.data.order.id}`); } else setErr(r.error);
        }}>
          <p className="muted">Test mode — use card 4242 4242 4242 4242.</p>
          <label>Card number<input inputMode="numeric" autoComplete="off" value={card.number} onChange={(e) => setCard({ ...card, number: e.target.value })} /></label>
          <label>Expiry (MM/YY)<input value={card.expiry} onChange={(e) => setCard({ ...card, expiry: e.target.value })} /></label>
          <label>CVC<input inputMode="numeric" value={card.cvc} onChange={(e) => setCard({ ...card, cvc: e.target.value })} /></label>
          <div>Order total: <strong>{money(data.total + (method ? SHIPPING[method] : 0))}</strong></div>
          <ErrorText error={err} />
          <div className="row"><button type="button" onClick={() => setStep(2)}>Back</button><button type="submit" className="primary" disabled={busy}>Place order</button></div>
        </form>
      )}
    </>
  );
}
