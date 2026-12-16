# Changelog

All notable changes to Freefall are documented in this file.

## [0.7.0]

### Added
- X11 RandR multi-display selection (`--list-displays`, `--monitors` / `--display` for `primary`, connector name, index, or `all`), expanded-bar display selector, and unified RandR geometry across capture, ink, pointer mapping, and focus checks.
- X11 fail-closed input guards: rejects out-of-frame coordinates, inter-monitor gaps, and input directed at the Freefall bar (`WM_CLASS = freefall-bar`), and ends the session while releasing held inputs if the RandR display layout changes.
- X11 click-through floating reply captions and safety notices on a chosen display, with a draggable logo handle and **Replies** controls for display, placement, text size, and auto-hide.
- Opt-in X11 bar pinning (**Settings → General → Keep on top** on window managers advertising `_NET_WM_STATE_ABOVE`) and cross-platform **Save bar defaults** to persist current monitor selection, Mic, Wake, and Overlay into `config.toml`.

## [0.6.0]

### Added
- Native Umbriel Wayland compositor support: peercred-verified `UMBRIEL_SOCKET` detection, `umbriel outputs --json` monitor discovery with `--monitors` support (`focused`, `all`, or output selector), `freefall-wayland` virtual pointer/keyboard input, `grim` capture, `wlr-layer-shell` click-through ink overlay, `umbriel focused-window --json` inspection, and workspace/`show_desktop` hotkeys.
- Noctalia desktop shell launcher support (`noctalia msg panel-open launcher`) for `spotlight` hotkeys on Wayland, plus `UMBRIEL_SOCKET`, `umbriel`, and `noctalia` diagnostics in `--probe`.

## [0.5.0]

### Added
- Parent-directed planner: typed goals route through a tool-using planner that issues acknowledged directives to Skydive, collects progress reports, and holds the operator during corrections and human decisions.
- Dedicated planner session pane, text input by default in planner sessions, and live review-timing changes from the bar, Chrome, or the terminal.

### Fixed
- Wake-word microphone status and samples are now delivered in order on Linux, so recovery resets no longer race stale samples from a disconnected device.

## [0.4.2]

### Fixed
- Fixed Linux release packaging metadata validation on Ubuntu 22.04 (`desktop-file-validate` and `appstreamcli`).
- Fixed Windows single-instance named-pipe reacquisition race and Unix runtime-dir test gating.
- Pinned Linux CI to `ubuntu-24.04` and removed broken preinstalled Microsoft APT sources.

## [0.4.1]

### Added
- Automatic AUR `freefall-bin` publishing on release with namcap-aligned `PKGBUILD`.

### Fixed
- Fixed Windows clippy/compilation after multi-monitor and raw-RGB merges (`encode_rgba` cfg gate, `prefs.monitors` preview option, and WASAPI capture stream lints).
- Fixed Linux formatting and unit tests for bar width, wake-word device fallback cancellation, and `codex app-server` `ETXTBSY` spawn retries.

## [0.4.0]

### Added
- Native cross-platform OAuth sign-in and in-bar Account status/sign-in flow.
- Cross-platform single-instance guard, desktop system tray integration, and remembered floating bar window position.
- Audio device pickers for microphone and speaker, plus cross-platform audio hot-plug and stream recovery.
- Interactive `computer.confirm` approval prompts in `--bar`, `--interactive`, and `--ui`.
- Floating bar upgrades: transient session-scoped context drawer, live overlay visibility toggle, real-time mic level meter, and in-bar Diagnostics (Doctor) tab with copyable session log.
- Windows upgrades: WASAPI loopback for `--system-audio` with `MicPriority` VAD, multi-monitor selection (`--monitors all` and virtual-desktop input), DXGI/GDI cursor-composited capture, persistent layered overlay, and static CRT / Inno Setup installer / Scoop & WinGet manifests.
- Native RTC raw RGB frame transport fast-path with static-frame caching.
- Android `@ff` pinch-to-zoom gestures via Shizuku.

## [0.3.1]

### Added
- Standalone on-device Android app (`android/`, `io.github.colonelpanic8.freefall`) with native Android WebRTC H.264/Opus streaming, ChatGPT device-code login, Shizuku `UserService` and Portal screen control, and a two-window Skydive overlay (click-through ink, callout cards, tap/swipe feedback, and draggable floating HUD pill with long-press Controls page).
- Self-hosted F-Droid repository publishing (`https://colonelpanic8.github.io/freefall/fdroid/repo`) and signed `freefall.apk` GitHub release artifacts.

## [0.3.0]

### Added
- XDG `config.toml` support, auto-saving desktop bar Settings menu, Niri support, X11 click-through ink overlay, and opt-in Linux system audio capture.
