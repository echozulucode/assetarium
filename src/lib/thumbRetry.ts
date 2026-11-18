// A thumbnail that failed (the pool dropped it, or the backend answered 503 with `Retry-After: 1`)
// is requested once more after this delay (WP-65 L2). An <img> cannot read the response headers,
// so the delay is the `Retry-After` the protocol and the bridge send.
export const THUMB_RETRY_MS = 1000;

/** The URL of the second attempt: a distinct URL so the browser does not reuse the failure. Data
 *  and blob URLs (the mock) are never retried. */
export function retryUrl(url: string): string | null {
  if (url.startsWith("data:") || url.startsWith("blob:")) return null;
  return `${url}${url.includes("?") ? "&" : "?"}retry=1`;
}
