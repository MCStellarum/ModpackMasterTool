# Changelog

## 2026-12-16

### Added
- `launch-linux.sh` for Linux/Arch: checks for `cargo`, warns on missing common GUI libraries, builds the release binary when needed, and runs it.
- Instance library on the Dashboard: save named instances, bind folders to scan for instances, and add detected default folders for CurseForge, Prism/MultiMC, and Modrinth.
- App state persistence in `~/.config/packbench/app_state.json` (legacy `~/.config/kubequest/` is also read if present), including the last opened modpack path and a "Resume last project on launch" option.
- Quest map view for chapter quests with `0,0` at the center, positive/negative coordinates, pan/zoom, dependency lines, and click-to-select nodes.
- Chapter image rendering in the quest map for FTBQuests `images[]` entries (quest art), resolved from modpack asset roots.
- Quest icon rendering on map nodes. Icons resolve from asset roots first, then from textures extracted from mod jars into `~/.config/packbench/icon_cache/` (legacy `~/.config/kubequest/icon_cache/` supported) in the background.
- Visual quest editor controls for common quest, task, and reward fields. Raw SNBT/JSON editing is behind a "Show code panel" toggle and is off by default.
- Status bar loading indicators for modpack loading and background icon extraction progress.

### Changed
- FTBQuests loading/saving supports `.snbt`, `.json`, and `.json5` files, plus `lang` files in SNBT/JSON forms.
- Quest sidebar groups quests under their chapter and selects the first chapter when a modpack is loaded.
- Auto-layout places chapter quests on a grid centered around `0,0`.
- Linux release builds enable eframe/winit `x11` and `wayland` features.

### Notes
- Icon textures that do not match a standard asset path may show a short fallback label on the map until/if a matching texture is found.
- GUI behavior was not interactively smoke-tested in this session; `cargo build --release` completed on Arch Linux.
