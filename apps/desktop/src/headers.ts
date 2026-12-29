// The names of the headers that a request usually has and what each usually says, to complete them
// while they are written. The ones that the body sets (`Content-Length`, `Transfer-Encoding`) are
// not here: the core refuses them.

const TYPES = ["application/json", "application/xml", "text/plain", "text/html", "text/csv", "application/x-www-form-urlencoded", "application/octet-stream", "application/problem+json", "application/pdf", "image/png", "image/jpeg"] as const;

/** By its name, as it is usually written. */
const HEADERS: Readonly<Record<string, readonly string[]>> = {
  Accept: ["*/*", ...TYPES, "text/event-stream", "image/*"],
  "Accept-Charset": ["utf-8"],
  "Accept-Encoding": ["gzip", "br", "zstd", "deflate", "identity", "gzip, br"],
  "Accept-Language": ["en", "en-US", "es", "es-ES", "fr", "de", "*"],
  "Access-Control-Request-Headers": ["content-type", "authorization"],
  "Access-Control-Request-Method": ["GET", "POST", "PUT", "PATCH", "DELETE"],
  Authorization: ["Basic ", "Bearer "],
  "Cache-Control": ["no-cache", "no-store", "max-age=0", "only-if-cached"],
  Connection: ["close", "keep-alive"],
  "Content-Disposition": ["attachment", "inline", 'attachment; filename="file"'],
  "Content-Encoding": ["gzip", "br", "zstd", "deflate"],
  "Content-Language": ["en", "es"],
  "Content-Location": [],
  "Content-Type": [...TYPES, "application/json; charset=utf-8", "application/merge-patch+json", "application/json-patch+json", "application/x-ndjson", "application/graphql"],
  Cookie: [],
  Date: [],
  DNT: ["1"],
  Expect: ["100-continue"],
  Forwarded: [],
  From: [],
  Host: [],
  "Idempotency-Key": [],
  "If-Match": ["*"],
  "If-Modified-Since": [],
  "If-None-Match": ["*"],
  "If-Range": [],
  "If-Unmodified-Since": [],
  "Last-Event-ID": [],
  Origin: [],
  Pragma: ["no-cache"],
  Prefer: ["return=minimal", "return=representation", "respond-async"],
  Priority: [],
  "Proxy-Authorization": [],
  Range: ["bytes=0-"],
  Referer: [],
  "Sec-Fetch-Mode": ["cors", "navigate", "no-cors", "same-origin"],
  TE: ["trailers"],
  traceparent: [],
  tracestate: [],
  "Upgrade-Insecure-Requests": ["1"],
  "User-Agent": [],
  Via: [],
  "X-API-Key": [],
  "X-Correlation-ID": [],
  "X-CSRF-Token": [],
  "X-Forwarded-For": [],
  "X-Forwarded-Host": [],
  "X-Forwarded-Proto": ["https", "http"],
  "X-HTTP-Method-Override": ["PUT", "PATCH", "DELETE"],
  "X-Request-ID": [],
  "X-Requested-With": ["XMLHttpRequest"],
};

export const HEADER_NAMES: readonly string[] = Object.keys(HEADERS);

const VALUES = new Map(Object.entries(HEADERS).map(([name, values]) => [name.toLowerCase(), values]));

/** What the header `name` usually says; nothing when it is not known, or says something else each time. */
export function valuesOf(name: string): readonly string[] {
  return VALUES.get(name.trim().toLowerCase()) ?? [];
}

/** What a part of a form says it is. */
export const CONTENT_TYPES: readonly string[] = TYPES;
