"use client";

import Link from "next/link";
import { useParams } from "next/navigation";
import { useState } from "react";
import { ErrorText, Modal, api, useApi, useMeta, useToast } from "@/components/ui.tsx";
import { CARRIERS, money, round2, type Customer, type Order } from "@/lib/model.ts";

type Resp = { order: Order; customer: Customer };
type Dialog = null | "refund" | "ship" | "cancel";

export default function OrderPage() {
  const { id } = useParams<{ id: string }>();
  const { data, error, reload } = useApi<Resp>(`/api/ops/orders/${id}`);
  const meta = useMeta();
  const redesign = !!meta?.chaos.includes("redesign");
  const toast = useToast();
  const [dialog, setDialog] = useState<Dialog>(null);
  const [menu, setMenu] = useState(false);
  const [note, setNote] = useState("");
  const [noteErr, setNoteErr] = useState<string | null>(null);

  if (error) return <ErrorText error={error} />;
  if (!data) return <p aria-live="polite">Loading…</p>;
  const { order: o, customer: c } = data;
  const remaining = round2(o.total - o.refunded);
  const canRefund = (o.status === "Paid" || o.status === "Shipped") && remaining > 0;
  const done = (msg: string) => { setDialog(null); toast.show(msg); reload(); };

  const actions = [
    canRefund && { key: "refund", label: redesign ? "Process refund" : "Refund" },
    o.status === "Paid" && { key: "ship", label: redesign ? "Ship order" : "Mark as shipped" },
    o.status === "Pending" && { key: "cancel", label: redesign ? "Void order" : "Cancel order" },
  ].filter(Boolean) as { key: Exclude<Dialog, null>; label: string }[];

  return (
    <>
      <p><Link href="/ops/orders">← All orders</Link></p>
      <div className="row">
        <h1 style={{ margin: 0 }}>Order #{o.id}</h1>
        <span className={`badge ${o.status}`}>{o.status}</span>
      </div>
      <section className="panel stack" aria-label="Summary">
        <div>Customer: <Link href={`/ops/customers/${c.id}`}>{c.name}</Link> ({c.email})</div>
        <div>Placed: {o.createdAt}</div>
        {o.carrier && <div>Shipment: {o.carrier} · tracking {o.tracking}</div>}
        <div>Total: <strong>{money(o.total)}</strong> · Refunded: {money(o.refunded)} · Refundable: {money(remaining)}</div>
      </section>
      <table aria-label="Items">
        <thead><tr><th>Item</th><th>Qty</th><th>Price</th><th>Line total</th></tr></thead>
        <tbody>
          {o.items.map((it, i) => (
            <tr key={i}><td>{it.name}</td><td>{it.qty}</td><td>{money(it.price)}</td><td>{money(it.qty * it.price)}</td></tr>
          ))}
        </tbody>
      </table>
      {actions.length > 0 &&
        (redesign ? (
          <div style={{ position: "relative" }}>
            <button aria-haspopup="menu" aria-expanded={menu} onClick={() => setMenu((m) => !m)}>More actions ▾</button>
            {menu && (
              <div className="menu" role="menu">
                {actions.map((a) => (
                  <button key={a.key} role="menuitem" onClick={() => { setMenu(false); setDialog(a.key); }}>{a.label}</button>
                ))}
              </div>
            )}
          </div>
        ) : (
          <div className="row" aria-label="Actions">
            {actions.map((a) => (
              <button key={a.key} className={a.key === "refund" ? "" : a.key === "ship" ? "primary" : "danger"} onClick={() => setDialog(a.key)}>{a.label}</button>
            ))}
          </div>
        ))}
      <section className="panel stack" aria-label="Notes">
        <h2>Notes</h2>
        {o.notes.length ? <ul>{o.notes.map((n, i) => <li key={i}>{n}</li>)}</ul> : <p className="muted">No notes yet.</p>}
        <form className="stack" onSubmit={async (e) => {
          e.preventDefault();
          const r = await api(`/api/ops/orders/${o.id}/note`, "POST", { text: note });
          if (r.ok) { setNote(""); setNoteErr(null); done("Note added"); } else setNoteErr(r.error);
        }}>
          <label style={{ display: "grid" }}>Note<textarea rows={3} value={note} onChange={(e) => setNote(e.target.value)} /></label>
          <ErrorText error={noteErr} />
          <div><button type="submit">Add note</button></div>
        </form>
      </section>
      {dialog === "refund" && <RefundDialog o={o} remaining={remaining} redesign={redesign} onClose={() => setDialog(null)} onDone={() => done("Refund issued")} />}
      {dialog === "ship" && <ShipDialog o={o} onClose={() => setDialog(null)} onDone={() => done("Order marked as shipped")} />}
      {dialog === "cancel" && <CancelDialog o={o} onClose={() => setDialog(null)} onDone={() => done("Order cancelled")} />}
      {toast.node}
    </>
  );
}

function RefundDialog({ o, remaining, redesign, onClose, onDone }: { o: Order; remaining: number; redesign: boolean; onClose: () => void; onDone: () => void }) {
  const [amount, setAmount] = useState(remaining.toFixed(2));
  const [reason, setReason] = useState("Customer request");
  const [err, setErr] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  return (
    <Modal title={`Refund order #${o.id}`} onClose={onClose}>
      <label>Amount ($)<input type="number" step="0.01" min="0" value={amount} onChange={(e) => setAmount(e.target.value)} /></label>
      <label>
        Reason
        <select value={reason} onChange={(e) => setReason(e.target.value)}>
          {["Customer request", "Damaged item", "Wrong item", "Other"].map((r) => <option key={r}>{r}</option>)}
        </select>
      </label>
      <ErrorText error={err} />
      <div className="row">
        <button onClick={onClose}>Cancel</button>
        <button className="danger" disabled={busy} onClick={async () => {
          setBusy(true);
          const r = await api(`/api/ops/orders/${o.id}/refund`, "POST", { amount, reason });
          setBusy(false);
          if (r.ok) onDone(); else setErr(r.error);
        }}>{redesign ? "Confirm refund" : "Issue refund"}</button>
      </div>
    </Modal>
  );
}

function ShipDialog({ o, onClose, onDone }: { o: Order; onClose: () => void; onDone: () => void }) {
  const [carrier, setCarrier] = useState("");
  const [tracking, setTracking] = useState("");
  const [err, setErr] = useState<string | null>(null);
  return (
    <Modal title={`Ship order #${o.id}`} onClose={onClose}>
      <label>
        Carrier
        <select value={carrier} onChange={(e) => setCarrier(e.target.value)}>
          <option value="">Choose…</option>
          {CARRIERS.map((c) => <option key={c}>{c}</option>)}
        </select>
      </label>
      <label>Tracking number<input value={tracking} onChange={(e) => setTracking(e.target.value)} /></label>
      <ErrorText error={err} />
      <div className="row">
        <button onClick={onClose}>Cancel</button>
        <button className="primary" onClick={async () => {
          const r = await api(`/api/ops/orders/${o.id}/ship`, "POST", { carrier, tracking });
          if (r.ok) onDone(); else setErr(r.error);
        }}>Save shipment</button>
      </div>
    </Modal>
  );
}

function CancelDialog({ o, onClose, onDone }: { o: Order; onClose: () => void; onDone: () => void }) {
  const [err, setErr] = useState<string | null>(null);
  return (
    <Modal title={`Cancel order #${o.id}?`} onClose={onClose}>
      <p>The customer will be notified. This cannot be undone.</p>
      <ErrorText error={err} />
      <div className="row">
        <button onClick={onClose}>Keep order</button>
        <button className="danger" onClick={async () => {
          const r = await api(`/api/ops/orders/${o.id}/cancel`, "POST", {});
          if (r.ok) onDone(); else setErr(r.error);
        }}>Yes, cancel order</button>
      </div>
    </Modal>
  );
}
