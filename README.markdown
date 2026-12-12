<p align="center">
  <img src="assets/logo.png" width="96" alt="RustDock logo">
</p>

<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="res/logo/wordmark-dark-312.png">
    <img src="res/logo/wordmark-312.png" width="260" alt="RustDock">
  </picture>
</h1>

<p align="center">
  A small, native dock for Windows. Light on resources, simple by design, fully offline — no skins, no widgets, no telemetry.
</p>

<p align="center">
  <img src="assets/hero.png" width="800" alt="The RustDock dock with its icons, one of them hovered, and the folder stack it opens">
  <br>
  <sub><i>The dock (with its optional frame switched on) and a folder stack, rendered from the interface code with placeholder icons. Your own programs show their real Windows icons.</i></sub>
</p>

<p align="center">
  <a href="#highlights">Highlights</a> ·
  <a href="#principles">Principles</a> ·
  <a href="#screenshots">Screenshots</a> ·
  <a href="#quick-start">Quick start</a> ·
  <a href="#why-these-choices">Why these choices</a> ·
  <a href="#repository">Repository</a>
</p>

## What it does

RustDock puts your launchers on the edge of a monitor: programs, files, folders, Windows tools and shell objects like the Recycle Bin. Click an icon to open it. Click a folder to see its contents as a grid, with one more click to open the real folder in Explorer.

It stays out of your way. By default the dock rests behind your windows and rises when the pointer reaches the screen edge, without taking the keyboard focus from the app you are typing in. When nothing is happening, it does nothing: no polling, no permanent timers, no background wakeups.

> **Status.** RustDock is at version 0.1.0. It has been developed and tested on Windows 10 with several monitors at mixed scaling. Windows 11 is supported but has not been tested yet.

## Principles

- **Small and native** : one Rust executable (with the two Visual C++ runtime DLLs it ships with) and no installer. No framework to install, no service, no shell replacement: it is a normal window that behaves like one, on every monitor and at every DPI.
- **Quiet when idle** : built on events, not polling. At rest it uses effectively no CPU and about 8 MB of private memory, and opening and closing folder stacks 200 times in a row does not make it grow.
- **Simple, with the knobs that matter** : placement, icon size, spacing, labels and how the dock shows up. That is the whole customisation story: there is no skin engine to learn, only one look in a light or dark variant.
- **Private and offline** : no network code at all: no telemetry, no account, no update check. Its settings are one JSON file that you can read, edit and back up.
- **Open source** : the whole code is here, with nothing hidden in a binary blob, and the scope is kept deliberately small.

**Left out on purpose:** animations, skins, user-made themes, plugins, widgets, system monitors, task switching and running-app indicators, live thumbnails, multiple docks, cloud sync, accounts and background updaters.

## Highlights

- **Launch anything** : programs (with arguments, a start folder and an optional "run as administrator"), files, folders, Windows tools such as Task Manager, and shell objects like the Recycle Bin or your Desktop, Documents and Downloads folders.
- **Folder stacks** : a folder opens as a grid popup of real icons and names. Big folders stay instant: a 5,000-file folder opens in about 0.1 s, with a "+N more" tile that opens it in Explorer.
- **Real icons, or yours** : Windows icons are extracted once and cached; custom icons can be PNG or ICO. The Recycle Bin can show a different icon when it is empty and when it is full, and offers "Empty Recycle Bin…" in its menu.
- **Stays out of the way** : three behaviors: *raise on hover* (the default), *auto-hide* and *always on top*. A fullscreen app or game on the dock's monitor makes it step aside.
- **Any monitor, any edge** : choose the monitor, the edge, the alignment, offsets and margins. Per-monitor DPI is handled, and if the monitor goes away the dock moves to the primary one and comes back when it returns.
- **Basic customisation, applied live** : icon size, spacing, separators, hover labels, an optional frame behind the icons, folder stack size and name lines. The settings window and the frame follow your Windows light or dark theme, or stay light or dark if you choose.
- **Tray icon and startup** : a notification-area icon opens the settings or quits; a "Start with Windows" switch registers the dock for sign-in.
- **A configuration you own** : one JSON file, export and import from the settings window, and a damaged file is set aside instead of crashing the dock.

## Screenshots

<p align="center">
  <img src="assets/settings-dock.png" width="600" alt="The Dock page of the settings window: placement, appearance, behavior and folder stacks">
  <br>
  <sub><i>Settings, Dock page: placement, appearance, behavior and folder stacks.</i></sub>
</p>

<br>

<p align="center">
  <img src="assets/settings-items.png" width="700" alt="The Items page of the settings window in the light theme, showing a Recycle Bin with one icon for empty and one for full">
  <br>
  <sub><i>Settings, Items page, in the light theme: the launchers in dock order, and a Recycle Bin with one icon when it is empty and another when it is full.</i></sub>
</p>

<br>

<p align="center">
  <img src="assets/menu.png" width="260" alt="The right-click menu of a dock icon: item settings, change icon, dock settings, quit">
  <br>
  <sub><i>The right-click menu of an icon.</i></sub>
</p>

<sub>The screenshots are rendered offscreen from the interface code by `tools/ui-snapshot`, so the icons in them are placeholders.</sub>

## Quick start

RustDock needs Windows 10 or 11 (64-bit). To build it you need the stable [Rust toolchain](https://rustup.rs) (MSVC) and the Visual Studio Build Tools with the C++ workload.

```powershell
git clone https://github.com/ArenKae/RustDock.git
cd RustDock
cargo build --release
target\release\rustdock.exe
```

The dock appears on your primary monitor. With [`just`](https://github.com/casey/just) installed, `just release` does the same build and `just package` also writes a ready-to-share `dist/RustDock-<version>-x64.zip` with its SHA-256 and the Visual C++ runtime DLLs.

### First steps

1. **Right-click an icon** for its menu (item settings, change icon, dock settings), or **the space around the icons** for *Dock settings*.
2. In the settings, the **Items** page adds, edits, reorders and removes launchers.
3. Switch on **Start with Windows** (Dock page, Behavior card) to have the dock at every sign-in.
4. **Quit RustDock** is at the bottom of every right-click menu and in the tray icon's menu.

### Where things are kept

| What | Where |
| --- | --- |
| Settings | `%LOCALAPPDATA%\RustDock\config.json` |
| Logs | `%LOCALAPPDATA%\RustDock\logs\` |
| Start with Windows | a sign-in task named `RustDock` in Task Scheduler, for your account only |

Command line: `--config <path>` uses another config file, `--monitor <index>` shows the dock on that monitor for this run only, and `--list-monitors` prints the monitors and their indexes.

To uninstall, switch off *Start with Windows*, quit the dock, then delete its folder and `%LOCALAPPDATA%\RustDock`.

## Why these choices

| Choice | Why |
| --- | --- |
| **Rust, with `unsafe` in one place** | The risky part of a dock is talking to Windows. All of it lives under `src/platform/windows`, and the compiler refuses `unsafe` anywhere else. |
| **Slint on its CPU renderer** | In the project's own benchmark, the Direct3D renderer held about 230 MB of private memory and the CPU renderer about 4 MB, with no visual advantage for the GPU one. A dock without animations has no use for it. |
| **Events instead of polling** | Windows messages and one-shot timers only. The screen-edge trigger follows real mouse input on its own thread: no global mouse hook, no timer that keeps ticking. |
| **Plain Win32 window ordering** | The dock is raised and lowered with ordinary z-order calls and never takes focus. No Explorer or desktop internals are touched, and it registers itself again when Explorer restarts. |
| **One JSON file** | Readable, easy to back up and to move to another PC. No database and no registry settings; *Start with Windows* is a Task Scheduler task. |
| **One look instead of skins** | A skin engine is a large amount of code to carry and keep fast. One clean look, in a light or dark variant that follows Windows unless you fix it in the settings, keeps the dock small. |
| **Folder stacks listed on open** | A stack reads its folder when you open it, shows the first entries and drops everything when it closes. Nothing watches your disk in the background. |

## Repository

```text
src/        the application: events, visibility state machine, configuration, launching
            src/platform/windows holds every call into Win32, COM and the Shell
ui/         the Slint interface: dock, folder stack, menus, settings
res/        program icon, logos, Windows manifest
tools/      check, packaging and benchmark scripts, and the UI snapshot renderer
```

`tools\check.ps1` runs the format check, clippy with warnings denied and the tests, and the same checks run in CI. `just --list` shows the day-to-day recipes.

## Credits

Built with [Slint](https://slint.dev) and the [`windows`](https://github.com/microsoft/windows-rs) crate. The interface icons are [Phosphor Icons](https://phosphoricons.com) (MIT).
