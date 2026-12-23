use anyhow::{Context, Result};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Read;
use std::path::{Path, PathBuf};
use zip::ZipArchive;

use super::db::{global_icon_cache_dir, CachedJarScan};
use super::icon_resolver::{
    is_probably_lang_noise_key, model_ref_to_zip_path, pick_texture_from_model_json,
    sanitize_path_component, store_object_png, texture_ref_to_zip_path, textures_map, write_compat_png,
};

/// Scans a mod jar for item/block ids, display names, and icon textures.
///
/// v1 improvements:
/// - nested asset paths (`models/item/**/*.json`, `models/block/**/*.json`, textures in item/block/items/blocks)
/// - preserves relative id path (not basename-only)
/// - parses model textures (layer0 preferred, common keys, #refs resolved in same model)
/// - bounded same-jar parent follow for texture resolution (depth <= 4, cycle guard)
/// - accepts lang keys: `item.<ns>.<id>`, `block.<ns>.<id>`, `<ns>.item.<id>`, `<ns>.block.<id>` (Rechiseled)
/// - ignores obvious tooltip/reference/poem subkeys
/// - includes ids from models/lang/textures
/// - stores extracted PNG bytes in global content-addressed object cache and keeps compat copy
pub fn scan_jar_contents(jar_path: &Path, mod_id_hint: &str) -> Result<CachedJarScan> {
    let file = std::fs::File::open(jar_path).with_context(|| format!("open {}", jar_path.display()))?;
    let mut archive = ZipArchive::new(file).with_context(|| format!("read jar {}", jar_path.display()))?;

    let mut out = CachedJarScan::default();
    out.mod_id = mod_id_hint.to_string();

    let cache_root = global_icon_cache_dir().unwrap_or_else(|| std::env::temp_dir().join("packbench-icon-cache"));
    let jar_ns = sanitize_path_component(mod_id_hint);
    let compat_root = cache_root.join("compat").join(&jar_ns);

    // Index archive entries we care about.
    let mut lang_entries: Vec<String> = Vec::new();
    let mut model_entries: Vec<ModelEntry> = Vec::new(); // item/block models
    let mut texture_entries: BTreeMap<String, TextureEntry> = BTreeMap::new(); // zip path -> entry

    for i in 0..archive.len() {
        let entry = match archive.by_index(i) {
            Ok(e) => e,
            Err(_) => continue,
        };
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().replace('\\', "/");
        if !name.starts_with("assets/") {
            continue;
        }
        let lower = name.to_ascii_lowercase();
        if lower.ends_with("/lang/en_us.json") || lower.ends_with("/lang/en_us.lang") {
            lang_entries.push(name.clone());
            continue;
        }

        // models/item/**/*.json or models/block/**/*.json
        if lower.ends_with(".json") {
            if let Some(me) = parse_model_entry_path(&name) {
                model_entries.push(me);
                continue;
            }
        }

        // textures in item/block/items/blocks
        if lower.ends_with(".png") {
            if let Some(te) = parse_texture_entry_path(&name) {
                texture_entries.insert(name.clone(), te);
            }
        }
    }

    // --- Lang names ---
    let mut lang_names: BTreeMap<String, String> = BTreeMap::new();
    for lang_path in &lang_entries {
        // JSON lang (preferred/common)
        if lang_path.to_ascii_lowercase().ends_with(".json") {
            let mut buf = String::new();
            let mut entry = match archive.by_name(lang_path) {
                Ok(e) => e,
                Err(_) => continue,
            };
            if entry.read_to_string(&mut buf).is_err() {
                continue;
            }
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&buf) {
                if let Some(obj) = v.as_object() {
                    for (k, val) in obj {
                        let Some(display) = val.as_str() else { continue };
                        if let Some(id) = lang_key_to_id(k) {
                            lang_names.insert(id, display.to_string());
                        }
                    }
                }
            }
        } else {
            // legacy .lang format: key=value
            let mut buf = String::new();
            let mut entry = match archive.by_name(lang_path) {
                Ok(e) => e,
                Err(_) => continue,
            };
            if entry.read_to_string(&mut buf).is_err() {
                continue;
            }
            for line in buf.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                let Some((k, v)) = line.split_once('=') else { continue };
                if let Some(id) = lang_key_to_id(k.trim()) {
                    lang_names.insert(id, v.trim().to_string());
                }
            }
        }
    }
    out.item_names = lang_names.clone();

    // --- Collect IDs from textures/models/lang ---
    let mut ids: BTreeSet<String> = BTreeSet::new();
    for (id, _te) in texture_entries.values().map(|te| (format!("{}:{}", te.ns, te.rel_id), te)) {
        ids.insert(id);
    }
    // from model entries
    let mut model_by_zip_path: BTreeMap<String, ModelEntry> = BTreeMap::new();
    for me in &model_entries {
        ids.insert(format!("{}:{}", me.ns, me.rel_id));
        model_by_zip_path.insert(me.zip_path.clone(), me.clone());
    }
    for k in out.item_names.keys() {
        ids.insert(k.clone());
    }

    // --- Resolve model textures and extract assets ---
    // Cache parsed models we load (for parent follow). Bounded by only caching models we actually touch.
    let mut model_json_cache: HashMap<String, Option<serde_json::Value>> = HashMap::new();
    // Map resolved texture zip path -> extracted cache path (so duplicates share object).
    let mut extracted_texture_paths: HashMap<String, PathBuf> = HashMap::new();

    // Prefer item models over block models for the same id when resolving icon.
    // Build lookup: id -> model entries (item first)
    let mut models_for_id: BTreeMap<String, Vec<ModelEntry>> = BTreeMap::new();
    for me in &model_entries {
        let id = format!("{}:{}", me.ns, me.rel_id);
        models_for_id.entry(id).or_default().push(me.clone());
    }
    for (_id, list) in models_for_id.iter_mut() {
        list.sort_by_key(|m| if m.kind == "item" { 0 } else { 1 });
    }

    // Resolve textures for model-backed ids.
    for (id, entries) in &models_for_id {
        let mut resolved_tex: Option<String> = None;
        for me in entries {
            if let Some(tex_zip) = resolve_model_texture_zip(
                &me.zip_path,
                &me.ns,
                &mut archive,
                &mut model_json_cache,
                0,
                &mut BTreeSet::new(),
            ) {
                resolved_tex = Some(tex_zip);
                break;
            }
        }
        if let Some(tex_zip) = resolved_tex {
            if let Some(asset_path) = extract_texture_to_cache(
                &tex_zip,
                &mut archive,
                &mut extracted_texture_paths,
                &compat_root,
            ) {
                push_asset(&mut out.item_assets, id.clone(), asset_path);
            }
        }
    }

    // Also extract direct textures for ids that have no model-resolved asset (or also have direct textures).
    // This covers cases where texture exists but model is absent/odd.
    for (_zip_path, te) in &texture_entries {
        let id = format!("{}:{}", te.ns, te.rel_id);
        // If we already have an asset from model resolution for this id, skip adding duplicate direct texture
        // unless there is no asset at all.
        let has = out.item_assets.get(&id).map(|v| !v.is_empty()).unwrap_or(false);
        if has {
            continue;
        }
        if let Some(asset_path) = extract_texture_to_cache(
            &te.zip_path,
            &mut archive,
            &mut extracted_texture_paths,
            &compat_root,
        ) {
            push_asset(&mut out.item_assets, id.clone(), asset_path);
        }
    }

    // Fallback: for ids with no asset but a direct matching texture path exists under a different naming scheme,
    // try common direct candidates (nested-aware) before giving up.
    for id in &ids {
        let has = out.item_assets.get(id).map(|v| !v.is_empty()).unwrap_or(false);
        if has {
            continue;
        }
        let Some((ns, rel)) = id.split_once(':') else { continue };
        let candidates = [
            format!("assets/{ns}/textures/item/{rel}.png"),
            format!("assets/{ns}/textures/block/{rel}.png"),
            format!("assets/{ns}/textures/items/{rel}.png"),
            format!("assets/{ns}/textures/blocks/{rel}.png"),
        ];
        for cand in candidates {
            if texture_entries.contains_key(&cand) || archive.by_name(&cand).is_ok() {
                if let Some(asset_path) = extract_texture_to_cache(&cand, &mut archive, &mut extracted_texture_paths, &compat_root) {
                    push_asset(&mut out.item_assets, id.clone(), asset_path);
                    break;
                }
            }
        }
    }

    out.item_ids = ids.into_iter().collect();

    Ok(out)
}

#[derive(Debug, Clone)]
struct ModelEntry {
    zip_path: String,
    ns: String,
    rel_id: String, // path under models/item|block without .json, preserves nesting
    kind: &'static str, // item|block
}

#[derive(Debug, Clone)]
struct TextureEntry {
    zip_path: String,
    ns: String,
    rel_id: String, // path under textures/item|block|items|blocks without .png
    #[allow(dead_code)]
    kind: &'static str,
}

fn parse_model_entry_path(path: &str) -> Option<ModelEntry> {
    // assets/<ns>/models/<kind>/<rel...>.json where kind in item|block
    let p = path.strip_prefix("assets/")?;
    let mut parts = p.splitn(3, '/');
    let ns = parts.next()?.trim();
    let rest = parts.next()?; // "models"
    let tail = parts.next()?; // "item/foo/bar.json"
    if rest != "models" {
        return None;
    }
    let (kind, rel) = if let Some(r) = tail.strip_prefix("item/") {
        ("item", r)
    } else if let Some(r) = tail.strip_prefix("block/") {
        ("block", r)
    } else {
        return None;
    };
    if !rel.ends_with(".json") {
        return None;
    }
    let rel_id = rel.trim_end_matches(".json").trim_matches('/').to_string();
    if ns.is_empty() || rel_id.is_empty() {
        return None;
    }
    Some(ModelEntry {
        zip_path: path.to_string(),
        ns: ns.to_string(),
        rel_id,
        kind,
    })
}

fn parse_texture_entry_path(path: &str) -> Option<TextureEntry> {
    // assets/<ns>/textures/<kind>/<rel...>.png where kind in item|block|items|blocks
    let p = path.strip_prefix("assets/")?;
    let mut parts = p.splitn(3, '/');
    let ns = parts.next()?.trim();
    let rest = parts.next()?; // "textures"
    let tail = parts.next()?; // "item/foo/bar.png"
    if rest != "textures" {
        return None;
    }
    let (kind, rel) = if let Some(r) = tail.strip_prefix("item/") {
        ("item", r)
    } else if let Some(r) = tail.strip_prefix("block/") {
        ("block", r)
    } else if let Some(r) = tail.strip_prefix("items/") {
        ("item", r)
    } else if let Some(r) = tail.strip_prefix("blocks/") {
        ("block", r)
    } else {
        return None;
    };
    if !rel.ends_with(".png") {
        return None;
    }
    let rel_id = rel.trim_end_matches(".png").trim_matches('/').to_string();
    if ns.is_empty() || rel_id.is_empty() {
        return None;
    }
    Some(TextureEntry {
        zip_path: path.to_string(),
        ns: ns.to_string(),
        rel_id,
        kind,
    })
}

fn resolve_model_texture_zip(
    model_zip_path: &str,
    default_ns: &str,
    archive: &mut ZipArchive<std::fs::File>,
    model_json_cache: &mut HashMap<String, Option<serde_json::Value>>,
    depth: usize,
    visiting: &mut BTreeSet<String>,
) -> Option<String> {
    if depth > 4 {
        return None;
    }
    if !visiting.insert(model_zip_path.to_string()) {
        return None; // cycle guard
    }

    let Some(model) = load_model_json(model_zip_path, archive, model_json_cache) else {
        visiting.remove(model_zip_path);
        return None;
    };
    let tex_map = textures_map(&model);
    if let Some(tex_ref) = pick_texture_from_model_json(&model, &tex_map) {
        if let Some(tex_zip) = texture_ref_to_zip_path(default_ns, &tex_ref) {
            // Only accept if the texture exists in this jar (v1 bounded to same jar).
            if archive.by_name(&tex_zip).is_ok() {
                visiting.remove(model_zip_path);
                return Some(tex_zip);
            }
            // Sometimes texture ref omits namespace but is actually in default ns; handled above.
            // Also try direct path as-is if ref already looked like a path.
        }
    }

    // Follow parent (same jar, bounded).
    if let Some(parent) = model.get("parent").and_then(|p| p.as_str()) {
        if let Some(parent_zip) = model_ref_to_zip_path(parent, default_ns) {
            if let Some(found) = resolve_model_texture_zip(&parent_zip, default_ns, archive, model_json_cache, depth + 1, visiting) {
                visiting.remove(model_zip_path);
                return Some(found);
            }
        }
    }

    visiting.remove(model_zip_path);
    None
}

fn load_model_json(
    model_zip_path: &str,
    archive: &mut ZipArchive<std::fs::File>,
    cache: &mut HashMap<String, Option<serde_json::Value>>,
) -> Option<serde_json::Value> {
    if !cache.contains_key(model_zip_path) {
        let parsed = (|| -> Option<serde_json::Value> {
            let mut entry = archive.by_name(model_zip_path).ok()?;
            // Guard against absurdly large model files.
            if entry.size() > 2 * 1024 * 1024 {
                return None;
            }
            let mut buf = String::new();
            entry.read_to_string(&mut buf).ok()?;
            serde_json::from_str::<serde_json::Value>(&buf).ok()
        })();
        cache.insert(model_zip_path.to_string(), parsed);
    }
    cache.get(model_zip_path).and_then(|o| o.clone())
}

fn extract_texture_to_cache(
    texture_zip_path: &str,
    archive: &mut ZipArchive<std::fs::File>,
    extracted: &mut HashMap<String, PathBuf>,
    compat_root: &Path,
) -> Option<PathBuf> {
    if let Some(p) = extracted.get(texture_zip_path) {
        return Some(p.clone());
    }
    let mut entry = archive.by_name(texture_zip_path).ok()?;
    // Skip huge files (icons shouldn't be huge)
    if entry.size() > 8 * 1024 * 1024 {
        return None;
    }
    let mut bytes = Vec::new();
    entry.read_to_end(&mut bytes).ok()?;
    if bytes.is_empty() {
        return None;
    }
    // Store content-addressed object (preferred).
    let object_path = store_object_png(&bytes).ok()?;

    // Also write a compatibility copy that mirrors the asset relative path for easy browsing/debugging.
    // e.g. compat/<modid>/assets/<ns>/textures/...
    let compat_path = compat_root.join(texture_zip_path.replace('/', std::path::MAIN_SEPARATOR_STR));
    write_compat_png(&compat_path, &bytes);

    // Prefer returning the object path (global dedup) but keep compat path alive on disk.
    extracted.insert(texture_zip_path.to_string(), object_path.clone());
    Some(object_path)
}

fn push_asset(map: &mut BTreeMap<String, Vec<PathBuf>>, id: String, path: PathBuf) {
    let entry = map.entry(id).or_default();
    if !entry.iter().any(|p| p == &path) {
        entry.push(path);
    }
}

/// Parse lang key into item/block id.
/// Accepts:
/// - `item.<ns>.<name...>`
/// - `block.<ns>.<name...>`
/// - `<ns>.item.<name...>` (Rechiseled-style)
/// - `<ns>.block.<name...>`
/// Ignores obvious tooltip/reference/poem subkeys.
fn lang_key_to_id(key: &str) -> Option<String> {
    if is_probably_lang_noise_key(key) {
        return None;
    }
    let parts: Vec<&str> = key.split('.').collect();
    if parts.len() < 3 {
        return None;
    }
    let (kind, ns, name_parts): (&str, &str, &[&str]) = match parts[0] {
        "item" | "block" => (parts[0], parts[1], &parts[2..]),
        _ => {
            // <ns>.item.<name...> or <ns>.block.<name...>
            if parts.len() >= 3 && (parts[1] == "item" || parts[1] == "block") {
                (parts[1], parts[0], &parts[2..])
            } else {
                return None;
            }
        }
    };
    if ns.is_empty() || name_parts.is_empty() {
        return None;
    }
    // Join remaining with '_' only when they look like a broken key path; but better preserve
    // original dotted tail as '_' to form a stable id token. Also avoid accidentally including
    // extra metadata segments that slipped through (we filtered most above).
    let name = name_parts.join("_");
    if name.is_empty() {
        return None;
    }
    // Heuristic: skip keys where the "name" is actually a metadata category like "name" only? no, real keys can end oddly.
    // But ignore generic container keys like "itemGroup.foo".
    if kind != "item" && kind != "block" {
        return None;
    }
    // Avoid names that are only noise markers
    let lname = name.to_ascii_lowercase();
    if matches!(lname.as_str(), "tooltip" | "desc" | "description" | "lore" | "poem") {
        return None;
    }

    Some(format!("{}:{}", ns, name))
}

// keep helper available for other modules if needed later
pub fn classify_kind(id: &str, hint_path: Option<&str>) -> &'static str {
    if let Some(p) = hint_path {
        let p = p.replace('\\', "/");
        if p.contains("/models/block/") || p.contains("/blockstates/") || p.contains("/textures/block/") || p.contains("/textures/blocks/") {
            return "block";
        }
        if p.contains("/models/item/") || p.contains("/textures/item/") || p.contains("/textures/items/") {
            return "item";
        }
    }
    let s = id.to_lowercase();
    if s.contains("fluid") { "fluid" } else { "item" }
}
