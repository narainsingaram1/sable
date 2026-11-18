import Catalog from "./catalog.tsx";

export default async function ShopPage({ searchParams }: { searchParams: Promise<{ q?: string }> }) {
  const q = (await searchParams).q ?? "";
  return <Catalog key={q} q={q} />;
}
