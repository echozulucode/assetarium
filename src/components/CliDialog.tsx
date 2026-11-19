// Settings > Command line & MCP (WP-69): where `assetarium-cli` is (beside the app when installed,
// `target\debug` in dev), how to build it when it is missing, and the `claude mcp add` commands to
// copy, including the `--allow-import` variant for each registered project.
import { Check, Copy, SquareTerminal } from "lucide-react";
import { useEffect, useState } from "react";
import { errorMessage } from "../api/errors";
import type { CliInfo } from "../api/types";
import { backend } from "../app/backendRef";
import { writeClipboard } from "../app/commands";
import { useDialogs } from "../app/dialogs";
import { toast } from "../stores/uiStore";
import { Alert } from "./AddPackDialog";
import { btnGhost, btnOutline, labelCls, Modal } from "./Modal";

export function CliDialog() {
  const open = useDialogs((s) => s.cliOpen);
  if (!open) return null;
  return <Dialog />;
}

function Dialog() {
  const close = useDialogs((s) => s.closeCli);
  const [info, setInfo] = useState<CliInfo | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let live = true;
    backend()
      .cliInfo()
      .then((i) => live && setInfo(i))
      .catch((e) => live && setError(errorMessage(e)));
    return () => {
      live = false;
    };
  }, []);
  return (
    <Modal
      label="Command line & MCP"
      testId="cli-dialog"
      icon={<SquareTerminal size={15} className="shrink-0 text-fg-muted" />}
      title="Command line & MCP"
      onClose={close}
      width={680}
      footer={
        <button type="button" onClick={close} className={btnGhost}>
          Close
        </button>
      }
    >
      {error && <Alert tone="danger">{error}</Alert>}
      {!info && !error && <div className="skeleton h-24 rounded-[8px] bg-tile" />}
      {info && (
        <div data-testid="cli-info" data-found={info.found || undefined}>
          <p className="text-[12.5px] text-fg-muted">
            The app does everything on its own. The command-line tool <span className="font-mono text-fg">assetarium-cli</span> is for scripts and for AI agents through its MCP server; it uses the same catalog and settings.
          </p>
          <div className={`${labelCls} mt-3`}>Executable</div>
          {info.found && info.path ? (
            <CopyRow text={info.path} label="Copy path" testId="cli-path" />
          ) : (
            <div className="mt-1 rounded-[8px] border border-dashed border-line px-3 py-2 text-[12.5px]" data-testid="cli-missing">
              <div className="font-medium text-warning">Not built</div>
              <div className="mt-0.5 text-fg-muted">Looked for it in:</div>
              <ul className="mt-0.5 font-mono text-[11.5px] text-fg-subtle">
                {info.searched.map((s) => (
                  <li key={s} className="truncate" title={s}>
                    {s}
                  </li>
                ))}
              </ul>
              <div className="mt-2 text-fg-muted">
                Build it from the repository folder (<Code>just dev</Code> also builds it), then open this again:
              </div>
              <CopyRow text={info.buildCommand} label="Copy" testId="cli-build" />
            </div>
          )}
          <div className={`${labelCls} mt-4`}>Register the MCP server with Claude Code</div>
          {info.mcpCommand ? (
            <>
              <CopyRow text={info.mcpCommand} label="Copy" testId="cli-mcp" />
              <div className="mt-1 text-[11.5px] text-fg-subtle">
                Read-only: search, show, preview and resolve. Run it in a terminal; <Code>claude mcp list</Code> shows the result.
              </div>
              {info.mcpImportCommands.length > 0 && (
                <>
                  <div className={`${labelCls} mt-3`}>…allowed to import into a registered project</div>
                  {info.mcpImportCommands.map((c) => (
                    <div key={c.project} className="mt-1.5">
                      <div className="truncate font-mono text-[11px] text-fg-muted" title={c.project}>
                        {c.project}
                      </div>
                      <CopyRow text={c.command} label="Copy" testId="cli-mcp-import" />
                    </div>
                  ))}
                  <div className="mt-1 text-[11.5px] text-fg-subtle">
                    With <Code>--allow-import</Code>, agents can copy assets into that project folder (and nowhere else).
                  </div>
                </>
              )}
            </>
          ) : (
            <div className="mt-1 text-[12.5px] text-fg-subtle">Available once the CLI is built.</div>
          )}
        </div>
      )}
    </Modal>
  );
}

function CopyRow({ text, label, testId }: { text: string; label: string; testId?: string }) {
  const [copied, setCopied] = useState(false);
  const copy = async () => {
    try {
      await writeClipboard(text);
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    } catch (e) {
      toast.error("Could not copy to the clipboard", errorMessage(e));
    }
  };
  return (
    <div className="mt-1 flex items-center gap-2" data-testid={testId}>
      <code className="min-w-0 flex-1 overflow-x-auto rounded-[6px] border border-line bg-surface-2 px-2 py-1.5 font-mono text-[11.5px] whitespace-nowrap text-fg" title={text}>
        {text}
      </code>
      <button type="button" onClick={() => void copy()} className={btnOutline} aria-label={`${label}: ${text}`}>
        {copied ? <Check size={13} className="text-success" /> : <Copy size={13} />} {copied ? "Copied" : label}
      </button>
    </div>
  );
}

function Code({ children }: { children: React.ReactNode }) {
  return <code className="rounded-[4px] bg-surface-2 px-1 font-mono text-[11px] text-fg">{children}</code>;
}
