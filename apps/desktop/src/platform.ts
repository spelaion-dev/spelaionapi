// The system the window runs on, as its own user agent says: the title bar follows it.

export type Platform = "windows" | "macos" | "linux";

export function platformOf(userAgent: string): Platform {
  if (/Mac OS X|Macintosh/.test(userAgent)) return "macos";
  return /Windows/.test(userAgent) ? "windows" : "linux";
}
