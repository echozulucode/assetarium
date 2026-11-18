import { Download, Play } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { backend } from "../../app/backendRef";
import { FontDemo } from "./FontDemo";
import { type Check, type SelfTestResult, runSelfTest } from "./checks";

const TONE = { pass: "text-success", fail: "text-danger", skip: "text-fg-subtle" } as const;

/** `/#/selftest`: the S3 checks inside the real UI. `?run=0` in the hash query waits for the button. */
export function SelfTestPage() {
  if (location.hash.startsWith("#/selftest/font-demo")) return <FontDemo />;
  return <SelfTest />;
}

function SelfTest() {
  const host = useRef<HTMLDivElement>(null);
  const [checks, setChecks] = useState<Check[]>([]);
  const [result, setResult] = useState<SelfTestResult | null>(null);
  const [running, setRunning] = useState(false);
  const started = useRef(false);

  const run = useCallback(async () => {
    if (running || !host.current) return;
    setRunning(true);
    setResult(null);
    setChecks([]);
    try {
      const r = await runSelfTest(backend(), host.current, setChecks);
      setResult(r);
      (window as unknown as { __selftestResult?: SelfTestResult }).__selftestResult = r;
      document.title = `selftest ${r.summary.fail ? "failed" : "passed"}`;
    } finally {
      setRunning(false);
    }
  }, [running]);

  useEffect(() => {
    if (started.current) return;
    started.current = true;
    if (!/[?&]run=0\b/.test(location.hash)) void run();
  }, [run]);

  const download = () => {
    if (!result) return;
    const url = URL.createObjectURL(new Blob([JSON.stringify(result, null, 2)], { type: "application/json" }));
    const a = document.createElement("a");
    a.href = url;
    a.download = `assetarium-selftest-${result.backend}-${result.startedAt.replace(/[:.]/g, "-")}.json`;
    a.click();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
  };

  return (
    <div className="h-full overflow-y-auto bg-bg p-6 text-fg" data-selftest={result ? (result.summary.fail ? "fail" : "pass") : running ? "running" : "idle"}>
      <div className="mx-auto max-w-3xl">
        <h1 className="text-[18px] font-semibold">Assetarium protocol self-test</h1>
        <p className="mt-1 text-[12.5px] text-fg-muted">
          Loads a model, drags it 200 px, plays a clip and sends hostile paths to the pack protocol. Backend: <b>{backend().kind}</b>. Origin: <code>{location.origin}</code>
        </p>
        <div className="mt-4 flex items-center gap-2">
          <button type="button" onClick={() => void run()} disabled={running} className="focus-ring flex h-8 items-center gap-1.5 rounded-[7px] bg-accent px-3 text-[12.5px] font-medium text-accent-fg disabled:opacity-50"><Play size={13} /> {running ? "Running" : "Run again"}</button>
          <button type="button" onClick={download} disabled={!result} className="focus-ring flex h-8 items-center gap-1.5 rounded-[7px] border border-line px-3 text-[12.5px] text-fg-muted hover:bg-surface-2 disabled:opacity-40"><Download size={13} /> Download JSON</button>
          {result && <span className={`text-[12.5px] ${result.summary.fail ? "text-danger" : "text-success"}`} data-testid="summary">{result.summary.pass} passed, {result.summary.fail} failed, {result.summary.skip} skipped</span>}
        </div>
        <div ref={host} className="mt-4 empty:hidden" />
        <table className="mt-4 w-full text-left text-[12.5px]">
          <thead className="text-fg-subtle"><tr><th className="py-1 pr-3 font-medium">Check</th><th className="py-1 pr-3 font-medium">Result</th><th className="py-1 font-medium">Detail</th></tr></thead>
          <tbody>
            {checks.map((c) => (
              <tr key={c.name} className="border-t border-line align-top">
                <td className="py-1.5 pr-3 whitespace-nowrap">{c.name}</td>
                <td className={`py-1.5 pr-3 font-medium ${TONE[c.status]}`}>{c.status}</td>
                <td className="py-1.5 break-words text-fg-muted">{c.detail}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </div>
  );
}
