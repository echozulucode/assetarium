import { Check, LoaderCircle, X } from "lucide-react";
import type { JobStatus } from "../api/types";
import { formatCount, plural } from "../lib/format";
import { packStage } from "../lib/packForm";
import { useApp } from "../stores/appStore";
import { formatListText, useHiddenFormats } from "../stores/hiddenFormats";
import { useSearch } from "../stores/searchStore";
import { useSelection } from "../stores/selectionStore";
import { HiddenFormatsDialog } from "./HiddenFormatsDialog";
import { JobsMenu } from "./JobsMenu";

const JOB_LABEL: Record<JobStatus["job"], string> = { analyze: "Analyzing", thumbs: "Rendering thumbnails", pack: "Adding", update: "Updating" };

/** Status-bar verb of a running job: an `update` job is "Staging" while it walks and hashes. */
export function jobLabel(j: JobStatus): string {
  if (j.job === "update" && (j.message === "walk" || j.message === "hash" || j.message === "refs")) return "Staging";
  return JOB_LABEL[j.job];
}

export function StatusBar() {
  const catalog = useApp((s) => s.state?.catalog);
  const kind = useApp((s) => s.state?.platform);
  const jobs = useApp((s) => s.jobs);
  const results = useSearch((s) => s.results.length);
  const hasFilter = useSearch((s) => s.resultsQuery.trim().length > 0 || Object.keys(s.filters).length > 0);
  const ms = useSearch((s) => s.lastMs);
  const selected = useSelection((s) => s.selected.size);
  const hiddenExcluded = useSearch((s) => s.facets?.hiddenExcluded ?? 0);
  const hiddenFormats = useSearch((s) => s.facets?.hiddenFormats);

  if (!catalog) return <footer className="h-7 shrink-0 border-t border-line bg-surface" />;
  const running = jobs.filter((j) => j.state === "running");
  const failed = jobs.find((j) => j.state === "failed");

  return (
    <footer className="grid h-7 shrink-0 grid-cols-[1fr_auto_1fr] items-center gap-4 border-t border-line bg-surface px-3 text-[12px] text-fg-muted tnum">
      <div className="flex min-w-0 items-center gap-2">
        {hasFilter ? (
          <span className="truncate">
            <span className="text-fg">{plural(results, "asset")}</span>
            <span className="text-fg-subtle"> of {formatCount(catalog.assets)}</span>
            {ms !== null && <span className="text-fg-subtle"> in {ms < 10 ? ms.toFixed(1) : Math.round(ms)} ms</span>}
          </span>
        ) : (
          <span className="truncate">{plural(catalog.assets, "asset")} in {plural(catalog.packs.length, "pack")}</span>
        )}
        {hiddenExcluded > 0 && <HiddenNote count={hiddenExcluded} formats={hiddenFormats ?? []} />}
        <HiddenFormatsDialog />
      </div>
      <div className="flex items-center justify-center gap-3" role="status" aria-live="polite">
        {running.length === 0 ? (
          <span className="flex items-center gap-1.5 text-fg-subtle">
            {failed ? <span className="text-danger">{failed.message ?? `${failed.job} failed`}</span> : <><Check size={13} strokeWidth={2.4} className="text-success" /> Ready</>}
          </span>
        ) : (
          running.map((j) => (
            <span key={j.job} className="flex items-center gap-1.5" data-job={j.job}>
              <LoaderCircle size={12} className="spin text-accent" />
              {jobLabel(j)}
              {j.pack ? <span className="text-fg-subtle">{j.pack}</span> : null}
              {(j.job === "pack" || j.job === "update") && <span className="text-fg-subtle">· {packStage(j.message)}</span>}
              {j.total > 0 ? (
                <>
                  <span>{formatCount(j.done)} / {formatCount(j.total)}</span>
                  <span className="h-1 w-20 overflow-hidden rounded-full bg-tile">
                    <span className="block h-full rounded-full bg-accent transition-[width] duration-200" style={{ width: `${Math.round((j.done / j.total) * 100)}%` }} />
                  </span>
                </>
              ) : (j.job === "pack" || j.job === "update") && j.done > 0 ? (
                <span>{formatCount(j.done)} found</span>
              ) : (
                <span className="text-fg-subtle">starting…</span>
              )}
              <button type="button" aria-label={`Cancel ${j.job}`} title="Cancel" onClick={() => void useApp.getState().cancelJob(j.job)} className="focus-ring flex h-4 w-4 items-center justify-center rounded-full text-fg-subtle hover:text-fg">
                <X size={11} />
              </button>
            </span>
          ))
        )}
      </div>
      <div className="flex items-center justify-end gap-3">
        <JobsMenu />
        {selected > 0 && <span className="text-fg">{formatCount(selected)} selected</span>}
        {(kind === "mock" || kind === "bridge") && <span className="rounded-[4px] border border-line px-1.5 text-[10.5px] tracking-wide text-fg-subtle uppercase">{kind} data</span>}
        <span className="text-fg-subtle">gen {catalog.generation}</span>
      </div>
    </footer>
  );
}

/** "N assets hidden (meta, url, xml) — change" (§19.25.6): matching assets left out by the hidden formats. */
export function HiddenNote({ count, formats }: { count: number; formats: string[] }) {
  return (
    <span className="flex min-w-0 shrink items-center gap-1 truncate text-fg-subtle" data-testid="hidden-note">
      <span aria-hidden>·</span>
      <span className="truncate">
        {plural(count, "asset")} hidden{formats.length ? ` (${formatListText(formats)})` : ""}
      </span>
      <span aria-hidden>—</span>
      <button type="button" onClick={() => useHiddenFormats.getState().openDialog()} className="focus-ring shrink-0 rounded-[4px] px-0.5 text-accent hover:underline">
        change
      </button>
    </span>
  );
}
