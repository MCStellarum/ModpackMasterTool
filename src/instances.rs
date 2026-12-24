use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SavedInstance {
    pub name: String,
    pub path: String,
    #[serde(default)]
    pub icon_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct InstanceLibrary {
    #[serde(default)]
    pub saved: Vec<SavedInstance>,
    #[serde(default)]
    pub folders: Vec<String>,
}

impl InstanceLibrary {
    pub fn load() -> Self {
        let Some(path) = config_file() else { return Self::default(); };
        let Ok(text) = std::fs::read_to_string(&path) else { return Self::default(); };
        serde_json::from_str(&text).unwrap_or_default()
    }

    pub fn save(&self) -> Result<()> {
        let Some(path) = config_file() else {
            anyhow::bail!("could not determine config directory");
        };
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("create config dir {}", parent.display()))?;
        }
        let text = serde_json::to_string_pretty(self)?;
        std::fs::write(&path, text).with_context(|| format!("write {}", path.display()))?;
        Ok(())
    }

    pub fn add_saved(&mut self, name: String, path: String) -> bool {
        let norm = normalize_path(&path);
        if let Some(existing) = self.saved.iter_mut().find(|s| normalize_path(&s.path) == norm) {
            existing.name = name;
            if existing.icon_path.is_none() {
                existing.icon_path = instance_icon_or_launcher(Path::new(&path)).map(|p| p.display().to_string());
            }
            return false;
        }
        self.saved.push(SavedInstance {
            name,
            icon_path: instance_icon_or_launcher(Path::new(&path)).map(|p| p.display().to_string()),
            path,
        });
        true
    }

    pub fn remove_saved(&mut self, path: &str) {
        let norm = normalize_path(path);
        self.saved.retain(|s| normalize_path(&s.path) != norm);
    }

    pub fn add_folder(&mut self, path: String) -> bool {
        let norm = normalize_path(&path);
        if self.folders.iter().any(|f| normalize_path(f) == norm) {
            return false;
        }
        self.folders.push(path);
        true
    }

    pub fn remove_folder(&mut self, path: &str) {
        let norm = normalize_path(path);
        self.folders.retain(|f| normalize_path(f) != norm);
    }
}

pub fn scan_folder(folder: &str) -> Vec<SavedInstance> {
    let root = PathBuf::from(folder);
    let Ok(entries) = std::fs::read_dir(&root) else { return Vec::new(); };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        if looks_like_instance(&path) {
            let name = instance_name(&path);
            out.push(SavedInstance {
                name,
                path: path.display().to_string(),
                icon_path: instance_icon_or_launcher(&path).map(|p| p.display().to_string()),
            });
        }
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.path.cmp(&b.path)));
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LauncherDefault {
    pub launcher: &'static str,
    pub path: String,
    pub exists: bool,
}

pub fn default_instance_folders() -> Vec<LauncherDefault> {
    let mut out = Vec::new();
    let mut seen: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut push = |launcher: &'static str, p: PathBuf| {
        let path = p.display().to_string();
        let key = normalize_path(&path);
        if seen.insert(key) {
            let exists = p.is_dir();
            out.push(LauncherDefault { launcher, path, exists });
        }
    };

    let home = std::env::var_os("HOME").map(PathBuf::from);
    let config_home = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| home.as_ref().map(|h| h.join(".config")));
    let data_home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| home.as_ref().map(|h| h.join(".local/share")));

    #[cfg(target_os = "linux")]
    {
        if let Some(h) = &home {
            // Prism Launcher (common on Arch/Linux)
            push("Prism Launcher", h.join(".local/share/PrismLauncher/instances"));
            push("Prism Launcher (Flatpak)", h.join(".var/app/org.prismlauncher.PrismLauncher/data/PrismLauncher/instances"));

            // MultiMC
            push("MultiMC", h.join(".local/share/multimc/instances"));
            push("MultiMC", h.join(".local/share/MultiMC/instances"));

            // Modrinth App (official / common names)
            push("Modrinth App", h.join(".local/share/ModrinthApp/profiles"));
            push("Modrinth App (legacy)", h.join(".config/com.modrinth.theseus/profiles"));
            push("Modrinth App (Flatpak)", h.join(".var/app/com.modrinth.ModrinthApp/config/com.modrinth.theseus/profiles"));
            push("Modrinth App (Flatpak)", h.join(".var/app/com.modrinth.ModrinthApp/data/ModrinthApp/profiles"));

            // CurseForge (Linux installs vary; include common locations)
            push("CurseForge", h.join("Documents/curseforge/minecraft/Instances"));
            push("CurseForge", h.join(".config/curseforge/minecraft/Instances"));
            push("CurseForge", h.join(".curseforge/minecraft/Instances"));
            push("CurseForge", h.join("curseforge/minecraft/Instances"));
            push("CurseForge (GFLauncher)", h.join(".local/share/gflauncher/Instances"));
        }
        if let Some(d) = &data_home {
            push("Prism Launcher", d.join("PrismLauncher/instances"));
            push("MultiMC", d.join("multimc/instances"));
            push("MultiMC", d.join("MultiMC/instances"));
            push("Modrinth App", d.join("ModrinthApp/profiles"));
        }
        if let Some(c) = &config_home {
            push("Modrinth App (legacy)", c.join("com.modrinth.theseus/profiles"));
        }
    }

    #[cfg(target_os = "macos")]
    {
        if let Some(h) = &home {
            push("Prism Launcher", h.join("Library/Application Support/PrismLauncher/instances"));
            push("MultiMC", h.join("Library/Application Support/MultiMC/instances"));
            push("Modrinth App", h.join("Library/Application Support/ModrinthApp/profiles"));
            push("Modrinth App (legacy)", h.join("Library/Application Support/com.modrinth.theseus/profiles"));
            push("CurseForge", h.join("Library/Application Support/curseforge/minecraft/Instances"));
            push("CurseForge", h.join("Documents/curseforge/minecraft/Instances"));
        }
    }

    #[cfg(target_os = "windows")]
    {
        let appdata = std::env::var_os("APPDATA").map(PathBuf::from);
        let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
        let userprofile = std::env::var_os("USERPROFILE").map(PathBuf::from);
        if let Some(roam) = &appdata {
            push("Prism Launcher", roam.join("PrismLauncher/instances"));
        }
        if let Some(local) = &local {
            push("MultiMC", local.join("MultiMC/instances"));
        }
        if let Some(up) = &userprofile {
            push("CurseForge", up.join("curseforge/minecraft/Instances"));
            push("Modrinth App", up.join("AppData/Roaming/ModrinthApp/profiles"));
            push("Modrinth App (legacy)", up.join("AppData/Roaming/com.modrinth.theseus/profiles"));
        }
    }

    out
}

pub fn looks_like_instance(dir: &Path) -> bool {
    dir.is_dir()
        && (dir.join("instance.cfg").exists()
            || dir.join("minecraft").exists()
            || dir.join(".minecraft").exists()
            || dir.join("mods").exists()
            || dir.join("config").exists()
            || dir.join("kubejs").exists())
}

pub fn instance_name(path: &Path) -> String {
    let cfg = path.join("instance.cfg");
    if let Ok(text) = std::fs::read_to_string(cfg) {
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("name=") {
                let n = rest.trim();
                if !n.is_empty() {
                    return n.to_string();
                }
            }
        }
    }
    path.file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("instance")
        .to_string()
}

pub fn instance_icon_path(path: &Path) -> Option<PathBuf> {
    // CurseForge: minecraftinstance.json can reference thumbnail/profile image paths
    let cf = path.join("minecraftinstance.json");
    if let Ok(text) = std::fs::read_to_string(&cf) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
            for key in ["profileImagePath", "thumbnailUrl", "iconPath"] {
                if let Some(s) = v.get(key).and_then(|x| x.as_str()) {
                    let s = s.trim();
                    if s.is_empty() { continue; }
                    let p = PathBuf::from(s);
                    let cand = if p.is_absolute() { p } else { path.join(s) };
                    if cand.is_file() { return Some(cand); }
                }
            }
        }
    }

    // Prism/MultiMC: instance.cfg iconKey + common icon files
    let cfg = path.join("instance.cfg");
    if let Ok(text) = std::fs::read_to_string(&cfg) {
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("iconKey=") {
                let key = rest.trim();
                if !key.is_empty() {
                    for ext in ["png", "jpg", "jpeg", "webp"] {
                        let cand = path.join(format!("{key}.{ext}"));
                        if cand.is_file() { return Some(cand); }
                        let cand = path.join(".minecraft").join(format!("{key}.{ext}"));
                        if cand.is_file() { return Some(cand); }
                    }
                    // Prism launcher icon theme cache (best-effort)
                    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
                        let prism_icons = home.join(".local/share/PrismLauncher/icons");
                        for ext in ["png", "jpg", "jpeg", "webp", "svg"] {
                            let cand = prism_icons.join(format!("{key}.{ext}"));
                            if cand.is_file() { return Some(cand); }
                        }
                    }
                }
            }
        }
    }

    for name in [
        "icon.png", "icon.jpg", "icon.jpeg", "icon.webp",
        "profile.png", "profile.jpg", "profileImage.png",
        "thumbnail.png", "thumbnail.jpg", "pack.png", "logo.png",
        "minecraft/icon.png", "minecraft/icon.jpg", ".minecraft/icon.png",
    ] {
        let cand = path.join(name);
        if cand.is_file() { return Some(cand); }
    }
    None
}

fn launcher_icon_for_path(path: &Path) -> Option<PathBuf> {
    let s = path.to_string_lossy().to_lowercase();
    let candidates: &[(&str, &[&str])] = &[
        ("prism", &["/usr/share/icons/hicolor/256x256/apps/org.prismlauncher.PrismLauncher.png", "/usr/share/icons/hicolor/128x128/apps/org.prismlauncher.PrismLauncher.png", "/usr/share/pixmaps/org.prismlauncher.PrismLauncher.png"]),
        ("modrinth", &["/usr/share/icons/hicolor/256x256@2/apps/modrinth-app.png", "/usr/share/icons/hicolor/128x128/apps/modrinth-app.png", "/usr/share/pixmaps/modrinth-app.png"]),
        ("curseforge", &["/usr/share/icons/hicolor/256x256/apps/curseforge.png", "/usr/share/icons/hicolor/128x128/apps/curseforge.png", "/usr/share/pixmaps/curseforge.png"]),
        ("multimc", &["/usr/share/icons/hicolor/256x256/apps/multimc.png", "/usr/share/icons/hicolor/scalable/apps/org.multimc.MultiMC.svg", "/usr/share/pixmaps/multimc.png"]),
        ("atlauncher", &["/usr/share/icons/hicolor/256x256/apps/atlauncher.png", "/usr/share/pixmaps/atlauncher.png"]),
    ];
    for (needle, paths) in candidates {
        if s.contains(needle) {
            for p in *paths {
                let pb = PathBuf::from(p);
                if pb.is_file() { return Some(pb); }
            }
        }
    }
    // generic fallback
    for p in ["/usr/share/icons/hicolor/256x256/apps/minecraft-launcher.png", "/usr/share/pixmaps/minecraft-launcher.png"] {
        let pb = PathBuf::from(p);
        if pb.is_file() { return Some(pb); }
    }
    None
}

pub fn instance_icon_or_launcher(path: &Path) -> Option<PathBuf> {
    instance_icon_path(path).or_else(|| launcher_icon_for_path(path))
}

fn config_file() -> Option<PathBuf> {
    config_dir().map(|p| p.join("instances.json"))
}

fn config_dir() -> Option<PathBuf> {
    let packbench = |base: PathBuf| base.join("PackBench");
    let legacy = |base: PathBuf| base.join("KubeQuest");
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .map(|base| {
                let p = packbench(base.clone());
                if p.exists() { p } else {
                    let old = legacy(base);
                    if old.exists() { old } else { p }
                }
            })
    }
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .map(|home| {
                let base = home.join("Library/Application Support");
                let p = packbench(base.clone());
                if p.exists() { p } else {
                    let old = legacy(base);
                    if old.exists() { old } else { p }
                }
            })
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .map(|p| p.join(".config"))
            })
            .map(|base| {
                let p = base.join("packbench");
                if p.exists() { p } else {
                    let old = base.join("kubequest");
                    if old.exists() { old } else { p }
                }
            })
    }
}

fn normalize_path(p: &str) -> String {
    let trimmed = p.trim().trim_end_matches(['/', '\\']);
    #[cfg(target_os = "windows")]
    {
        trimmed.to_lowercase()
    }
    #[cfg(not(target_os = "windows"))]
    {
        trimmed.to_string()
    }
}

pub fn config_location_label() -> String {
    config_file()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "(unknown config location)".to_string())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppState {
    #[serde(default)]
    pub last_modpack_path: String,
    #[serde(default = "default_true")]
    pub resume_last_project: bool,
    /// Mod scan cache DB location. Empty = default local SQLite file.
    /// Supports a filesystem path (SQLite). Reserved for future external DB URLs.
    #[serde(default)]
    pub mod_db_path: String,
    /// Persisted UI panel/resize sizes (keyed by UI element id).
    #[serde(default)]
    pub ui_panel_sizes: std::collections::BTreeMap<String, f32>,
    #[serde(default = "default_true")]
    pub remember_last_tab: bool,
    #[serde(default = "default_dashboard_tab")]
    pub last_tab: String,
    /// KubeJS file tree expand/collapse state: None=default behavior, Some(true)=all expanded, Some(false)=all collapsed
    #[serde(default)]
    pub kube_tree_expanded: Option<bool>,
    /// Configs file tree expand/collapse state: None=default behavior, Some(true)=all expanded, Some(false)=all collapsed
    #[serde(default)]
    pub config_tree_expanded: Option<bool>,
    /// Left nav sidebar expanded (show labels)
    #[serde(default)]
    pub sidebar_expanded: bool,
    /// Expand sidebar on hover over the collapsed strip
    #[serde(default = "default_true")]
    pub sidebar_hover_popout: bool,
    /// Dashboard instances panel layout: true = grid/cards, false = rows
    #[serde(default = "default_true")]
    pub dashboard_instances_grid: bool,
    /// External editor command for "Open in editor..." ({path} placeholder optional)
    #[serde(default)]
    pub external_editor_command: String,
    /// Rebindable editor keybinds (stored as "Ctrl+S" style strings)
    #[serde(default)]
    pub keybinds: EditorKeybinds,
}

fn default_true() -> bool { true }
fn default_dashboard_tab() -> String { "dashboard".to_string() }

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct EditorKeybinds {
    pub save: String,
    pub find: String,
    pub replace: String,
    pub undo: String,
    pub redo: String,
    pub toggle_comment: String,
    pub indent: String,
    pub outdent: String,
    pub move_line_up: String,
    pub move_line_down: String,
    pub duplicate_line_down: String,
    pub duplicate_line_up: String,
    pub delete_line: String,
    pub select_line: String,
    pub insert_line_below: String,
    pub insert_line_above: String,
    pub go_to_line: String,
    pub focus_file_filter: String,
    pub format: String,
    pub close_tab: String,
}

impl Default for EditorKeybinds {
    fn default() -> Self {
        Self {
            save: "Ctrl+S".into(),
            find: "Ctrl+F".into(),
            replace: "Ctrl+H".into(),
            undo: "Ctrl+Z".into(),
            redo: "Ctrl+Y|Ctrl+Shift+Z".into(),
            toggle_comment: "Ctrl+/".into(),
            indent: "Tab".into(),
            outdent: "Shift+Tab".into(),
            move_line_up: "Alt+Up".into(),
            move_line_down: "Alt+Down".into(),
            duplicate_line_down: "Shift+Alt+Down".into(),
            duplicate_line_up: "Shift+Alt+Up".into(),
            delete_line: "Ctrl+Shift+K".into(),
            select_line: "Ctrl+L".into(),
            insert_line_below: "Ctrl+Enter".into(),
            insert_line_above: "Ctrl+Shift+Enter".into(),
            go_to_line: "Ctrl+G".into(),
            focus_file_filter: "Ctrl+P".into(),
            format: "Shift+Alt+F".into(),
            close_tab: "Ctrl+W".into(),
        }
    }
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            last_modpack_path: String::new(),
            resume_last_project: true,
            mod_db_path: String::new(),
            ui_panel_sizes: std::collections::BTreeMap::new(),
            remember_last_tab: true,
            last_tab: "dashboard".to_string(),
            kube_tree_expanded: Some(false),
            config_tree_expanded: Some(false),
            sidebar_expanded: false,
            sidebar_hover_popout: true,
            dashboard_instances_grid: true,
            external_editor_command: String::new(),
            keybinds: EditorKeybinds::default(),
        }
    }
}

impl AppState {
    pub fn load() -> Self {
        let Some(path) = state_file() else { return Self::default(); };
        let Ok(text) = std::fs::read_to_string(&path) else { return Self::default(); };
        serde_json::from_str(&text).unwrap_or_default()
    }

    pub fn save(&self) -> Result<()> {
        let Some(path) = state_file() else { anyhow::bail!("could not determine config directory"); };
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("create config dir {}", parent.display()))?;
        }
        let text = serde_json::to_string_pretty(self)?;
        std::fs::write(&path, text).with_context(|| format!("write {}", path.display()))?;
        Ok(())
    }
}

fn state_file() -> Option<PathBuf> {
    config_dir().map(|p| p.join("app_state.json"))
}

pub fn state_location_label() -> String {
    state_file().map(|p| p.display().to_string()).unwrap_or_else(|| "(unknown state location)".to_string())
}

