import { Axis3d, Box, Camera, Grid3x3, Pause, Play, RotateCcw, Waypoints } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { AssetView, ClipSource } from "../../api/types";
import { backend } from "../../app/backendRef";
import { useElementSize } from "../../hooks/useElementSize";
import { useApp } from "../../stores/appStore";
import { toast } from "../../stores/uiStore";
import { Notice, ToolButton } from "../ui";
import { modelFormat, viewerUrl } from "../urls";
import { buildClipChoices, clipOptionLabel, missingOnModelText } from "./clips";
import { type CameraPreset, ModelEngine } from "./engine";
import { SupersededError, type ModelInfo } from "./session";

const fmt = (n: number) => (Math.abs(n) >= 100 ? n.toFixed(0) : n.toFixed(2));

const PRESETS: { id: CameraPreset; label: string }[] = [
  { id: "front", label: "Front" },
  { id: "back", label: "Back" },
  { id: "left", label: "Left" },
  { id: "right", label: "Right" },
  { id: "top", label: "Top" },
  { id: "iso", label: "3/4" },
];
const BACKGROUNDS: { id: string; label: string; hex: number }[] = [
  { id: "dark", label: "Dark", hex: 0x0f1114 },
  { id: "grey", label: "Grey", hex: 0x5a5f68 },
  { id: "light", label: "Light", hex: 0xe8eaee },
];

/** `full`: the full-screen preview (contract v5 §19.27.5) adds camera presets, plain shading, a
 *  background choice and a snapshot. */
export function ModelViewer({ view, full = false }: { view: AssetView; full?: boolean }) {
  const v = view.viewer;
  const hostRef = useRef<HTMLDivElement>(null);
  const engineRef = useRef<ModelEngine | null>(null);
  const size = useElementSize(hostRef);
  const settingsGrid = useApp((s) => s.settings?.viewerGrid ?? true);
  const [info, setInfo] = useState<ModelInfo | null>(null);
  const [problem, setProblem] = useState<string | null>(v.problem);
  const [loading, setLoading] = useState(true);
  const [grid, setGrid] = useState(settingsGrid);
  const [axes, setAxes] = useState(false);
  const [wire, setWire] = useState(false);
  const [compat, setCompat] = useState<ClipSource[]>([]);
  const [clipKey, setClipKey] = useState("");
  const [playing, setPlaying] = useState(false);
  const [unbound, setUnbound] = useState(0);
  const [azimuth, setAzimuth] = useState(0);
  const [clipTime, setClipTime] = useState(0);
  const [plain, setPlain] = useState(false);
  const [bgIdx, setBgIdx] = useState(0);

  const url = v.main ? viewerUrl(v.main, "model") : null;
  const format = modelFormat(v);

  // One renderer per mounted viewer; the asset changes by remounting (key) or by this effect.
  useEffect(() => {
    // A fresh canvas per engine: a context that was force-lost (StrictMode remount, asset change) cannot be reused.
    const canvas = document.createElement("canvas");
    canvas.className = "block h-full w-full touch-none";
    canvas.setAttribute("aria-label", "3D preview. Drag to rotate, scroll to zoom, right-drag to pan.");
    hostRef.current!.prepend(canvas);
    let engine: ModelEngine;
    try {
      engine = new ModelEngine(canvas);
    } catch (e) {
      canvas.remove();
      setProblem(`3D preview is unavailable: ${e instanceof Error ? e.message : String(e)}`);
      setLoading(false);
      return;
    }
    engineRef.current = engine;
    engine.onChange = () => {
      setAzimuth(engine.view().azimuth);
      setClipTime(engine.time);
    };
    return () => {
      engine.dispose();
      canvas.remove();
      engineRef.current = null;
    };
  }, []);

  useEffect(() => {
    engineRef.current?.resize(size.width, size.height);
  }, [size.width, size.height]);

  useEffect(() => {
    const engine = engineRef.current;
    if (!engine || !url) {
      setLoading(false);
      return;
    }
    let cancelled = false;
    setLoading(true);
    setProblem(null);
    setInfo(null);
    setClipKey("");
    setPlaying(false);
    engine.showGrid(grid);
    engine
      .load(url, format, v.files)
      .then((i) => {
        if (cancelled) return;
        setInfo(i);
        if (i.failed.length) setProblem(`${i.failed.length} companion file(s) did not load (textures may be missing).`);
        engine.resize(hostRef.current?.clientWidth ?? 1, hostRef.current?.clientHeight ?? 1);
        setAzimuth(engine.view().azimuth);
      })
      .catch((e) => {
        if (!cancelled && !(e instanceof SupersededError)) setProblem(`Could not load this model: ${e instanceof Error ? e.message : String(e)}`);
      })
      .finally(() => !cancelled && setLoading(false));
    return () => {
      cancelled = true;
    };
    // grid is applied separately; reloading on toggle would be wasteful
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [url, format]);

  // Clips from other files on the same rig: the backend decides compatibility.
  useEffect(() => {
    let cancelled = false;
    setCompat([]);
    if (v.rig) {
      backend()
        .compatibleClips(view.detail.id)
        .then((c) => !cancelled && setCompat(c))
        .catch(() => {});
    }
    return () => {
      cancelled = true;
    };
  }, [view.detail.id, v.rig]);

  const choices = useMemo(() => buildClipChoices(info?.ownClips ?? [], compat), [info, compat]);

  const choose = useCallback(
    async (key: string) => {
      const engine = engineRef.current;
      if (!engine) return;
      setClipKey(key);
      if (!key) {
        engine.stopClip();
        setPlaying(false);
        return;
      }
      const c = choices.find((x) => x.key === key);
      if (!c) return;
      try {
        let report;
        if (c.origin === "own") report = engine.playOwn(c.clip);
        else {
          const src = compat[c.sourceIndex!];
          report = await engine.playShared(viewerUrl(src.main, "clips"), backend().kind === "mock" ? "glb" : src.format, c.clip);
        }
        setUnbound(report?.unbound.length ?? 0);
        setPlaying(!!report);
        if (!report) setProblem(`Clip "${c.clip}" was not found in its file.`);
      } catch (e) {
        if (!(e instanceof SupersededError)) setProblem(`Could not load the clip: ${e instanceof Error ? e.message : String(e)}`);
      }
    },
    [choices, compat],
  );

  const eng = () => engineRef.current;
  const toggleGrid = () => {
    setGrid(!grid);
    eng()?.showGrid(!grid);
  };
  const toggleAxes = () => {
    setAxes(!axes);
    eng()?.showAxes(!axes);
  };
  const toggleWire = () => {
    setWire(!wire);
    eng()?.setWireframe(!wire);
  };
  const togglePlain = () => {
    setPlain(!plain);
    eng()?.setPlain(!plain);
  };
  const nextBackground = () => {
    const i = (bgIdx + 1) % BACKGROUNDS.length;
    setBgIdx(i);
    eng()?.setBackground(BACKGROUNDS[i].hex);
  };
  const snapshot = async () => {
    const blob = await eng()?.snapshot();
    if (!blob) return;
    try {
      await navigator.clipboard.write([new ClipboardItem({ "image/png": blob })]);
      toast.success("Snapshot copied", "The current view is on the clipboard as a picture.");
    } catch {
      // No image clipboard here (browser preview): save it instead.
      const a = document.createElement("a");
      a.href = URL.createObjectURL(blob);
      a.download = `${view.detail.name || "snapshot"}.png`;
      a.click();
      setTimeout(() => URL.revokeObjectURL(a.href), 2000);
    }
  };
  const togglePlay = () => {
    const e = eng();
    if (!e || !clipKey) return;
    if (e.isPlaying) e.pause();
    else e.play();
    setPlaying(e.isPlaying);
  };

  const own = choices.filter((c) => c.origin === "own");
  const exact = choices.filter((c) => c.origin === "shared" && c.relation === "exact");
  const compatible = choices.filter((c) => c.origin === "shared" && c.relation === "compatible");
  const current = choices.find((c) => c.key === clipKey);
  const dropped = current?.relation === "compatible" && current.missingOnModel.length > 0;

  return (
    <div ref={hostRef} className="absolute inset-0" data-viewer="model" data-azimuth={azimuth.toFixed(4)} data-clip-time={clipTime.toFixed(4)} data-tris={info?.triangles ?? ""} data-loading={loading ? "1" : "0"} data-clip={clipKey}>
      <div className="absolute top-2 right-2 flex items-center gap-0.5 rounded-[7px] bg-bg/75 p-0.5 backdrop-blur-sm">
        <ToolButton label="Grid" active={grid} onClick={toggleGrid}><Grid3x3 size={13} /></ToolButton>
        <ToolButton label="Axes" active={axes} onClick={toggleAxes}><Axis3d size={13} /></ToolButton>
        <ToolButton label="Wireframe" active={wire} onClick={toggleWire}><Waypoints size={13} /></ToolButton>
        <ToolButton label="Reset view" onClick={() => eng()?.resetView()}><RotateCcw size={13} /></ToolButton>
        {full && (
          <>
            <ToolButton label="Plain shading (no textures)" active={plain} onClick={togglePlain}><Box size={13} /></ToolButton>
            <ToolButton label={`Background: ${BACKGROUNDS[bgIdx].label}`} onClick={nextBackground}>{BACKGROUNDS[bgIdx].label}</ToolButton>
            <ToolButton label="Copy a snapshot of the view" onClick={() => void snapshot()}><Camera size={13} /></ToolButton>
          </>
        )}
      </div>
      {full && (
        <div className="absolute top-10 right-2 flex items-center gap-0.5 rounded-[7px] bg-bg/75 p-0.5 backdrop-blur-sm" role="group" aria-label="Camera">
          {PRESETS.map((p) => (
            <ToolButton key={p.id} label={`${p.label} view`} onClick={() => eng()?.setPreset(p.id)}>{p.label}</ToolButton>
          ))}
        </div>
      )}
      <div className="absolute right-2 bottom-2 left-2 flex flex-col gap-1">
        {problem && <Notice>{problem}</Notice>}
        {dropped && (
          <Notice>
            <span data-testid="clip-missing">Compatible rig, {missingOnModelText(current!.missingOnModel)}: {unbound > 0 ? `${unbound} track(s) for those joints are dropped.` : "their tracks are dropped."}</span>
          </Notice>
        )}
        {unbound > 0 && !dropped && <Notice>{unbound} animation track(s) do not match this model's skeleton.</Notice>}
        <div className="flex items-end justify-between gap-2">
          <div className="min-w-0 rounded-[6px] bg-bg/75 px-2 py-1 text-[10.5px] leading-tight text-fg-muted backdrop-blur-sm" data-testid="bounds">
            {loading ? "Loading..." : info ? `${fmt(info.size[0])} x ${fmt(info.size[1])} x ${fmt(info.size[2])} · ${info.triangles.toLocaleString()} tris${info.joints ? ` · ${info.joints} joints` : ""}` : ""}
          </div>
          {choices.length > 0 && (
            <div className="flex shrink-0 items-center gap-0.5 rounded-[7px] bg-bg/75 p-0.5 backdrop-blur-sm">
              <ToolButton label={playing ? "Pause clip" : "Play clip"} disabled={!clipKey} onClick={togglePlay}>{playing ? <Pause size={12} /> : <Play size={12} />}</ToolButton>
              <select aria-label="Animation clip" value={clipKey} onChange={(e) => void choose(e.target.value)} title={current ? clipOptionLabel(current) : undefined} className="focus-ring h-6 max-w-[132px] rounded-[5px] bg-transparent text-[11px] text-fg-muted">
                <option value="">No clip</option>
                {own.length > 0 && (
                  <optgroup label="This model">
                    {own.map((c) => <option key={c.key} value={c.key}>{c.label}</option>)}
                  </optgroup>
                )}
                {exact.length > 0 && (
                  <optgroup label="Same rig">
                    {exact.map((c) => <option key={c.key} value={c.key}>{clipOptionLabel(c)}</option>)}
                  </optgroup>
                )}
                {compatible.length > 0 && (
                  <optgroup label="Compatible rig">
                    {compatible.map((c) => <option key={c.key} value={c.key} data-relation="compatible">{clipOptionLabel(c)}</option>)}
                  </optgroup>
                )}
              </select>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
