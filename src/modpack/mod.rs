pub mod modlist;
pub mod jar;
pub mod index;
pub mod db;
pub mod jar_scan;
pub mod icon_resolver;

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
    pub asset_roots: Vec<PathBuf>,
    pub minecraft_version: Option<String>,
    pub loader_name: Option<String>,
    pub loader_version: Option<String>,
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

        let mut asset_roots = Vec::new();
        for cand in [
            minecraft.join("kubejs/assets"),
            minecraft.join("kubegroovy/assets"),
            minecraft.join("config/ftbquests/assets"),
            minecraft.join("resourcepacks"), // may contain folders with assets/
        ] {
            if cand.exists() { asset_roots.push(cand); }
        }
        // also include resourcepack subfolders that look like assets roots
        let rp = minecraft.join("resourcepacks");
        if rp.is_dir() {
            if let Ok(entries) = std::fs::read_dir(&rp) {
                for e in entries.flatten() {
                    let p = e.path();
                    if p.is_dir() && p.join("assets").is_dir() {
                        asset_roots.push(p.join("assets"));
                    }
                }
            }
        }

        let (minecraft_version, loader_name, loader_version) = detect_loader_info(&root, &minecraft);

        Ok(Self {
            root,
            minecraft,
            kubejs,
            config,
            ftbquests,
            mods_dir,
            modlist_html,
            probe_dirs,
            asset_roots,
            minecraft_version,
            loader_name,
            loader_version,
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
        if let Some(mc) = &self.minecraft_version {
            let loader = match (&self.loader_name, &self.loader_version) {
                (Some(n), Some(v)) => format!("{} {}", n, v),
                (Some(n), None) => n.clone(),
                (None, Some(v)) => v.clone(),
                (None, None) => "Unknown loader".to_string(),
            };
            lines.push(format!("Minecraft: {}  |  Loader: {}", mc, loader));
        } else if self.loader_name.is_some() || self.loader_version.is_some() {
            let loader = match (&self.loader_name, &self.loader_version) {
                (Some(n), Some(v)) => format!("{} {}", n, v),
                (Some(n), None) => n.clone(),
                (None, Some(v)) => v.clone(),
                (None, None) => "Unknown".to_string(),
            };
            lines.push(format!("Loader: {}", loader));
        }
        lines.push(format!("Root: {}", self.root.display()));
        lines.push(format!("Minecraft dir: {}", self.minecraft.display()));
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

fn detect_loader_info(root: &Path, minecraft: &Path) -> (Option<String>, Option<String>, Option<String>) {
    let mut mc_version: Option<String> = None;
    let mut loader_name: Option<String> = None;
    let mut loader_version: Option<String> = None;

    // CurseForge: minecraftinstance.json
    for cand in [root.join("minecraftinstance.json"), minecraft.join("minecraftinstance.json")] {
        if let Ok(text) = std::fs::read_to_string(&cand) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
                if let Some(base) = v.get("baseModLoader") {
                    if mc_version.is_none() {
                        mc_version = base.get("minecraftVersion").and_then(|x| x.as_str()).map(|s| s.to_string());
                    }
                    let name = base.get("name").and_then(|x| x.as_str()).unwrap_or("");
                    let fname = base.get("filename").and_then(|x| x.as_str()).unwrap_or("");
                    let src = if !name.is_empty() { name } else { fname };
                    let lower = src.to_lowercase();
                    if loader_name.is_none() {
                        loader_name = if lower.contains("neoforge") { Some("NeoForge".into()) }
                            else if lower.contains("fabric") { Some("Fabric".into()) }
                            else if lower.contains("quilt") { Some("Quilt".into()) }
                            else if lower.contains("forge") { Some("Forge".into()) }
                            else { None };
                    }
                    // parse version from name like forge-47.4.32 or neoforge-21...
                    if loader_version.is_none() {
                        let parts: Vec<&str> = src.rsplitn(2, '-').collect();
                        if parts.len() == 2 {
                            let ver = parts[0].trim();
                            if ver.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) {
                                loader_version = Some(ver.to_string());
                            }
                        }
                    }
                }
                if mc_version.is_none() {
                    mc_version = v.get("gameVersion").and_then(|x| x.as_str()).map(|s| s.to_string());
                }
            }
        }
    }

    // Prism/MultiMC: mmc-pack.json
    for cand in [root.join("mmc-pack.json"), minecraft.join("mmc-pack.json"), minecraft.parent().unwrap_or(root).join("mmc-pack.json")] {
        if let Ok(text) = std::fs::read_to_string(&cand) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
                if let Some(comps) = v.get("components").and_then(|x| x.as_array()) {
                    for c in comps {
                        let uid = c.get("uid").and_then(|x| x.as_str()).unwrap_or("").to_lowercase();
                        let ver = c.get("version").and_then(|x| x.as_str()).map(|s| s.to_string());
                        if uid.contains("net.minecraft") && mc_version.is_none() {
                            mc_version = ver.clone();
                        } else if uid.contains("net.minecraftforge") {
                            loader_name.get_or_insert("Forge".into());
                            if loader_version.is_none() { loader_version = ver.clone(); }
                        } else if uid.contains("net.neoforged") {
                            loader_name.get_or_insert("NeoForge".into());
                            if loader_version.is_none() { loader_version = ver.clone(); }
                        } else if uid.contains("net.fabricmc.fabric-loader") {
                            loader_name.get_or_insert("Fabric".into());
                            if loader_version.is_none() { loader_version = ver.clone(); }
                        } else if uid.contains("org.quiltmc.quilt-loader") {
                            loader_name.get_or_insert("Quilt".into());
                            if loader_version.is_none() { loader_version = ver.clone(); }
                        }
                    }
                }
            }
        }
    }

    // Modrinth: modrinth.index.json
    for cand in [root.join("modrinth.index.json"), minecraft.join("modrinth.index.json")] {
        if let Ok(text) = std::fs::read_to_string(&cand) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
                if let Some(deps) = v.get("dependencies").and_then(|x| x.as_object()) {
                    if mc_version.is_none() { mc_version = deps.get("minecraft").and_then(|x| x.as_str()).map(|s| s.to_string()); }
                    if loader_version.is_none() {
                        if let Some(v) = deps.get("forge").and_then(|x| x.as_str()) { loader_name = Some("Forge".into()); loader_version = Some(v.to_string()); }
                        else if let Some(v) = deps.get("neoforge").and_then(|x| x.as_str()) { loader_name = Some("NeoForge".into()); loader_version = Some(v.to_string()); }
                        else if let Some(v) = deps.get("fabric-loader").and_then(|x| x.as_str()) { loader_name = Some("Fabric".into()); loader_version = Some(v.to_string()); }
                        else if let Some(v) = deps.get("quilt-loader").and_then(|x| x.as_str()) { loader_name = Some("Quilt".into()); loader_version = Some(v.to_string()); }
                    }
                }
            }
        }
    }

    // Packwiz: pack.toml (very light parse)
    for cand in [root.join("pack.toml"), minecraft.join("pack.toml")] {
        if let Ok(text) = std::fs::read_to_string(&cand) {
            for line in text.lines() {
                let l = line.trim();
                if l.starts_with("minecraft") && l.contains('=') && mc_version.is_none() {
                    mc_version = l.split('=').nth(1).map(|s| s.trim().trim_matches('"').to_string());
                }
                if l.starts_with("forge") && l.contains('=') && loader_version.is_none() {
                    loader_name = Some("Forge".into());
                    loader_version = l.split('=').nth(1).map(|s| s.trim().trim_matches('"').to_string());
                }
                if l.starts_with("neoforge") && l.contains('=') && loader_version.is_none() {
                    loader_name = Some("NeoForge".into());
                    loader_version = l.split('=').nth(1).map(|s| s.trim().trim_matches('"').to_string());
                }
                if l.starts_with("fabric") && l.contains('=') && loader_version.is_none() {
                    loader_name = Some("Fabric".into());
                    loader_version = l.split('=').nth(1).map(|s| s.trim().trim_matches('"').to_string());
                }
            }
        }
    }

    (mc_version, loader_name, loader_version)
}
