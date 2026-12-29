# What the app promises to take

| | Windows | Linux |
|---|---|---|
| Until the window can be used | 1.5 s | 1.5 s |
| Memory with one window | 150 MB | 375 MB |
| An installer | 20 MB | 20 MB |

MB are millions of bytes. macOS has the limits of Windows, and nobody has measured it: a Mac that
is only a runner has no screen of its own, and its numbers would say nothing of a real one.

## What it takes

Version 0.1.0, on 2026-12-29:

| | The Windows computer | A Windows runner | A Linux runner |
|---|---|---|---|
| Until the window can be used | 0.58 s (0.54 to 0.60) | 0.53 s (0.52 to 0.56) | 0.49 s (0.46 to 0.52) |
| The first start of all | 0.75 s | 6.63 s | 1.48 s |
| Memory with one window | 81 MB (81 to 82) | 75 MB (73 to 77) | 341 MB (339 to 346) |
| An installer | 12.6 MB | 12.5 MB | 17.4 MB, both the `.deb` and the `.rpm` |

- The Windows computer has Windows 11, a Ryzen 9 5900X and WebView2 159. It was from 4 to 8 % busy.
  Its window was outside the screen, so as not to take the focus of who used it: the app is the
  same but for that.
- The runners are GitHub's, `windows-latest` and `ubuntu-22.04`, with four processors. The Linux
  one draws on a virtual screen and without a graphics card. Nobody has measured a Linux computer
  with a screen.
- The first start is not held to the limit. It is the one after installing: the web engine is read
  from the disk and makes its profile, and on a new Windows that took more than six seconds.

## Linux's memory

The limit was 150 MB, as on Windows, and it is not met. It is 375 MB since 2026-12-29, for what
was measured that day on the same runner:

| | Memory |
|---|---|
| The app as it is released | 341 MB |
| The same app with an empty page | 263 MB |
| The app without the web engine's DMA-BUF renderer | 246 MB |
| The app without its compositing | 250 MB |

The web engine of Linux, WebKitGTK, takes more than 150 MB before the page has anything in it, so
no change to the page can meet that limit. What is the app's own is about 78 MB. The new limit
leaves a tenth over what was measured: it is there to notice when the app grows.

The last two rows are the app started with `WEBKIT_DISABLE_DMABUF_RENDERER` and
`WEBKIT_DISABLE_COMPOSITING_MODE`. The app does not set them: they change how everything is drawn,
and on a computer with a graphics card they may save nothing or make it slower. That has to be
measured on one first, and the limit goes down if it is worth it.

## How it is measured

`apps/desktop/scripts/budgets.mjs` does it, over the app as it is released:

```sh
cd apps/desktop
npx tauri build
node scripts/budgets.mjs launch ../../target/release/spelaionapi-desktop
node scripts/budgets.mjs installers ../../target/release/bundle
```

- **Until the window can be used**: from when the program is started until its page has drawn and
  says so (`page_ready`). It is started six times over a personal folder of its own, and the middle
  one of the last five is what counts.
- **Memory with one window**: three seconds after each of those starts, the app and the processes
  of its web engine, with no request open. On Windows it is the private working set, which is what
  the Task Manager shows; on Linux the proportional set size, where what several processes share is
  counted once.
- **An installer**: its size. An AppImage has no limit, since it carries the web engine.

The `Performance` workflow does both on a Windows and a Linux runner: by hand, from any branch, and on a
pull request that changes how it is measured.

It ends with an error when a limit is not met, and also when the computer was more than 15 % busy
with other things: a time taken then is not the app's. It has the same limits as this page, and a
test compares them. To change one, change both, and say here why.
