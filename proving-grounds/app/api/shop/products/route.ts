import { ok, store } from "@/lib/server.ts";

export async function GET(req: Request) {
  const s = await store();
  const u = new URL(req.url);
  const q = (u.searchParams.get("q") ?? "").trim().toLowerCase();
  const cat = u.searchParams.get("category") ?? "All";
  const sort = u.searchParams.get("sort") ?? "featured";
  let rows = s.products.filter((p) => (cat === "All" || p.category === cat) && (!q || p.name.toLowerCase().includes(q)));
  if (sort === "price-asc") rows = [...rows].sort((a, b) => a.price - b.price);
  if (sort === "price-desc") rows = [...rows].sort((a, b) => b.price - a.price);
  if (sort === "rating") rows = [...rows].sort((a, b) => b.rating - a.rating);
  return ok({ rows, categories: ["All", ...new Set(s.products.map((p) => p.category))] });
}
