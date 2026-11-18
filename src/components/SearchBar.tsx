import { CircleAlert, CircleHelp, LoaderCircle, Search, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { focusGrid, searchInputRef } from "../app/focus";
import { GRAMMAR } from "../lib/grammar";
import { formatCount, modKey } from "../lib/format";
import { useApp } from "../stores/appStore";
import { useSearch } from "../stores/searchStore";
import { useSelection } from "../stores/selectionStore";

export function SearchBar() {
  const query = useSearch((s) => s.query);
  const error = useSearch((s) => s.error);
  const searching = useSearch((s) => s.searching);
  const total = useApp((s) => s.state?.catalog?.assets ?? 0);
  const hasCatalog = useApp((s) => !!s.state?.catalog);
  const [help, setHelp] = useState(false);
  const wrap = useRef<HTMLDivElement>(null);

  // Ctrl+F or "/" focuses the search box.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const typing = e.target instanceof HTMLElement && (e.target.tagName === "INPUT" || e.target.tagName === "TEXTAREA" || e.target.isContentEditable);
      if (((e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "f") || (e.key === "/" && !typing && !e.ctrlKey && !e.metaKey)) {
        e.preventDefault();
        searchInputRef.current?.focus();
        searchInputRef.current?.select();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  useEffect(() => {
    if (!help) return;
    const close = (e: MouseEvent) => {
      if (!wrap.current?.contains(e.target as Node)) setHelp(false);
    };
    const esc = (e: KeyboardEvent) => e.key === "Escape" && setHelp(false);
    window.addEventListener("mousedown", close);
    window.addEventListener("keydown", esc);
    return () => {
      window.removeEventListener("mousedown", close);
      window.removeEventListener("keydown", esc);
    };
  }, [help]);

  const enterGrid = () => {
    const sel = useSelection.getState();
    if (sel.focus === null) void sel.move("home", 1, 1, { shift: false, ctrl: false });
    focusGrid();
  };

  const onKeyDown = async (e: React.KeyboardEvent<HTMLInputElement>) => {
    const s = useSearch.getState();
    if (e.key === "Escape") {
      e.preventDefault();
      if (s.query) {
        s.setQuery("");
        void s.runNow();
      } else focusGrid();
    } else if (e.key === "Enter") {
      e.preventDefault();
      await s.runNow();
      if (useSearch.getState().results.length) enterGrid();
    } else if (e.key === "ArrowDown") {
      e.preventDefault();
      if (s.results.length) enterGrid();
    }
  };

  return (
    <div ref={wrap} className="relative min-w-0 flex-1">
      <div
        className={[
          "flex h-[34px] items-center gap-2 rounded-[8px] border bg-surface-2 px-2.5 transition-[border-color,box-shadow,background-color] duration-150",
          error ? "border-danger shadow-[0_0_0_3px_var(--danger-soft)]" : "border-transparent focus-within:border-accent focus-within:bg-surface focus-within:shadow-[0_0_0_3px_var(--accent-soft)]",
        ].join(" ")}
      >
        {searching && query ? <LoaderCircle size={15} className="spin shrink-0 text-fg-subtle" /> : <Search size={15} className="shrink-0 text-fg-subtle" />}
        <input
          ref={(el) => {
            searchInputRef.current = el;
          }}
          value={query}
          disabled={!hasCatalog}
          onChange={(e) => useSearch.getState().setQuery(e.target.value)}
          onKeyDown={onKeyDown}
          placeholder={hasCatalog ? `Search ${formatCount(total)} assets…  (words, "phrase", -exclude, glob*, re:regex)` : "Open a catalog to search"}
          spellCheck={false}
          autoComplete="off"
          aria-label="Search assets"
          aria-invalid={!!error}
          aria-describedby={error ? "search-error" : undefined}
          className="min-w-0 flex-1 bg-transparent text-[13.5px] text-fg outline-none placeholder:text-fg-subtle disabled:cursor-not-allowed"
        />
        {error && (
          <span id="search-error" role="alert" className="flex min-w-0 max-w-[50%] shrink items-center gap-1.5 text-[12px] text-danger" title={error}>
            <CircleAlert size={14} className="shrink-0" />
            <span className="truncate">{error}</span>
          </span>
        )}
        {query ? (
          <button
            type="button"
            aria-label="Clear search"
            onClick={() => {
              const s = useSearch.getState();
              s.setQuery("");
              void s.runNow();
              searchInputRef.current?.focus();
            }}
            className="focus-ring flex h-5 w-5 shrink-0 items-center justify-center rounded-full text-fg-subtle transition-colors hover:bg-tile-hover hover:text-fg"
          >
            <X size={13} />
          </button>
        ) : (
          hasCatalog && <kbd className="hidden shrink-0 rounded-[4px] border border-line px-1.5 py-px font-sans text-[11px] text-fg-subtle sm:block">{modKey}+F</kbd>
        )}
        <button
          type="button"
          aria-label="Search syntax"
          aria-expanded={help}
          title="Search syntax"
          onClick={() => setHelp((v) => !v)}
          className="focus-ring flex h-5 w-5 shrink-0 items-center justify-center rounded-full text-fg-subtle transition-colors hover:text-fg"
        >
          <CircleHelp size={15} />
        </button>
      </div>
      {help && (
        <div role="dialog" aria-label="Search syntax" className="pop-in absolute top-[40px] right-0 left-0 z-40 rounded-[10px] border border-line bg-elevated p-3 shadow-[var(--shadow-float)]">
          <div className="mb-2 text-[12px] font-semibold text-fg">Search syntax</div>
          <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1.5 text-[12.5px]">
            {GRAMMAR.map((g) => (
              <div key={g.example} className="contents">
                <dt>
                  <button
                    type="button"
                    onClick={() => {
                      const s = useSearch.getState();
                      s.setQuery(g.example);
                      void s.runNow();
                      setHelp(false);
                    }}
                    className="focus-ring rounded-[5px] bg-surface-2 px-1.5 py-0.5 font-mono text-[12px] text-fg transition-colors hover:bg-tile-hover"
                  >
                    {g.example}
                  </button>
                </dt>
                <dd className="self-center text-fg-muted">{g.meaning}</dd>
              </div>
            ))}
          </dl>
          <p className="mt-2.5 text-[11.5px] text-fg-subtle">An empty search lists everything in path order. Filters on the left combine with the query.</p>
        </div>
      )}
    </div>
  );
}
