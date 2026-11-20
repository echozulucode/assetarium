// The MAT property table below the material preview (WP-72U, contract v5 §19.25.5): the shader,
// keywords, colours as swatches, floats, and textures with found / not found. Built only from the
// `unitymat` analysis facts; every name and value is untrusted text from a pack file.
import { Check, X } from "lucide-react";
import { clipText, clipTitle } from "../../lib/format";
import { isHdr, numText, swatchCss, type UnityMatFacts } from "./unitymat";

const head = "px-2 pt-2 pb-0.5 text-[10.5px] font-semibold tracking-wide text-fg-subtle uppercase";
const cellName = "max-w-[120px] truncate py-0.5 pr-2 pl-2 font-mono text-[11.5px] text-fg-muted select-text";

export function MaterialTable({ facts }: { facts: UnityMatFacts }) {
  const guid = facts.shader?.guid;
  return (
    <div className="mt-2 rounded-[10px] border border-line bg-surface-2 pb-1.5 text-[12px]" data-testid="material-table">
      <div className="flex items-center gap-2 border-b border-line px-2.5 py-1.5">
        <span className="text-[11.5px] font-semibold text-fg">Material</span>
        <span className="min-w-0 truncate font-mono text-[11.5px] text-fg-muted select-text" title={clipTitle(facts.name)}>{clipText(facts.name || "(unnamed)", 64)}</span>
        {facts.truncated && <span className="ml-auto shrink-0 text-[11px] text-warning">truncated</span>}
      </div>
      <table className="w-full table-fixed border-collapse">
        <colgroup>
          <col className="w-[44%]" />
          <col />
        </colgroup>
        <tbody>
          <tr>
            <td colSpan={2} className={head}>Shader</td>
          </tr>
          <tr data-row="shader">
            <td className={cellName}>{facts.shader ? (guid ? "guid" : "built-in") : "—"}</td>
            <td className="truncate py-0.5 pr-2 font-mono text-[11.5px] text-fg select-text" title={guid ? clipTitle(guid) : undefined}>
              {facts.shader ? `${guid ? clipText(guid, 40) : "—"}${facts.shader.fileID !== undefined ? ` · fileID ${facts.shader.fileID}` : ""}` : "not recorded"}
            </td>
          </tr>
          {facts.keywords.length > 0 && (
            <tr data-row="keywords">
              <td className={cellName}>keywords</td>
              <td className="py-0.5 pr-2 font-mono text-[11.5px] break-words text-fg select-text">{facts.keywords.map((k) => clipText(k, 48)).join(" ")}</td>
            </tr>
          )}

          {facts.colors.length > 0 && (
            <tr>
              <td colSpan={2} className={head}>Colors</td>
            </tr>
          )}
          {facts.colors.map((c, i) => {
            const css = swatchCss(c);
            return (
              <tr key={`c${i}`} data-row="color" data-name={c.name}>
                <td className={cellName} title={clipTitle(c.name)}>{clipText(c.name, 48)}</td>
                <td className="py-0.5 pr-2">
                  <span className="flex items-center gap-1.5">
                    <span
                      data-testid="swatch"
                      className="inline-block h-3.5 w-6 shrink-0 rounded-[3px] border border-line-strong checkerboard"
                      style={css ? { backgroundImage: `linear-gradient(${css}, ${css})` } : undefined}
                      title={css ?? "not a colour"}
                    />
                    <span className="truncate font-mono text-[11px] text-fg tabular-nums select-text">
                      {numText(c.r)} {numText(c.g)} {numText(c.b)} {numText(c.a)}
                    </span>
                    {isHdr(c) && <span className="shrink-0 text-[10px] text-fg-subtle">HDR</span>}
                  </span>
                </td>
              </tr>
            );
          })}

          {facts.floats.length > 0 && (
            <tr>
              <td colSpan={2} className={head}>Floats</td>
            </tr>
          )}
          {facts.floats.map((f, i) => (
            <tr key={`f${i}`} data-row="float" data-name={f.name}>
              <td className={cellName} title={clipTitle(f.name)}>{clipText(f.name, 48)}</td>
              <td className="py-0.5 pr-2 font-mono text-[11.5px] text-fg tabular-nums select-text">{numText(f.value)}</td>
            </tr>
          ))}

          {facts.textures.length > 0 && (
            <tr>
              <td colSpan={2} className={head}>Textures</td>
            </tr>
          )}
          {facts.textures.map((t, i) => {
            const assigned = !!t.guid || (t.fileID !== undefined && t.fileID !== 0);
            return (
              <tr key={`t${i}`} data-row="texture" data-name={t.name} data-found={t.found ? "1" : "0"}>
                <td className={cellName} title={clipTitle(t.name)}>{clipText(t.name, 48)}</td>
                <td className="py-0.5 pr-2">
                  <div className="flex items-center gap-1.5 text-[11.5px]">
                    {!assigned ? (
                      <span className="text-fg-subtle">none</span>
                    ) : t.found ? (
                      <span className="flex items-center gap-1 text-success"><Check size={11} /> found</span>
                    ) : (
                      <span className="flex items-center gap-1 text-warning"><X size={11} /> not found</span>
                    )}
                    {(t.scale[0] !== 1 || t.scale[1] !== 1 || t.offset[0] !== 0 || t.offset[1] !== 0) && (
                      <span className="truncate font-mono text-[10.5px] text-fg-subtle tabular-nums">
                        ×{numText(t.scale[0])},{numText(t.scale[1])} +{numText(t.offset[0])},{numText(t.offset[1])}
                      </span>
                    )}
                  </div>
                  {t.guid && <div className="truncate font-mono text-[10.5px] text-fg-subtle select-text" title={clipTitle(t.guid)}>{clipText(t.guid, 40)}</div>}
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}
