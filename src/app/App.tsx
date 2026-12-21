import { useEffect } from "react";
import { AddPackDialog } from "../components/AddPackDialog";
import { AssetContextMenu } from "../components/AssetContextMenu";
import { CliDialog } from "../components/CliDialog";
import { ContextMenuHost, installContextMenuRule } from "../components/ContextMenuHost";
import { PackManageDialogs } from "../components/PackManageDialogs";
import { PreviewOverlay } from "../components/PreviewOverlay";
import { AssetGrid } from "../components/AssetGrid";
import { DetailPanel } from "../components/DetailPanel";
import { EmptyCatalog, NoResults, Searching, SetupScreen } from "../components/EmptyState";
import { FacetsPanel } from "../components/FacetsPanel";
import { FilterChips } from "../components/FilterChips";
import { ImportDialog } from "../components/ImportDialog";
import { MultiSelectionToolbar } from "../components/MultiSelectionToolbar";
import { NewCatalogDialog } from "../components/NewCatalogDialog";
import { PacksDialog } from "../components/PacksDialog";
import { StatusBar } from "../components/StatusBar";
import { Toasts } from "../components/Toasts";
import { TopBar } from "../components/TopBar";
import { UpdatePackDialog } from "../components/UpdatePackDialog";
import { useApp } from "../stores/appStore";
import { useDetail } from "../stores/detailStore";
import { useSearch } from "../stores/searchStore";
import { useSelection } from "../stores/selectionStore";
import { toast, useUi } from "../stores/uiStore";
import { updateStore } from "../stores/updateStore";
import { backend } from "./backendRef";


/** The once-per-catalog licence check waits this long after the catalog opens (§19.27.3). */
const LICENSE_CHECK_DELAY_MS = 20_000;
export function App() {
  const ready = useApp((s) => s.ready);
  const catalogPath = useApp((s) => s.state?.catalog?.path ?? null);

  // Bootstrap + backend events (catalog moved, job progress).
  useEffect(() => {
    let off: (() => void) | undefined;
    let cancelled = false;
    void backend()
      .onEvent((e) => {
        useApp.getState().onEvent(e);
        if (e.type === "catalog-changed") {
          useSearch.getState().refresh();
          useDetail.getState().invalidate();
        }
      })
      .then((u) => (cancelled ? u() : (off = u)));
    void useApp.getState().init();
    return () => {
      cancelled = true;
      off?.();
    };
  }, []);

  // A catalog was opened (or the app started with one): start from a clean slate and search.
  useEffect(() => {
    if (!ready) return;
    useSelection.getState().reset();
    useDetail.getState().reset();
    useSearch.getState().reset();
    if (catalogPath !== null) void useSearch.getState().runNow();
  }, [ready, catalogPath]);

  // Once per opened catalog: record the clear licences of packs that have none (contract v5
  // §19.27.3). Packs marked as the developer's own are skipped. A refusal (the bridge without
  // --allow-writes, a running job) is silent: Packs → Check licences does the same on demand.
  // It starts a while after the catalog opens, so its folder walks never compete with the first
  // searches and previews.
  useEffect(() => {
    if (!ready || catalogPath === null || backend().kind === "mock") return;
    let live = true;
    const timer = setTimeout(() => {
      void backend()
        .detectLicenses(true, true)
        .then((out) => {
          if (!live) return;
          const rec = out.filter((o) => o.status === "recorded");
          if (rec.length) {
            toast.success(`${rec.length} pack licence${rec.length === 1 ? "" : "s"} recorded`, rec.map((o) => `${o.pack}: ${o.license}`).join(", "));
            void useApp.getState().refresh();
          }
        })
        .catch(() => {});
    }, LICENSE_CHECK_DELAY_MS);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [ready, catalogPath]);

  // Ask for an app update once per session (best effort; offline is fine, §19.27.7).
  useEffect(() => {
    void updateStore.getState().checkOnLaunch();
  }, []);

  // The web page's own context menu never appears (contract v5 §19.27.5).
  useEffect(() => installContextMenuRule(import.meta.env.DEV), []);

  // Ctrl+B toggles the filters panel.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "b") {
        e.preventDefault();
        const ui = useUi.getState();
        ui.setFacetsOpen(!ui.facetsOpen);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  return (
    <div className="flex h-full flex-col bg-bg text-fg">
      <TopBar />
      <main className="relative flex min-h-0 flex-1">{ready && <Main />}</main>
      <StatusBar />
      <AssetContextMenu />
      <ContextMenuHost />
      <PackManageDialogs />
      <PreviewOverlay />
      <ImportDialog />
      <AddPackDialog />
      <PacksDialog />
      <NewCatalogDialog />
      <UpdatePackDialog />
      <CliDialog />
      <Toasts />
    </div>
  );
}

function Main() {
  const catalog = useApp((s) => s.state?.catalog ?? null);
  const facetsOpen = useUi((s) => s.facetsOpen);
  if (!catalog) return <SetupScreen />;
  return (
    <>
      {facetsOpen && <FacetsPanel />}
      <section className="relative flex min-w-0 flex-1 flex-col">
        <FilterChips />
        <div className="relative min-h-0 flex-1">
          <Center path={catalog.path} total={catalog.assets} />
        </div>
      </section>
      <DetailPanel />
    </>
  );
}

function Center({ path, total }: { path: string; total: number }) {
  const loaded = useSearch((s) => s.loaded);
  const count = useSearch((s) => s.results.length);
  if (total === 0) return <EmptyCatalog path={path} />;
  if (!loaded) return <Searching />;
  if (count === 0) return <NoResults />;
  return (
    <>
      <AssetGrid />
      <MultiSelectionToolbar />
    </>
  );
}
