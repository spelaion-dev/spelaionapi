// The system's own request to close a window (Alt+F4, the taskbar's Close) on Windows, for the app's
// windows of the smoke test. It does not go through the page, which may no longer answer. The windows
// are not shown (`offscreen.mjs`), and `taskkill` never reaches one that is not. After SpelaionSSH's
// (`7ba9d3ca`).
import { execFileSync } from "node:child_process";

/** Posts WM_CLOSE to the windows of Tauri's that the process `SMOKE_PID` has, and says how many. */
const ASK = `
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class SmokeClose {
  delegate bool Each(IntPtr window, IntPtr extra);
  [DllImport("user32.dll")] static extern bool EnumWindows(Each each, IntPtr extra);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr window, StringBuilder name, int size);
  [DllImport("user32.dll")] static extern bool PostMessage(IntPtr window, uint message, IntPtr w, IntPtr l);
  public static int Ask(uint process) {
    int asked = 0;
    EnumWindows((window, extra) => {
      uint owner;
      GetWindowThreadProcessId(window, out owner);
      if (owner != process) return true;
      var name = new StringBuilder(300);
      GetClassName(window, name, name.Capacity);
      if (name.ToString() == "Tauri Window" && PostMessage(window, 0x0010, IntPtr.Zero, IntPtr.Zero)) asked++;
      return true;
    }, IntPtr.Zero);
    return asked;
  }
}
'@
[SmokeClose]::Ask([uint32]$env:SMOKE_PID)
`;

/** Asks every window of the app `pid` to close, as the system does. */
export function askToClose(pid) {
  const said = execFileSync("powershell", ["-NoProfile", "-NonInteractive", "-EncodedCommand", Buffer.from(ASK, "utf16le").toString("base64")], {
    encoding: "utf8",
    stdio: ["ignore", "pipe", "pipe"],
    timeout: 60_000,
    windowsHide: true,
    env: { ...process.env, SMOKE_PID: String(pid) },
  });
  if (!(Number(said) > 0)) throw new Error(`the app has no window to ask to close: ${said.trim()}`);
}
