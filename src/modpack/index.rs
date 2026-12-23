use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;
use regex::Regex;

use super::jar::JarModInfo;
use super::modlist::ModEntry;

#[derive(Debug, Clone, Default)]
pub struct ModIndex {
    pub mods: Vec<ModRecord>,
    pub by_mod_id: BTreeMap<String, usize>,
    /// namespace/modid -> item ids
    pub items_by_mod: BTreeMap<String, BTreeSet<String>>,
    /// item_id -> display name (from lang where available)
    pub item_names: BTreeMap<String, String>,
    /// item_id -> asset/texture source paths
    pub item_assets: BTreeMap<String, Vec<PathBuf>>,
    /// namespaces seen in scripts/assets
    pub namespaces_seen: BTreeSet<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModRecord {
    pub mod_id: String,          // best key (jar modid or slug or normalized name)
    pub name: String,
    pub version: Option<String>,
    pub versions: Vec<String>,
    pub author: Option<String>,
    pub url: Option<String>,
    pub jar_path: Option<PathBuf>,
    pub icon_path: Option<String>,
    pub source: ModSource,
    pub item_count: usize,
    pub block_count: usize,
    pub fluid_count: usize,
    pub texture_count: usize,
    pub script_ref_count: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ModSource {
    #[default]
    Unknown,
    Jar,
    Modlist,
    Both,
}

impl ModIndex {
    pub fn rebuild_from_current(&mut self) {
        self.by_mod_id.clear();
        // ensure records for namespaces
        let namespaces: Vec<String> = self.items_by_mod.keys().cloned().collect();
        for ns in namespaces {
            if !self.by_mod_id.contains_key(&ns.to_lowercase()) && !self.mods.iter().any(|m| m.mod_id.eq_ignore_ascii_case(&ns)) {
                self.mods.push(ModRecord { mod_id: ns.clone(), name: ns.clone(), source: ModSource::Unknown, ..Default::default() });
            }
        }
        self.refresh_counts();
        self.mods.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.mod_id.cmp(&b.mod_id)));
        self.rebuild_map();
    }
    pub fn build(
        mod_entries: &[ModEntry],
        jar_mods: &[JarModInfo],
        kubejs_root: Option<&Path>,
    ) -> Self {
        let mut idx = ModIndex::default();

        // Seed from jars (best mod_id source)
        for j in jar_mods {
            let mod_id = j.mod_id.clone()
                .or_else(|| j.name.as_ref().map(|n| slugify(n)))
                .unwrap_or_else(|| slugify(j.jar_path.file_stem().and_then(|s| s.to_str()).unwrap_or("unknown")));
            let rec = ModRecord {
                mod_id: mod_id.clone(),
                name: j.name.clone().unwrap_or_else(|| mod_id.clone()),
                version: j.version.clone(),
                versions: j.version.clone().into_iter().collect(),
                author: None,
                url: None,
                jar_path: Some(j.jar_path.clone()),
                icon_path: j.icon_path.clone(),
                source: ModSource::Jar,
                item_count: 0,
                block_count: 0,
                fluid_count: 0,
                texture_count: 0,
                script_ref_count: 0,
            };
            idx.insert_or_merge(rec);
        }

        // Merge modlist entries (names/urls/authors/slugs)
        for m in mod_entries {
            let key = m.slug.clone().unwrap_or_else(|| slugify(&m.name));
            let rec = ModRecord {
                mod_id: key.clone(),
                name: m.name.clone(),
                version: None,
                versions: Vec::new(),
                author: m.author.clone(),
                url: m.url.clone(),
                jar_path: None,
                icon_path: None,
                source: ModSource::Modlist,
                item_count: 0,
                block_count: 0,
                fluid_count: 0,
                texture_count: 0,
                script_ref_count: 0,
            };
            idx.insert_or_merge(rec);
        }

        // Scan kubejs for item ids / assets / names
        if let Some(root) = kubejs_root {
            idx.scan_kubejs(root);
        }

        // Ensure a mod record exists for namespaces seen
        let namespaces: Vec<String> = idx.namespaces_seen.iter().cloned().collect();
        for ns in namespaces {
            if !idx.by_mod_id.contains_key(&ns) {
                let count = idx.items_by_mod.get(&ns).map(|s| s.len()).unwrap_or(0);
                let rec = ModRecord {
                    mod_id: ns.clone(),
                    name: ns.clone(),
                    source: ModSource::Unknown,
                    item_count: count,
                    ..Default::default()
                };
                idx.insert_or_merge(rec);
            }
        }

        // Update counts
        idx.refresh_counts();

        // Sort mods by name
        idx.mods.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.mod_id.cmp(&b.mod_id)));
        idx.rebuild_map();

        idx
    }

    fn insert_or_merge(&mut self, rec: ModRecord) {
        let key = rec.mod_id.to_lowercase();
        if let Some(&i) = self.by_mod_id.get(&key) {
            let existing = &mut self.mods[i];
            // merge
            if existing.name == existing.mod_id && rec.name != rec.mod_id { existing.name = rec.name.clone(); }
            if existing.version.is_none() { existing.version = rec.version.clone(); }
            if existing.author.is_none() { existing.author = rec.author.clone(); }
            if existing.url.is_none() { existing.url = rec.url.clone(); }
            if existing.jar_path.is_none() { existing.jar_path = rec.jar_path.clone(); }
            if existing.icon_path.is_none() { existing.icon_path = rec.icon_path.clone(); }
            for v in &rec.versions {
                if !existing.versions.iter().any(|x| x.eq_ignore_ascii_case(v)) { existing.versions.push(v.clone()); }
            }
            if let Some(v) = &rec.version {
                if !existing.versions.iter().any(|x| x.eq_ignore_ascii_case(v)) { existing.versions.push(v.clone()); }
            }
            existing.source = match (&existing.source, &rec.source) {
                (ModSource::Jar, ModSource::Modlist) | (ModSource::Modlist, ModSource::Jar) => ModSource::Both,
                (ModSource::Unknown, s) => s.clone(),
                (s, ModSource::Unknown) => s.clone(),
                (s, _) => s.clone(),
            };
        } else {
            let mut rec = rec;
            if rec.versions.is_empty() {
                if let Some(v) = &rec.version { rec.versions.push(v.clone()); }
            }
            let i = self.mods.len();
            self.by_mod_id.insert(key, i);
            self.mods.push(rec);
        }
    }

    fn rebuild_map(&mut self) {
        self.by_mod_id.clear();
        for (i, m) in self.mods.iter().enumerate() {
            self.by_mod_id.insert(m.mod_id.to_lowercase(), i);
        }
    }

    fn refresh_counts(&mut self) {
        // clone to avoid borrow issues
        let items_by_mod = self.items_by_mod.clone();
        let script_counts = self.script_ref_counts();
        // we need to rebuild map for lookup
        let mut map: BTreeMap<String, usize> = BTreeMap::new();
        for (i, m) in self.mods.iter().enumerate() { map.insert(m.mod_id.to_lowercase(), i); }
        for (ns, items) in &items_by_mod {
            if let Some(&i) = map.get(&ns.to_lowercase()) {
                self.mods[i].item_count = items.iter().filter(|id| classify_asset_kind(id) == "item").count();
                self.mods[i].block_count = items.iter().filter(|id| classify_asset_kind(id) == "block").count();
                self.mods[i].fluid_count = items.iter().filter(|id| classify_asset_kind(id) == "fluid").count();
                self.mods[i].texture_count = items.iter().filter_map(|id| self.item_assets.get(id)).map(|v| v.len()).sum();
            }
        }
        for (ns, c) in script_counts {
            if let Some(&i) = map.get(&ns.to_lowercase()) {
                self.mods[i].script_ref_count = c;
            }
        }
    }

    fn script_ref_counts(&self) -> BTreeMap<String, usize> {
        // item_count doubles as script ref indicator; keep separate if we tracked refs, but use items_by_mod size
        let mut out = BTreeMap::new();
        for (ns, items) in &self.items_by_mod {
            out.insert(ns.clone(), items.len());
        }
        out
    }

    fn scan_kubejs(&mut self, root: &Path) {
        let id_re = Regex::new(r#"\b([a-z0-9_.-]+):([a-z0-9_./-]+)\b"#).unwrap();
        // scan scripts for item ids
        for entry in WalkDir::new(root).into_iter().filter_map(|e| e.ok()) {
            let p = entry.path();
            if !p.is_file() { continue; }
            let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
            let rel = p.strip_prefix(root).unwrap_or(p).to_string_lossy().replace('\\', "/");

            if matches!(ext.as_str(), "js" | "ts") {
                if let Ok(text) = std::fs::read_to_string(p) {
                    for cap in id_re.captures_iter(&text) {
                        let ns = cap.get(1).unwrap().as_str().to_string();
                        let path = cap.get(2).unwrap().as_str().to_string();
                        // filter out obvious non-ids (like http:, https: are unlikely here)
                        if ns == "http" || ns == "https" || ns == "file" { continue; }
                        if ns.len() > 40 || path.is_empty() { continue; }
                        let full = format!("{}:{}", ns, path);
                        self.namespaces_seen.insert(ns.clone());
                        self.items_by_mod.entry(ns).or_default().insert(full);
                    }
                }
            }

            // lang files for names
            if ext == "json" && rel.contains("lang/") && rel.ends_with("en_us.json") {
                if let Ok(text) = std::fs::read_to_string(p) {
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
                        if let Some(obj) = v.as_object() {
                            for (k, val) in obj {
                                if let Some(name) = val.as_str() {
                                    if let Some(item_id) = lang_key_to_id(k) {
                                        self.item_names.insert(item_id.clone(), name.to_string());
                                        let ns = item_id.split(':').next().unwrap_or("").to_string();
                                        if !ns.is_empty() {
                                            self.namespaces_seen.insert(ns.clone());
                                            self.items_by_mod.entry(ns).or_default().insert(item_id);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // textures/assets: kubejs/assets/<ns>/textures/(item|block|items|blocks)/**.png
            if ext == "png" && rel.starts_with("assets/") {
                let parts: Vec<&str> = rel.split('/').collect();
                if parts.len() >= 5 && parts[2] == "textures" {
                    let ns = parts[1].to_string();
                    self.namespaces_seen.insert(ns.clone());
                    let kind = parts[3];
                    if matches!(kind, "item" | "block" | "items" | "blocks") {
                        let rel_name = parts[4..].join("/").trim_end_matches(".png").to_string();
                        if !rel_name.is_empty() {
                            let item_id = format!("{}:{}", ns, rel_name);
                            self.items_by_mod.entry(ns).or_default().insert(item_id.clone());
                            self.item_assets.entry(item_id).or_default().push(p.to_path_buf());
                        }
                    }
                }
            }

            // model jsons: assets/<ns>/models/(item|block)/**.json (nested-aware)
            if ext == "json" && rel.starts_with("assets/") && rel.contains("/models/") {
                let parts: Vec<&str> = rel.split('/').collect();
                if parts.len() >= 5 && parts[2] == "models" && (parts[3] == "item" || parts[3] == "block") {
                    let ns = parts[1].to_string();
                    let rel_name = parts[4..].join("/").trim_end_matches(".json").to_string();
                    if !rel_name.is_empty() {
                        let item_id = format!("{}:{}", ns, rel_name);
                        self.namespaces_seen.insert(ns.clone());
                        self.items_by_mod.entry(ns).or_default().insert(item_id);
                    }
                }
            }
        }
    }

    pub fn mods_filtered(&self, filter: &str) -> Vec<&ModRecord> {
        let f = filter.to_lowercase();
        self.mods.iter().filter(|m| {
            if f.is_empty() { return true; }
            let hay = format!("{} {} {} {}", m.name, m.mod_id, m.author.as_deref().unwrap_or(""), m.url.as_deref().unwrap_or("")).to_lowercase();
            hay.contains(&f)
        }).collect()
    }

    pub fn mods_sorted(&self, filter: &str, sort: ModSort, desc: bool) -> Vec<&ModRecord> {
        let mut v = self.mods_filtered(filter);
        v.sort_by(|a, b| {
            let ord = match sort {
                ModSort::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.mod_id.cmp(&b.mod_id)),
                ModSort::Id => a.mod_id.to_lowercase().cmp(&b.mod_id.to_lowercase()),
                ModSort::Source => format!("{:?}", a.source).cmp(&format!("{:?}", b.source)).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())),
                ModSort::Items => a.item_count.cmp(&b.item_count).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())),
                ModSort::Blocks => a.block_count.cmp(&b.block_count).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())),
                ModSort::Fluids => a.fluid_count.cmp(&b.fluid_count).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())),
                ModSort::Textures => a.texture_count.cmp(&b.texture_count).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())),
                ModSort::Version => a.version.clone().unwrap_or_default().cmp(&b.version.clone().unwrap_or_default()).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())),
            };
            if desc { ord.reverse() } else { ord }
        });
        v
    }


    pub fn items_for_mod(&self, mod_id: &str) -> Vec<String> {
        let mut v: Vec<String> = self.items_by_mod.get(mod_id)
            .map(|s| s.iter().cloned().collect())
            .unwrap_or_default();
        v.sort();
        v
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModSort {
    Name,
    Id,
    Source,
    Items,
    Blocks,
    Fluids,
    Textures,
    Version,
}

impl ModSort {
    pub fn label(&self) -> &'static str {
        match self {
            ModSort::Name => "Name",
            ModSort::Id => "Mod ID",
            ModSort::Source => "Source",
            ModSort::Items => "Items",
            ModSort::Blocks => "Blocks",
            ModSort::Fluids => "Fluids",
            ModSort::Textures => "Textures",
            ModSort::Version => "Version",
        }
    }
}

fn slugify(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        let c = c.to_ascii_lowercase();
        if c.is_ascii_alphanumeric() { out.push(c); }
        else if c == '-' || c == '_' || c == ' ' || c == '.' { if !out.ends_with('_') { out.push('_'); } }
    }
    out.trim_matches('_').to_string()
}

pub fn classify_asset_kind(id: &str) -> &'static str {
    let s = id.to_lowercase();
    if s.contains("fluid") || (s.ends_with("_bucket") && s.contains("molten")) { return "fluid"; }
    // heuristic: if it came from block texture/model it may be block; name fallback
    if s.contains("block/") { return "block"; }
    "item"
}


fn lang_key_to_id(key: &str) -> Option<String> {
    // Accept item.<ns>.<id>, block.<ns>.<id>, and <ns>.item.<id>/<ns>.block.<id> (Rechiseled).
    // Ignore obvious tooltip/reference/poem subkeys.
    let lower = key.to_lowercase();
    let noise = [".tooltip", ".desc", ".description", ".lore", ".poem", ".subtitle", ".hint", ".guide", ".patchouli", ".jei", ".rei", ".emi", ".info", ".note", ".reference"];
    if noise.iter().any(|m| lower.contains(m)) { return None; }
    if ["_tooltip","_desc","_description","_lore","_poem"].iter().any(|m| lower.ends_with(m)) { return None; }

    let parts: Vec<&str> = key.split('.').collect();
    if parts.len() < 3 { return None; }
    let (ns, name_parts) = match parts[0] {
        "item" | "block" => (parts[1], &parts[2..]),
        _ if parts.len() >= 3 && (parts[1] == "item" || parts[1] == "block") => (parts[0], &parts[2..]),
        _ => return None,
    };
    if ns.is_empty() || name_parts.is_empty() { return None; }
    let name = name_parts.join("_");
    if name.is_empty() { return None; }
    Some(format!("{}:{}", ns, name))
}
