// Full-screen asset preview (contract v5 §19.27.5, features/app/full_screen_preview.feature): the
// asset fills the window with the viewers' full tool set; ←/→ step through the gallery order, Esc
// closes, F11 toggles the window's own full screen. While it shows an asset the detail panel's
// viewer of that asset is unmounted, so only one WebGL context and one frame lane run.
import { ChevronLeft, ChevronRight, Expand, X } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { errorMessage } from "../api/errors";
import type { AssetView } from "../api/types";
import { backend } from "../app/backendRef";
import { useDialogs } from "../app/dialogs";
import { clipText, formatCount } from "../lib/format";
import { useApp } from "../stores/appStore";
import { useSearch } from "../stores/searchStore";
import { useSelection } from "../stores/selectionStore";
import { useUi } from "../stores/uiStore";
import { AssetViewer, hasViewer } from "../viewers/AssetViewer";
import { KindIcon } from "./KindIcon";
import { badgeFormat } from "./ViewerSlot";

async function toggleWindowFullscreen(): Promise<void> {
  if (backend().kind !== "tauri") {
    if (document.fullscreenElement) await document.exitFullscreen().catch(() => {});
    else await document.documentElement.requestFullscreen?.().catch(() => {});
    return;
  }
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke("toggle_fullscreen");
  } catch {
    /* not allowed or not available: the overlay still fills the window */
  }
}

/** Move the selection to the previous or next result and show it. */
async function step(dir: -1 | 1): Promise<void> {
  const sel = useSelection.getState();
  const n = useSearch.getState().results.length;
  const pos = (sel.focus ?? -1) + dir;
  if (pos < 0 || pos >= n) return;
  await sel.click(pos, { ctrl: false, shift: false });
  const id = useSelection.getState().primary;
  if (id) useDialogs.getState().openPreview(id);
}

export function PreviewOverlay() {
  const id = useDialogs((s) => s.previewId);
  if (!id) return null;
  return <Overlay id={id} />;
}

function Overlay({ id }: { id: string }) {
  const close = useDialogs((s) => s.closePreview);
  const packs = useApp((s) => s.state?.catalog?.packs);
  const focus = useSelection((s) => s.focus);
  const total = useSearch((s) => s.results.length);
  const [view, setView] = useState<AssetView | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [extras, setExtras] = useState<HTMLDivElement | null>(null);
  const [facts, setFacts] = useState(true);

  useEffect(() => {
    let live = true;
    setError(null);
    backend()
      .getAssetView(id)
      .then((v) => live && setView(v))
      .catch((e) => live && setError(errorMessage(e)));
    return () => {
      live = false;
    };
  }, [id]);

  // Keyboard: the overlay owns it while open (global handlers stand down for popovers).
  const onKey = useCallback(
    (e: KeyboardEvent) => {
      if (e.target instanceof HTMLInputElement || e.target instanceof HTMLSelectElement || e.target instanceof HTMLTextAreaElement) return;
      if (e.key === "Escape") {
        e.preventDefault();
        close();
      } else if (e.key === "ArrowRight") {
        e.preventDefault();
        void step(1);
      } else if (e.key === "ArrowLeft") {
        e.preventDefault();
        void step(-1);
      } else if (e.key === "F11") {
        e.preventDefault();
        void toggleWindowFullscreen();
      }
    },
    [close],
  );
  useEffect(() => {
    useUi.getState().popoverOpened();
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
      useUi.getState().popoverClosed();
    };
  }, [onKey]);

  const d = view?.detail;
  const shown = view && view.detail.id === id ? view : null;
  const pack = packs?.find((p) => p.pack === d?.pack);
  const fmt = shown ? badgeFormat(shown) : null;
  const a = shown?.analysis as Record<string, unknown> | null | undefined;

  return (
    <div className="fixed inset-0 z-[80] flex flex-col bg-[var(--viewer-dark)]" role="dialog" aria-modal="true" aria-label="Full-screen preview" data-testid="preview-overlay" data-preview-id={id}>
      <header className="flex h-11 shrink-0 items-center gap-2 border-b border-line bg-bg/90 px-3 backdrop-blur-sm">
        {/* Close sits at the left, away from the window's own close button above the right end. */}
        <button type="button" aria-label="Close (Esc)" title="Close (Esc)" onClick={close} data-testid="preview-close" className="focus-ring flex h-7 shrink-0 items-center gap-1 rounded-[6px] pr-2 pl-1.5 text-[12px] font-medium text-fg-muted hover:bg-surface-2 hover:text-fg">
          <X size={15} /> Close
        </button>
        <span className="h-5 w-px shrink-0 bg-line" aria-hidden />
        {d && <KindIcon kind={d.kind} media={d.media} size={15} />}
        <div className="min-w-0 flex-1">
          <div className="truncate text-[13.5px] font-semibold text-fg" data-testid="preview-name">
            {d ? clipText(d.name, 200) : "Loading…"}
          </div>
          {d && (
            <div className="truncate font-mono text-[11px] text-fg-subtle">
              {clipText(d.handle, 120)} · {clipText(pack?.title ?? d.pack, 60)}
              {d.license ? ` · ${clipText(d.license, 40)}` : pack?.own ? " · own pack" : ""}
              {fmt ? ` · ${fmt.toUpperCase()}` : ""}
            </div>
          )}
        </div>
        {total > 0 && focus !== null && (
          <span className="text-[11.5px] text-fg-subtle tnum">
            {formatCount(focus + 1)} of {formatCount(total)}
          </span>
        )}
        <OverlayButton label="Previous (←)" onClick={() => void step(-1)} disabled={focus === null || focus <= 0}>
          <ChevronLeft size={15} />
        </OverlayButton>
        <OverlayButton label="Next (→)" onClick={() => void step(1)} disabled={focus === null || focus >= total - 1}>
          <ChevronRight size={15} />
        </OverlayButton>
        <OverlayButton label="Facts" onClick={() => setFacts(!facts)} active={facts}>
          i
        </OverlayButton>
        <OverlayButton label="Window full screen (F11)" onClick={() => void toggleWindowFullscreen()}>
          <Expand size={14} />
        </OverlayButton>
      </header>
      <div className="flex min-h-0 flex-1">
        <div className="relative min-w-0 flex-1">
          {error && <div className="p-4 text-[12.5px] text-danger">{error}</div>}
          {shown && hasViewer(shown.viewer.kind) && <AssetViewer view={shown} extras={extras} full />}
          {shown && !hasViewer(shown.viewer.kind) && <div className="p-4 text-[12.5px] text-fg-subtle">{shown.viewer.problem ?? "This asset has no preview."}</div>}
        </div>
        {facts && shown && (
          <aside className="scroll-quiet w-[280px] shrink-0 overflow-y-auto border-l border-line bg-bg/90 p-3 text-[12px]" data-testid="preview-facts">
            <dl className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1">
              <Fact k="Kind" v={shown.detail.kind} />
              <Fact k="Category" v={shown.detail.category ?? "—"} />
              <Fact k="Formats" v={shown.formats.join(", ") || "—"} />
              {shown.viewer.width && shown.viewer.height ? <Fact k="Size" v={`${shown.viewer.width} × ${shown.viewer.height}`} /> : null}
              {typeof a?.["triangles"] === "number" ? <Fact k="Triangles" v={formatCount(a["triangles"] as number)} /> : null}
              {shown.detail.rig ? <Fact k="Joints" v={String(shown.detail.rig.joints)} /> : null}
              {shown.viewer.clips?.length ? <Fact k="Clips" v={String(shown.viewer.clips.length)} /> : null}
              <Fact k="Tags" v={shown.detail.tags.join(", ") || "—"} />
            </dl>
            <div ref={setExtras} className="mt-3" />
          </aside>
        )}
      </div>
    </div>
  );
}

function Fact({ k, v }: { k: string; v: string }) {
  return (
    <>
      <dt className="text-fg-subtle">{k}</dt>
      <dd className="min-w-0 break-words text-fg">{clipText(v, 300)}</dd>
    </>
  );
}

function OverlayButton({ label, onClick, children, disabled, active }: { label: string; onClick: () => void; children: React.ReactNode; disabled?: boolean; active?: boolean }) {
  return (
    <button type="button" aria-label={label} title={label} disabled={disabled} onClick={onClick} aria-pressed={active} className={`focus-ring flex h-7 min-w-7 items-center justify-center rounded-[6px] px-1.5 text-[12px] font-medium disabled:opacity-35 ${active ? "bg-accent-soft text-accent" : "text-fg-muted hover:bg-surface-2 hover:text-fg"}`}>
      {children}
    </button>
  );
}
