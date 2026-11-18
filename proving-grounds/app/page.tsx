import Link from "next/link";
import { TASKS } from "@/lib/tasks.ts";

export default function Home() {
  return (
    <main style={{ padding: 32, maxWidth: 900, margin: "0 auto", display: "grid", gap: 16 }}>
      <h1>Proving Grounds</h1>
      <p className="muted">Deterministic web apps with checkable tasks for benchmarking browser agents.</p>
      <div className="row">
        <Link className="button primary" href="/ops">OpsDesk (admin)</Link>
        <Link className="button primary" href="/shop">ShopLite (store)</Link>
      </div>
      <h2>{TASKS.length} tasks</h2>
      <table>
        <thead><tr><th>Task</th><th>Instruction</th><th>Chaos</th></tr></thead>
        <tbody>
          {TASKS.map((t) => (
            <tr key={t.id}>
              <td><Link href={`/pg/reset?task=${t.id}`}>{t.id}</Link></td>
              <td>{t.instruction}</td>
              <td>{(t.chaos ?? []).join(", ")}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </main>
  );
}
