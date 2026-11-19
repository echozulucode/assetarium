// App state: catalog info, settings, jobs, backend events.
import { create } from "zustand";
import type { AppEvent, AppState, JobStatus, Settings } from "../api/types";
import { errorMessage } from "../api/errors";
import { backend } from "../app/backendRef";
import { toast } from "./uiStore";

interface AppStore {
  ready: boolean;
  state: AppState | null;
  settings: Settings | null;
  jobs: JobStatus[];
  /** Setup screen: a command is in flight / its last error. */
  opening: boolean;
  setupError: string | null;

  init(): Promise<void>;
  refresh(): Promise<void>;
  setCatalog(dir: string): Promise<boolean>;
  /** Take a whole `AppState` from a command that returns one (`init_catalog`, WP-68). */
  applyState(s: AppState): void;
  pickCatalog(): Promise<boolean>;
  updateSettings(patch: Partial<Settings>): Promise<void>;
  startJob(job: JobStatus["job"]): Promise<void>;
  cancelJob(job: JobStatus["job"]): Promise<void>;
  onEvent(e: AppEvent): void;
}

export const useApp = create<AppStore>((set, get) => ({
  ready: false,
  state: null,
  settings: null,
  jobs: [],
  opening: false,
  setupError: null,

  async init() {
    await get().refresh();
    set({ ready: true });
  },

  async refresh() {
    try {
      const s = await backend().getAppState();
      set({ state: s, settings: s.settings, jobs: s.jobs });
    } catch (e) {
      toast.error("Couldn't load application state", errorMessage(e));
    }
  },

  applyState(s) {
    set({ state: s, settings: s.settings, jobs: s.jobs, setupError: null });
  },

  async setCatalog(dir) {
    set({ opening: true, setupError: null });
    try {
      const s = await backend().setCatalog(dir);
      set({ state: s, settings: s.settings, jobs: s.jobs });
      return !s.setupNeeded;
    } catch (e) {
      set({ setupError: errorMessage(e) });
      return false;
    } finally {
      set({ opening: false });
    }
  },

  async pickCatalog() {
    set({ opening: true, setupError: null });
    try {
      const s = await backend().pickCatalog();
      if (!s) return false;
      set({ state: s, settings: s.settings, jobs: s.jobs });
      return !s.setupNeeded;
    } catch (e) {
      set({ setupError: errorMessage(e) });
      return false;
    } finally {
      set({ opening: false });
    }
  },

  async updateSettings(patch) {
    const prev = get().settings;
    if (prev) set({ settings: { ...prev, ...patch } }); // optimistic
    try {
      set({ settings: await backend().updateSettings(patch) });
    } catch (e) {
      if (prev) set({ settings: prev });
      toast.error("Couldn't save settings", errorMessage(e));
    }
  },

  async startJob(job) {
    try {
      await backend().startJob(job);
    } catch (e) {
      toast.error(job === "analyze" ? "Couldn't start analysis" : "Couldn't start thumbnails", errorMessage(e));
    }
  },

  async cancelJob(job) {
    try {
      await backend().cancelJob(job);
    } catch (e) {
      toast.error("Couldn't cancel", errorMessage(e));
    }
  },

  onEvent(e) {
    if (e.type === "job-progress") {
      const { type: _t, ...status } = e;
      const prev = get().jobs.find((j) => j.job === status.job);
      set((s) => ({ jobs: [...s.jobs.filter((j) => j.job !== status.job), status].sort((a, b) => (a.job < b.job ? -1 : 1)) }));
      // The pack job ended (WP-68): the pack list and totals changed; say how it went once.
      if (status.job === "pack" && status.state !== "running" && prev?.state === "running") {
        void get().refresh();
        if (status.state === "done") toast.success("Pack added", status.message ?? undefined);
        else if (status.state === "failed") toast.error("Adding the pack failed", status.message ?? undefined);
        else if (status.state === "canceled") toast.info("Adding the pack was canceled", status.message ?? undefined);
      }
    } else {
      const s0 = get().state;
      set((s) => (s.state?.catalog ? { state: { ...s.state, catalog: { ...s.state.catalog, generation: e.generation } } } : s));
      // A pack just landed in an empty catalog, or one is being added: refresh totals and packs
      // (one cheap `get_app_state`; the grid's own refresh is the search store's, WP-65).
      const adding = get().jobs.some((j) => j.job === "pack" && j.state === "running");
      if (s0?.catalog && (s0.catalog.assets === 0 || adding)) void get().refresh();
    }
  },
}));
