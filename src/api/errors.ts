// Copied from Iconarium and adapted to the frozen `AppError` shape of src/api/types.ts.
import type { AppError } from "./types";

type Kind = AppError["kind"];
const KINDS: readonly string[] = ["no_catalog", "not_found", "invalid", "stale", "denied", "unavailable", "unsupported", "io", "error"];

/** Error thrown by every Backend method; satisfies the contract's `AppError` shape. */
export class BackendFault extends Error implements AppError {
  readonly kind: Kind;
  constructor(kind: string, message: string) {
    super(message);
    this.name = "BackendFault";
    this.kind = (KINDS.includes(kind) ? kind : "error") as Kind;
  }
}

/** Normalize whatever a command rejected with (AppError object, JSON string, Error, unknown). */
export function normalizeError(e: unknown): BackendFault {
  if (e instanceof BackendFault) return e;
  if (typeof e === "string") {
    const trimmed = e.trim();
    if (trimmed.startsWith("{")) {
      try {
        return normalizeError(JSON.parse(trimmed));
      } catch {
        /* fall through */
      }
    }
    return new BackendFault("error", e || "Unknown error");
  }
  if (e && typeof e === "object") {
    const o = e as Record<string, unknown>;
    const message =
      typeof o.message === "string" ? o.message : typeof o.error === "string" ? o.error : typeof o.msg === "string" ? o.msg : safeStringify(o);
    const kind = typeof o.kind === "string" ? o.kind : typeof o.code === "string" ? o.code : "error";
    return new BackendFault(kind, message);
  }
  return new BackendFault("error", String(e ?? "Unknown error"));
}

function safeStringify(o: unknown): string {
  try {
    return JSON.stringify(o);
  } catch {
    return "Unknown error";
  }
}

/** User-facing message for an error. */
export function errorMessage(e: unknown): string {
  return normalizeError(e).message;
}

export function isKind(e: unknown, kind: Kind): boolean {
  return normalizeError(e).kind === kind;
}
