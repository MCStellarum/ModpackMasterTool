use anyhow::{Context, Result};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use zip::ZipArchive;

use super::db::{global_icon_cache_dir, CachedJarScan};

pub fn scan_jar_contents(jar_path: &Path, mod_id_hint: &str) -> Result<CachedJarScan> {
    let file = std::fs::File::open(jar_path).with_context(|| format!("open {}", jar_path.display()))?;
    let mut archive = ZipArchive::new(file).with_context(|| format!("read jar {}", jar_path.display()))?;
    let mut out = CachedJarScan::default();
    out.mod_id = mod_id_hint.to_string();

    let cache_root = global_icon_cache_dir().unwrap_or_else(|| std::env::temp_dir().join("packbench-icon-cache"));
    let jar_ns = sanitize(mod_id_hint);
    let jar_cache = cache_root.join(&jar_ns);
    let _ = std::fs::create_dir_all(&jar_cache);

    // First pass: lang
    let mut lang_names: BTreeMap<String, String> = BTreeMap::new();
    for i in 0..archive.len() {
        let mut entry = match archive.by_index(i) { Ok(e) => e, Err(_) => continue };
        let name = entry.name().replace('\\', "/");
        if !(name.starts_with("assets/") && name.ends_with("/lang/en_us.json")) { continue; }
        let mut buf = String::new();
        if entry.read_to_string(&mut buf).is_err() { continue; }
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&buf) {
            if let Some(obj) = v.as_object() {
                for (k,val) in obj {
                    let Some(display) = val.as_str() else { continue; };
                    if let Some(id) = lang_key_to_id(k) {
                        lang_names.insert(id, display.to_string());
                    }
                }
            }
        }
    }
    out.item_names = lang_names.clone();

    // Second pass: textures/models
    let mut ids = std::collections::BTreeSet::new();
    for i in 0..archive.len() {
        let mut entry = match archive.by_index(i) { Ok(e) => e, Err(_) => continue };
        let name = entry.name().replace('\\', "/");
        if !name.starts_with("assets/") { continue; }
        let parts: Vec<&str> = name.split('/').collect();
        if parts.len() < 4 { continue; }
        let ns = parts[1].to_string();
        if parts.len() >= 5 && parts[2] == "textures" && (parts[3] == "item" || parts[3] == "block") && name.ends_with(".png") {
            let base = parts.last().unwrap_or(&"").trim_end_matches(".png");
            if base.is_empty() { continue; }
            let id = format!("{}:{}", ns, base);
            ids.insert(id.clone());

            // extract texture to cache for UI
            let rel = format!("{}/{}.png", ns, base);
            let out_path = jar_cache.join(&rel);
            if let Some(parent) = out_path.parent() { let _ = std::fs::create_dir_all(parent); }
            if !out_path.exists() {
                let mut bytes = Vec::new();
                if entry.read_to_end(&mut bytes).is_ok() {
                    let _ = std::fs::write(&out_path, bytes);
                }
            }
            if out_path.exists() {
                out.item_assets.entry(id).or_default().push(out_path);
            }
        } else if parts.len() >= 5 && parts[2] == "models" && parts[3] == "item" && name.ends_with(".json") {
            let base = parts.last().unwrap_or(&"").trim_end_matches(".json");
            if !base.is_empty() {
                ids.insert(format!("{}:{}", ns, base));
            }
        } else if parts.len() >= 5 && parts[2] == "models" && parts[3] == "block" && name.ends_with(".json") {
            let base = parts.last().unwrap_or(&"").trim_end_matches(".json");
            if !base.is_empty() {
                ids.insert(format!("{}:{}", ns, base));
            }
        }
    }

    // include ids from lang keys too
    for k in out.item_names.keys() { ids.insert(k.clone()); }
    out.item_ids = ids.into_iter().collect();

    Ok(out)
}

fn sanitize(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' { out.push(c); }
        else { out.push('_'); }
    }
    if out.is_empty() { "_".into() } else { out }
}

fn lang_key_to_id(key: &str) -> Option<String> {
    let parts: Vec<&str> = key.split('.').collect();
    if parts.len() >= 3 {
        let kind = parts[0];
        if kind == "item" || kind == "block" {
            let ns = parts[1];
            let name = parts[2..].join("_");
            if !ns.is_empty() && !name.is_empty() {
                return Some(format!("{}:{}", ns, name));
            }
        }
    }
    None
}
