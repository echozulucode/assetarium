import { useEffect, useState } from "react";
import type { AssetView } from "../../api/types";
import { Notice } from "../ui";
import { viewerUrl } from "../urls";

const SAMPLES = ["The quick brown fox jumps over the lazy dog", "ABCDEFGHIJKLMNOPQRSTUVWXYZ", "abcdefghijklmnopqrstuvwxyz", "0123456789 !?&@#%()[]{}"];

let seq = 0;

export function FontViewer({ view }: { view: AssetView }) {
  const v = view.viewer;
  const url = v.main ? viewerUrl(v.main, "font") : null;
  const [family, setFamily] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(v.problem);
  const [text, setText] = useState(SAMPLES[0]);
  const [size, setSize] = useState(28);

  // The family name is generated here, never taken from the file or the asset name.
  useEffect(() => {
    if (!url) return;
    let cancelled = false;
    const name = `asset-font-${++seq}`;
    const face = new FontFace(name, `url("${url}")`);
    face
      .load()
      .then((f) => {
        if (cancelled) return;
        document.fonts.add(f);
        setFamily(name);
      })
      .catch(() => !cancelled && setProblem("This font could not be loaded."));
    return () => {
      cancelled = true;
      document.fonts.delete(face);
    };
  }, [url]);

  const style = { fontFamily: family ? `"${family}", sans-serif` : "sans-serif", fontSize: size };
  return (
    // pt-10: the detail panel's kind badge sits in the top-left corner; the sample input starts below it.
    <div className="absolute inset-0 flex flex-col gap-2 overflow-hidden p-3 pt-10" data-viewer="font" data-family={family ?? ""}>
      <input value={text} onChange={(e) => setText(e.target.value.slice(0, 200))} aria-label="Sample text" className="focus-ring h-7 shrink-0 rounded-[6px] border border-line bg-surface-2 px-2 text-[12px] text-fg" />
      <div className="scroll-quiet min-h-0 flex-1 overflow-y-auto text-fg" style={style}>
        <div className="leading-tight break-words" data-testid="font-sample">{text || " "}</div>
        <div className="mt-3 space-y-1 leading-tight text-fg-muted" style={{ fontSize: Math.max(12, size * 0.6) }}>
          {SAMPLES.slice(1).map((s) => <div key={s} className="break-all">{s}</div>)}
        </div>
      </div>
      <label className="flex shrink-0 items-center gap-2 text-[11px] text-fg-subtle">
        Size
        <input type="range" min={10} max={96} value={size} onChange={(e) => setSize(Number(e.target.value))} aria-label="Sample size" className="flex-1 accent-[var(--accent)]" />
        <span className="w-8 text-right tabular-nums">{size}</span>
      </label>
      {problem && <Notice>{problem}</Notice>}
    </div>
  );
}
