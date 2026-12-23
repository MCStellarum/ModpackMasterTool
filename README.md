# PackBench

Desktop workbench for Minecraft modpack creation and editing — one place for scripts, quests, mods, assets, and pack tools.

## What it does

- **Modpack discovery**: loads a modpack from a Prism/CurseForge-style instance or a Minecraft folder (`kubejs`, `config`, `mods`, FTBQuests, resourcepacks/assets).
- **KubeJS workspace**: browse scripts/assets, filter by kind, create server/startup/client scripts from templates, edit and save scripts, and build basic recipe/remove blocks with the visual builder.
- **FTBQuests workspace**: browse quest files (chapters, chapter groups, data, reward tables, lang), view chapter quest maps, edit quest/chapter fields, tasks, rewards, and reward tables, then save back to disk.
- **Reward table editor**: manage loot table files from `reward_tables/` (and `reward_table/`) with fields for title/icon/loot size and editable loot entries (item/xp/command/loot table references).
- **Mods and items**: scan jars and `modlist.html`, build a merged mod index, and browse item IDs/namespaces collected from KubeJS/assets/lang data.
- **Pack tools**: quick editors for BisectHosting `bhmenu` config, Simple Discord Rich Presence config, and FancyMenu files.
- **File access**: “Open file location” actions for the selected KubeJS script, quest/reward-table file, and pack tool config files (Explorer on Windows, Finder reveal on macOS, default file manager on Linux).
- **Instance library**: save modpack paths, scan common launcher folders, and optionally resume the last opened project.

## Build and run

Requires Rust/Cargo.

```bash
cargo run --release
```

Open a specific modpack on launch:

```bash
cargo run --release -- --modpack /path/to/instance
```

### Linux

```bash
./launch-linux.sh
```

The launcher checks for Cargo, warns if common GUI runtime libs are missing, rebuilds the release binary when sources change, then starts the app.

Useful launcher options:

```bash
./launch-linux.sh --rebuild
./launch-linux.sh --build-only
```

## CLI mode

CLI flags print modpack information without opening the GUI:

```bash
cargo run --release -- --modpack /path/to/instance --scan
cargo run --release -- --modpack /path/to/instance --list-scripts
cargo run --release -- --modpack /path/to/instance --list-quests
cargo run --release -- --modpack /path/to/instance --list-mods
```

## Project layout

```text
src/
  main.rs            CLI entry point and GUI launch
  app.rs             GUI state and screens
  instances.rs       Saved instances and app state
  kubejs/            KubeJS file model and scanner
  modpack/           Modpack discovery, modlist/jar/index logic
  quests/            FTBQuests model, loader/saver, lang handling
  util/snbt.rs       SNBT parser/writer used for quest files
```

## Local data

PackBench stores local config/state in the platform config directory:

- Linux: `~/.config/packbench/` (`instances.json`, `app_state.json`, icon cache)
- macOS: `~/Library/Application Support/PackBench/`
- Windows: `%APPDATA%\PackBench\`

## Notes

- Quest edits are applied in memory and written when **Save file to disk** is used.
- The raw SNBT/JSON editor is available for fields not covered by the visual editor.
- SNBT/JSON/JSON5 quest files are supported; JSON5 files are saved as JSON.
- Icon extraction is best-effort and depends on available assets/jars.
