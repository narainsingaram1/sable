"use client";

import Link from "next/link";
import { useRouter } from "next/navigation";
import { useState } from "react";
import { ErrorText, Shuffled, useApi, useMeta } from "@/components/ui.tsx";
import { money, type Product } from "@/lib/model.ts";

export default function Catalog({ q }: { q: string }) {
  const [category, setCategory] = useState("All");
  const [sort, setSort] = useState("featured");
  const meta = useMeta();
  const router = useRouter();
  const qs = new URLSearchParams({ q, category, sort });
  const { data, error, loading } = useApi<{ rows: Product[]; categories: string[] }>(`/api/shop/products?${qs}`);
  return (
    <>
      <h1>{q ? `Results for “${q}”` : "Shop"}</h1>
      <div className="row">
        <label>
          Category
          <select value={category} onChange={(e) => setCategory(e.target.value)}>
            {(data?.categories ?? ["All"]).map((c) => <option key={c}>{c}</option>)}
          </select>
        </label>
        <label>
          Sort by
          <select value={sort} onChange={(e) => setSort(e.target.value)}>
            <option value="featured">Featured</option>
            <option value="price-asc">Price: low to high</option>
            <option value="price-desc">Price: high to low</option>
            <option value="rating">Top rated</option>
          </select>
        </label>
        {q && <Link href="/shop">Clear search</Link>}
      </div>
      <ErrorText error={error} />
      {loading && <p aria-live="polite" className="muted">Loading…</p>}
      {data && (
        <>
          <p className="muted">{data.rows.length} products</p>
          <Shuffled on={!!meta?.chaos.includes("layout")} seed={meta?.seed ?? 1} className="grid">
            {data.rows.map((p) => (
              <article key={p.id} className="card" onClick={() => router.push(`/shop/p/${p.id}`)}>
                <h2><Link href={`/shop/p/${p.id}`} onClick={(e) => e.stopPropagation()}>{p.name}</Link></h2>
                <div className="muted">{p.category}</div>
                <div className="price">{money(p.price)}</div>
                <div aria-label={`Rated ${p.rating} out of 5`}>★ {p.rating}</div>
              </article>
            ))}
          </Shuffled>
        </>
      )}
    </>
  );
}
