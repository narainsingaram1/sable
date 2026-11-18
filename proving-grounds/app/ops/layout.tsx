"use client";

import Link from "next/link";
import { usePathname } from "next/navigation";
import type { ReactNode } from "react";
import { Popups, Shuffled, useMeta } from "@/components/ui.tsx";

const LINKS = [
  ["/ops", "Dashboard"],
  ["/ops/orders", "Orders"],
  ["/ops/customers", "Customers"],
  ["/ops/settings", "Settings"],
] as const;

export default function OpsLayout({ children }: { children: ReactNode }) {
  const path = usePathname();
  const meta = useMeta();
  const active = (href: string) => (href === "/ops" ? path === "/ops" : path.startsWith(href));
  return (
    <div className="ops">
      <aside>
        <Link className="brand" href="/ops">OpsDesk</Link>
        <nav aria-label="Main">
          <Shuffled on={!!meta?.chaos.includes("layout")} seed={meta?.seed ?? 1} className="links">
            {LINKS.map(([href, label]) => (
              <Link key={href} href={href} aria-current={active(href) ? "page" : undefined}>
                {label}
              </Link>
            ))}
          </Shuffled>
        </nav>
      </aside>
      <main>{children}</main>
      <Popups meta={meta} />
    </div>
  );
}
