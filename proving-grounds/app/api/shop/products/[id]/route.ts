import { bad, ok, store } from "@/lib/server.ts";

export async function GET(_req: Request, { params }: { params: Promise<{ id: string }> }) {
  const s = await store();
  const id = Number((await params).id);
  const p = s.products.find((x) => x.id === id);
  return p ? ok({ product: p }) : bad("Product not found", 404);
}
