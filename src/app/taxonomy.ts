// The catalog's taxonomy for pickers (tag editor). Loaded once per catalog generation family:
// the taxonomy only changes when `taxonomy.yaml` does, so one load per catalog path is enough.
import { useEffect, useState } from "react";
import type { TaxonomyResponse } from "../api/types";
import { useApp } from "../stores/appStore";
import { backend } from "./backendRef";

let cached: { path: string; p: Promise<TaxonomyResponse> } | null = null;

export function loadTaxonomy(path: string): Promise<TaxonomyResponse> {
  if (!cached || cached.path !== path) {
    const p = backend().listTaxonomy();
    cached = { path, p };
    p.catch(() => {
      if (cached?.p === p) cached = null;
    });
  }
  return cached.p;
}

export function useTaxonomy(): TaxonomyResponse | null {
  const path = useApp((s) => s.state?.catalog?.path ?? null);
  const [tax, setTax] = useState<TaxonomyResponse | null>(null);
  useEffect(() => {
    if (!path) return;
    let live = true;
    loadTaxonomy(path)
      .then((t) => live && setTax(t))
      .catch(() => live && setTax(null));
    return () => {
      live = false;
    };
  }, [path]);
  return tax;
}
