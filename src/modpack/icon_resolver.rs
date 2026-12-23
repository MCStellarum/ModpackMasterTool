use anyhow::{Context, Result};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::db::{global_icon_cache_dir, sha256_hex};

/// Write PNG bytes into the content-addressed global object cache and return the object path.
/// Layout: `<global_icon_cache_dir>/objects/<aa>/<sha256>.png`
pub fn store_object_png(bytes: &[u8]) -> Result<PathBuf> {
    let root = global_icon_cache_dir().unwrap_or_else(|| std::env::temp_dir().join("packbench-icon-cache"));
    let hash = sha256_hex(bytes);
    let sub = hash.get(0..2).unwrap_or("00");
    let dir = root.join("objects").join(sub);
    std::fs::create_dir_all(&dir).with_context(|| format!("create {}", dir.display()))?;
    let path = dir.join(format!("{}.png", hash));
    if !path.exists() {
        // atomic-ish write
        let tmp = dir.join(format!("{}.png.tmp", hash));
        std::fs::write(&tmp, bytes).with_context(|| format!("write {}", tmp.display()))?;
        std::fs::rename(&tmp, &path).or_else(|_| {
            let _ = std::fs::remove_file(&tmp);
            // if another thread/process won, that's fine
            if path.exists() { Ok(()) } else { Err(std::io::Error::last_os_error()) }
        })?;
    }
    Ok(path)
}

/// Also write a readable compatibility copy at a stable path (best-effort).
/// This keeps older cache layouts readable while scan results point at object cache.
pub fn write_compat_png(path: &Path, bytes: &[u8]) {
    if path.exists() {
        return;
    }
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, bytes);
}

/// Normalize a texture reference from a model into an `assets/<ns>/textures/<path>.png`-style
/// (namespace, texture_path_without_prefix_or_suffix) pair is not returned; we return full zip path.
pub fn texture_ref_to_zip_path(default_ns: &str, tex_ref: &str) -> Option<String> {
    let r = tex_ref.trim();
    if r.is_empty() || r.starts_with('#') {
        return None;
    }
    let (ns, path) = if let Some((ns, p)) = r.split_once(':') {
        (ns, p)
    } else {
        (default_ns, r)
    };
    let ns = ns.trim();
    let path = path.trim().trim_start_matches('/');
    if ns.is_empty() || path.is_empty() {
        return None;
    }
    let mut p = path.to_string();
    if !p.starts_with("textures/") {
        p = format!("textures/{}", p);
    }
    if !p.ends_with(".png") {
        p.push_str(".png");
    }
    Some(format!("assets/{}/{p}", ns))
}

/// Map a model reference (parent) to a zip path for the model JSON.
pub fn model_ref_to_zip_path(model_ref: &str, default_ns: &str) -> Option<String> {
    let r = model_ref.trim();
    if r.is_empty() || r.starts_with('#') {
        return None;
    }
    // builtin models like minecraft:builtin/entity have no json in jars; still return path harmlessly.
    let (ns, path) = if let Some((ns, p)) = r.split_once(':') {
        (ns, p)
    } else {
        (default_ns, r)
    };
    let ns = ns.trim();
    let path = path.trim().trim_start_matches('/');
    if ns.is_empty() || path.is_empty() {
        return None;
    }
    let mut p = path.to_string();
    if !p.starts_with("models/") {
        p = format!("models/{}", p);
    }
    if !p.ends_with(".json") {
        p.push_str(".json");
    }
    Some(format!("assets/{}/{p}", ns))
}

pub fn sanitize_path_component(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
            out.push(c);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() { "_".into() } else { out }
}

/// Resolve the best texture reference from a parsed model JSON object.
/// Prefers layer0, then common keys, then any non-reference value.
pub fn pick_texture_from_model_json(
    model: &serde_json::Value,
    textures_by_id: &BTreeMap<String, String>,
) -> Option<String> {
    let textures = model.get("textures").and_then(|t| t.as_object())?;
    let preferred = [
        "layer0", "layer1", "front", "top", "side", "particle", "all", "texture", "end", "inside", "bottom", "north", "south", "east", "west", "0", "1",
    ];
    for key in preferred {
        if let Some(v) = textures.get(key).and_then(|x| x.as_str()) {
            if let Some(resolved) = resolve_texture_ref(v, textures_by_id, 0) {
                return Some(resolved);
            }
        }
    }
    // stable order: BTreeMap-ish? serde_json::Map preserves order; iterate deterministically by key name
    let mut keys: Vec<_> = textures.keys().cloned().collect();
    keys.sort();
    for k in keys {
        if let Some(v) = textures.get(&k).and_then(|x| x.as_str()) {
            if let Some(resolved) = resolve_texture_ref(v, textures_by_id, 0) {
                return Some(resolved);
            }
        }
    }
    None
}

fn resolve_texture_ref(
    value: &str,
    textures_by_id: &BTreeMap<String, String>,
    depth: usize,
) -> Option<String> {
    let v = value.trim();
    if v.is_empty() {
        return None;
    }
    if let Some(var) = v.strip_prefix('#') {
        if depth > 8 {
            return None;
        }
        let target = textures_by_id.get(var)?.clone();
        return resolve_texture_ref(&target, textures_by_id, depth + 1);
    }
    Some(v.to_string())
}

/// Collect textures map from model JSON as string->string.
pub fn textures_map(model: &serde_json::Value) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let Some(obj) = model.get("textures").and_then(|t| t.as_object()) else { return out; };
    for (k, v) in obj {
        if let Some(s) = v.as_str() {
            out.insert(k.clone(), s.to_string());
        }
    }
    out
}

pub fn is_probably_lang_noise_key(key: &str) -> bool {
    let k = key.to_lowercase();
    // Ignore obvious tooltip/reference/poem/lore subkeys and similar metadata.
    // Keep base name keys like item.mod.foo / block.mod.foo.
    let noise_markers = [
        ".tooltip", ".desc", ".description", ".lore", ".poem", ".subtitle", ".hint", ".guide", ".patchouli", ".jei", ".rei", ".emi", ".info", ".note", ".reference",
    ];
    if noise_markers.iter().any(|m| k.contains(m)) {
        return true;
    }
    // Common suffix markers without dot boundary in some mods
    let noise_suffixes = ["_tooltip", "_desc", "_description", "_lore", "_poem"];
    if noise_suffixes.iter().any(|m| k.ends_with(m)) {
        return true;
    }
    false
}

/// Classify resource kind from asset/model path segment.
pub fn kind_from_path(path: &str) -> &'static str {
    let p = path.replace('\\', "/");
    if p.contains("/models/block/") || p.contains("/blockstates/") || p.contains("/textures/block/") || p.contains("/textures/blocks/") {
        "block"
    } else if p.contains("/models/item/") || p.contains("/textures/item/") || p.contains("/textures/items/") {
        "item"
    } else {
        "item"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn texture_ref_resolves() {
        assert_eq!(texture_ref_to_zip_path("mymod", "mymod:item/foo").as_deref(), Some("assets/mymod/textures/item/foo.png"));
        assert_eq!(texture_ref_to_zip_path("mymod", "block/bar").as_deref(), Some("assets/mymod/textures/block/bar.png"));
    }
    #[test]
    fn model_ref_resolves() {
        assert_eq!(model_ref_to_zip_path("mymod:block/cube_all", "mymod").as_deref(), Some("assets/mymod/models/block/cube_all.json"));
    }
}
