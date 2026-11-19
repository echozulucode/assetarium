// Jobs (WP-64, contract §19.5.6/§19.5.8): "Analyze" and "Render thumbnails" with their state,
// cancel, and the auto-analyze setting; progress itself shows in the status bar.
import { ListTodo } from "lucide-react";
import { useState } from "react";
import type { JobStatus } from "../api/types";
import { useDialogs } from "../app/dialogs";
import { formatCount } from "../lib/format";
import { packStage } from "../lib/packForm";
import { useApp } from "../stores/appStore";
import { Menu, type MenuEntry } from "./Menu";

const JOBS: { job: JobStatus["job"]; label: string }[] = [
  { job: "analyze", label: "Analyze packs" },
  { job: "thumbs", label: "Render thumbnails" },
];

/** One line about a job's last state for the menu's secondary text. */
export function jobSummary(j: JobStatus | undefined): string {
  if (!j || j.state === "idle") return "not run yet";
  if (j.state === "running" && (j.job === "pack" || j.job === "update")) return `${j.pack ?? "pack"} · ${packStage(j.message)}${j.total > 0 ? ` ${formatCount(j.done)} / ${formatCount(j.total)}` : ""}`;
  if (j.state === "running") return `running ${formatCount(j.done)} / ${formatCount(j.total)}${j.pack ? ` · ${j.pack}` : ""}`;
  if (j.state === "done") return j.message ?? "done";
  if (j.state === "canceled") return "canceled";
  return j.message ?? "failed";
}

export function jobItems(jobs: JobStatus[], autoAnalyze: boolean | undefined): MenuEntry[] {
  const app = useApp.getState();
  const by = new Map(jobs.map((j) => [j.job, j]));
  const items: MenuEntry[] = [{ type: "heading", id: "h", label: "Background jobs" }];
  for (const { job, label } of JOBS) {
    const j = by.get(job);
    const running = j?.state === "running";
    items.push(
      running
        ? { id: `cancel-${job}`, label: `Cancel: ${label.toLowerCase()}`, secondary: jobSummary(j), onSelect: () => void app.cancelJob(job) }
        : { id: job, label, secondary: jobSummary(j), danger: j?.state === "failed", onSelect: () => void app.startJob(job) },
    );
  }
  // The pack job (WP-68): its state once it has run, and the way to start one.
  const pack = by.get("pack");
  items.push(
    pack?.state === "running"
      ? { id: "cancel-pack", label: "Cancel: adding a pack", secondary: jobSummary(pack), onSelect: () => void app.cancelJob("pack") }
      : { id: "add-pack", label: "Add pack…", secondary: pack ? jobSummary(pack) : "add a pack folder to the catalog", danger: pack?.state === "failed", onSelect: () => useDialogs.getState().openAddPack() },
  );
  // The update job (WP-69): staging or applying a new release of a pack.
  const update = by.get("update");
  items.push(
    update?.state === "running"
      ? { id: "cancel-update", label: "Cancel: updating a pack", secondary: jobSummary(update), onSelect: () => void app.cancelJob("update") }
      : { id: "update-pack", label: "Update pack…", secondary: update ? jobSummary(update) : "stage a new release of a pack", danger: update?.state === "failed", onSelect: () => useDialogs.getState().openUpdate(update?.pack ?? null) },
  );
  if (autoAnalyze !== undefined) {
    items.push({ type: "separator", id: "s" });
    items.push({ id: "auto", label: "Analyze new packs on start", role: "menuitemcheckbox", checked: autoAnalyze, keepOpen: true, onSelect: () => void app.updateSettings({ autoAnalyze: !autoAnalyze }) });
  }
  return items;
}

export function JobsMenu() {
  const jobs = useApp((s) => s.jobs);
  const auto = useApp((s) => s.settings?.autoAnalyze);
  const [anchor, setAnchor] = useState<DOMRect | null>(null);
  const running = jobs.some((j) => j.state === "running");
  return (
    <>
      <button
        type="button"
        aria-label="Jobs"
        aria-haspopup="menu"
        aria-expanded={!!anchor}
        title="Analyze packs, render thumbnails"
        onClick={(e) => setAnchor(anchor ? null : e.currentTarget.getBoundingClientRect())}
        className={["focus-ring flex h-5 items-center gap-1 rounded-[5px] px-1.5 text-[11.5px] transition-colors", anchor ? "bg-surface-2 text-fg" : running ? "text-accent hover:bg-surface-2" : "text-fg-subtle hover:bg-surface-2 hover:text-fg"].join(" ")}
      >
        <ListTodo size={12} /> Jobs
      </button>
      {anchor && <Menu at={anchor} items={jobItems(jobs, auto)} onClose={() => setAnchor(null)} align="end" minWidth={280} label="Jobs" />}
    </>
  );
}
