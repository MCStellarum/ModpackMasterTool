# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Rebindable editor keybinds in Settings (defaults and reset) plus additional editor shortcuts (move/duplicate/delete line, select line, insert line above/below, format, close tab).
- JEI-style Items browser search/grid with namespace/name/ID filtering, scale control, virtualized rows, and an item details popup (copy name/ID/namespace/texture paths/KubeJS string).

### Changed

- Items grid layout uses even row sizing and width-filling columns for readable labels; texture selection prefers front-facing/final-stage variants.

### Fixed

- Removed invalid KubeJS checker warning for `event.*` usage inside valid event callbacks.
- Improved editor diagnostic markers with clearer error/warning line highlighting.

## [0.1.0-alpha.2] - 2026-12-21

### Added

- KubeJS file browser as a folder tree (including `kubejs/data`) with line numbers in the code editor.
- Shoot (`^...`) template expansion in the KubeJS editor (recipes/events/datapack helpers) and a Shoots panel for quick insert.
- Startup script type dropdown when creating new startup scripts; new server scripts start with a `ServerEvents.recipes` wrapper.
- `kubejs/data` datapack JSON creation/open support from the KubeJS tab.
- Logs tab for instance logs/crash reports with filter, file tree list, open/copy path actions, auto-refresh, and syntax-colored log viewer.
- Log selection helpers: copy selection/visible log and search selected or detected error line online.
- ProbeJS dump ID lookup in the editor (`>` trigger) using `kubejs/probe/generated/globals.d.ts` (items/blocks/fluids), merged with mod-index results.
- Drag-and-drop KubeJS recipe builder palette with per-recipe-type fields (shaped, shapeless, cooking variants, stonecutting, smithing, remove/replace operations, custom JS).
- Syntax-highlighted KubeJS code editor with a basic checker for bracket/string/wrapper issues.
- Undo/redo history for KubeJS script and builder edits, with configurable undo depth and action-log retention.
- Script-to-builder parsing so existing recipe scripts populate visual blocks (unsupported/modded calls fall back to editable custom JS blocks).
- Mods browser sorting options (name, ID, source, items, blocks, fluids, textures, version) and a mod details popup with Items/Blocks/Fluids/Textures views.
- Global SQLite mod scan cache (jar fingerprint) with manual "Scan jars now" and per-mod "Force rescan" actions; cached scans enrich item/block/texture data across modpacks.

### Changed

- KubeJS workflow is code-editor-first; the visual KubeJS builder was removed.
- Dashboard content scrolls vertically for smaller windows.
- Make dashboard instance panels resizable and wider; add per-page "View" toggles to show/hide major UI panels.
- Move KubeJS checker/history controls into the top editor toolbar and keep the editor as the main pane.

### Fixed

- Fix default Modrinth App profile folder detection on Linux, Windows, and macOS, including Flatpak and XDG data-home locations; keep legacy `com.modrinth.theseus` paths as fallback.
- Add Linux CurseForge default instance path under `~/Documents/curseforge/minecraft/Instances` (user-home based, not hardcoded).

## [0.1.0-alpha.1] - 2026-12-20

### Added

- `launch-linux.sh` for Linux/Arch: checks for `cargo`, warns on missing common GUI libraries, builds the release binary when needed, and runs it.
- Instance library on the Dashboard: save named instances, bind folders to scan for instances, and add detected default folders for CurseForge, Prism/MultiMC, and Modrinth.
- App state persistence in `~/.config/packbench/app_state.json` (legacy `~/.config/kubequest/` is also read if present), including the last opened modpack path and a "Resume last project on launch" option.
- Quest map view for chapter quests with `0,0` at the center, positive/negative coordinates, pan/zoom, dependency lines, and click-to-select nodes.
- Chapter image rendering in the quest map for FTBQuests `images[]` entries (quest art), resolved from modpack asset roots.
- Quest icon rendering on map nodes. Icons resolve from asset roots first, then from textures extracted from mod jars into `~/.config/packbench/icon_cache/` (legacy `~/.config/kubequest/icon_cache/` supported) in the background.
- Visual quest editor controls for common quest, task, and reward fields. Raw SNBT/JSON editing is behind a "Show code panel" toggle and is off by default.
- Status bar loading indicators for modpack loading and background icon extraction progress.
- Visual reward table editor for FTBQuests loot table files (`reward_table` / `reward_tables`), including table fields and loot entry management.
- "Open file location" actions for KubeJS scripts, quest/reward-table files, and pack tool config files.
- GitHub issue forms (bug report and suggestion) and issue labels for triage.
- Reporter-type selection (Human / Agent on behalf of a human) on issue forms, with guidance for agent-submitted reports.
- GitHub Actions release workflow for Linux and Windows alpha builds (AppImage, Linux tarball, Windows exe/zip).

### Changed

- Rename the app/project to **PackBench** (package, binary, window title, launcher, and docs); keep legacy `kubequest` config and icon-cache paths readable.
- FTBQuests loading/saving supports `.snbt`, `.json`, and `.json5` files, plus `lang` files in SNBT/JSON forms.
- Load reward tables from both `reward_table/` and `reward_tables/`.
- Quest sidebar groups quests under their chapter and selects the first chapter when a modpack is loaded.
- Auto-layout places chapter quests on a grid centered around `0,0`.
- Linux release builds enable eframe/winit `x11` and `wayland` features.
- Refresh README with project documentation.

### Removed

- Remove the old tracked `KubeQuest.exe` binary from the repository.

[Unreleased]: https://github.com/MCStellarum/PackBench/compare/v0.1.0-alpha.2...HEAD
[0.1.0-alpha.2]: https://github.com/MCStellarum/PackBench/compare/v0.1.0-alpha.1...v0.1.0-alpha.2
[0.1.0-alpha.1]: https://github.com/MCStellarum/PackBench/releases/tag/v0.1.0-alpha.1
