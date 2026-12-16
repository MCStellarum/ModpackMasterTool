pub mod modlist;
pub mod jar;
pub mod index;

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct Modpack {
    pub root: PathBuf,          // the path user pointed at
    pub minecraft: PathBuf,     // the minecraft/game dir
    pub kubejs: Option<PathBuf>,
    pub config: Option<PathBuf>,
    pub ftbquests: Option<PathBuf>,
    pub mods_dir: Option<PathBuf>,
    pub modlist_html: Option<PathBuf>,
    pub probe_dirs: Vec<PathBuf>,
}

impl Modpack {
    pub fn discover(path: &Path) -> Result<Self> {
        let root = path.to_path_buf();
        let minecraft = resolve_minecraft_dir(path);
        let kubejs = existing(minecraft.join("kubejs"));
        let config = existing(minecraft.join("config"));
        let ftbquests = existing(minecraft.join("config/ftbquests/quests"))
            .or_else(|| existing(minecraft.join("config/ftbquests")));
        let mods_dir = existing(minecraft.join("mods"));
        let modlist_html = existing(root.join("modlist.html"))
            .or_else(|| existing(minecraft.join("modlist.html")));

        let mut probe_dirs = Vec::new();
        for cand in [
            minecraft.join("kubejs/probe"),
            minecraft.join("kubejs/.probe"),
            minecraft.join(".probe"),
            minecraft.join("probe"),
            minecraft.join("kubejs/config/probe"),
        ] {
            if cand.exists() { probe_dirs.push(cand); }
        }
        // Also check for probe dump files
        for cand in [
            minecraft.join("kubejs/probejs.json"),
            minecraft.join("kubejs/config/probejs.json"),
            minecraft.join("kubejs/assets/probejs/probejs.json"),
        ] {
            if cand.exists() { probe_dirs.push(cand); }
        }

        Ok(Self {
            root,
            minecraft,
            kubejs,
            config,
            ftbquests,
            mods_dir,
            modlist_html,
            probe_dirs,
        })
    }

    pub fn name(&self) -> String {
        // Try instance.cfg name=
        let cfg = self.root.join("instance.cfg");
        if let Ok(text) = std::fs::read_to_string(&cfg) {
            for line in text.lines() {
                if let Some(rest) = line.strip_prefix("name=") {
                    let n = rest.trim();
                    if !n.is_empty() { return n.to_string(); }
                }
            }
        }
        self.root.file_name().and_then(|s| s.to_str()).unwrap_or("modpack").to_string()
    }

    pub fn summary(&self) -> String {
        let mut lines = Vec::new();
        lines.push(format!("Name: {}", self.name()));
        lines.push(format!("Root: {}", self.root.display()));
        lines.push(format!("Minecraft: {}", self.minecraft.display()));
        lines.push(format!("KubeJS: {}", opt_path(&self.kubejs)));
        lines.push(format!("FTBQuests: {}", opt_path(&self.ftbquests)));
        lines.push(format!("Mods: {}", opt_path(&self.mods_dir)));
        lines.push(format!("Modlist HTML: {}", opt_path(&self.modlist_html)));
        lines.push(format!("ProbeJS data: {}", if self.probe_dirs.is_empty() { "not found".to_string() } else { format!("{} location(s)", self.probe_dirs.len()) }));
        lines.join("\n")
    }
}

fn resolve_minecraft_dir(path: &Path) -> PathBuf {
    // If path already looks like a minecraft dir
    if path.join("kubejs").exists() || path.join("config").exists() || path.join("mods").exists() {
        // Could be minecraft dir itself, or instance root that also has these (unlikely)
        // Prefer explicit minecraft subdir if present
        if path.join("minecraft").exists() && path.join("instance.cfg").exists() {
            return path.join("minecraft");
        }
        return path.to_path_buf();
    }
    // Prism/CurseForge instance layout: <instance>/minecraft
    let mc = path.join("minecraft");
    if mc.exists() { return mc; }
    // Some launchers use .minecraft
    let dotmc = path.join(".minecraft");
    if dotmc.exists() { return dotmc; }
    path.to_path_buf()
}

fn existing(p: PathBuf) -> Option<PathBuf> {
    if p.exists() { Some(p) } else { None }
}

fn opt_path(p: &Option<PathBuf>) -> String {
    p.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "(not found)".to_string())
}
