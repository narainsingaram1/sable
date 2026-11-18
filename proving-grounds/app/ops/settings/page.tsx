"use client";

import { useEffect, useState } from "react";
import { ErrorText, api, useApi, useToast } from "@/components/ui.tsx";
import type { Settings } from "@/lib/model.ts";

export default function SettingsPage() {
  const { data, error } = useApi<{ settings: Settings; timezones: string[] }>("/api/ops/settings");
  const [form, setForm] = useState<Settings | null>(null);
  const [threshold, setThreshold] = useState("");
  const [err, setErr] = useState<string | null>(null);
  const toast = useToast();
  useEffect(() => {
    if (data) { setForm(data.settings); setThreshold(String(data.settings.lowStockThreshold)); }
  }, [data]);
  if (error) return <ErrorText error={error} />;
  if (!data || !form) return <p aria-live="polite">Loading…</p>;
  const toggle = (k: "emailAlerts" | "smsAlerts" | "weeklyReport") => setForm({ ...form, [k]: !form[k] });
  return (
    <>
      <h1>Settings</h1>
      <form className="panel stack" aria-label="Workspace settings" onSubmit={async (e) => {
        e.preventDefault();
        const r = await api("/api/ops/settings", "PUT", { ...form, lowStockThreshold: threshold === "" ? undefined : Number(threshold) });
        if (r.ok) { setErr(null); toast.show("Settings saved"); } else setErr(r.error);
      }}>
        <fieldset className="stack">
          <legend>Notifications</legend>
          <label><input type="checkbox" checked={form.emailAlerts} onChange={() => toggle("emailAlerts")} /> Email alerts</label>
          <label><input type="checkbox" checked={form.smsAlerts} onChange={() => toggle("smsAlerts")} /> SMS alerts</label>
          <label><input type="checkbox" checked={form.weeklyReport} onChange={() => toggle("weeklyReport")} /> Weekly report</label>
        </fieldset>
        <label>
          Timezone
          <select value={form.timezone} onChange={(e) => setForm({ ...form, timezone: e.target.value })}>
            {data.timezones.map((t) => <option key={t}>{t}</option>)}
          </select>
        </label>
        <label>Low-stock threshold<input type="number" min={0} value={threshold} onChange={(e) => setThreshold(e.target.value)} /></label>
        <ErrorText error={err} />
        <div><button type="submit" className="primary">Save settings</button></div>
      </form>
      {toast.node}
    </>
  );
}
