use anyhow::{Context, Result};
use std::io::Read;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct JarModInfo {
    pub jar_path: PathBuf,
    pub mod_id: Option<String>,
    pub name: Option<String>,
    pub version: Option<String>,
    pub icon_path: Option<String>, // path inside jar
}

/// Scan a mods directory for jar files and extract basic metadata.
pub fn scan_mods_dir(mods_dir: &Path) -> Result<Vec<JarModInfo>> {
    let mut out = Vec::new();
    if !mods_dir.exists() { return Ok(out); }
    for entry in WalkDir::new(mods_dir).max_depth(2).into_iter().filter_map(|e| e.ok()) {
        let p = entry.path();
        if p.is_file() {
            if let Some(ext) = p.extension().and_then(|s| s.to_str()) {
                if ext.eq_ignore_ascii_case("jar") {
                    match read_jar_info(p) {
                        Ok(info) => out.push(info),
                        Err(_) => out.push(JarModInfo {
                            jar_path: p.to_path_buf(),
                            mod_id: None,
                            name: p.file_stem().and_then(|s| s.to_str()).map(|s| s.to_string()),
                            version: None,
                            icon_path: None,
                        }),
                    }
                }
            }
        }
    }
    out.sort_by(|a, b| {
        let an = a.name.as_deref().or(a.mod_id.as_deref()).unwrap_or("");
        let bn = b.name.as_deref().or(b.mod_id.as_deref()).unwrap_or("");
        an.to_lowercase().cmp(&bn.to_lowercase())
    });
    Ok(out)
}

pub fn read_jar_info(jar_path: &Path) -> Result<JarModInfo> {
    let file = std::fs::File::open(jar_path)
        .with_context(|| format!("open {}", jar_path.display()))?;
    let mut archive = zip::ZipArchive::new(file)
        .with_context(|| format!("zip {}", jar_path.display()))?;

    // Try mods.toml (Forge/NeoForge)
    if let Ok(mut f) = archive.by_name("META-INF/mods.toml") {
        let mut buf = String::new();
        f.read_to_string(&mut buf).ok();
        if let Some(info) = parse_mods_toml(&buf, jar_path) {
            return Ok(info);
        }
    }
    // Try fabric.mod.json
    if let Ok(mut f) = archive.by_name("fabric.mod.json") {
        let mut buf = String::new();
        f.read_to_string(&mut buf).ok();
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&buf) {
            return Ok(JarModInfo {
                jar_path: jar_path.to_path_buf(),
                mod_id: v.get("id").and_then(|x| x.as_str()).map(|s| s.to_string()),
                name: v.get("name").and_then(|x| x.as_str()).map(|s| s.to_string()),
                version: v.get("version").and_then(|x| x.as_str()).map(|s| s.to_string()),
                icon_path: v.get("icon").and_then(|x| x.as_str()).map(|s| s.to_string()),
            });
        }
    }
    // fallback
    Ok(JarModInfo {
        jar_path: jar_path.to_path_buf(),
        mod_id: None,
        name: jar_path.file_stem().and_then(|s| s.to_str()).map(|s| s.to_string()),
        version: None,
        icon_path: None,
    })
}

fn parse_mods_toml(text: &str, jar_path: &Path) -> Option<JarModInfo> {
    // Very small hand-rolled TOML-ish parse for the fields we care about.
    // Good enough for mods.toml which is simple.
    let mut mod_id = None;
    let mut name = None;
    let mut version = None;
    let mut logo_file = None;
    let mut in_mods = false;

    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("[[mods]]") { in_mods = true; continue; }
        if t.starts_with("[[") && !t.starts_with("[[mods]]") {
            // other table; keep scanning but prefer first [[mods]]
        }
        if !in_mods { continue; }
        if let Some(v) = extract_toml_string(t, "modId") { if mod_id.is_none() { mod_id = Some(v); } }
        if let Some(v) = extract_toml_string(t, "displayName") { if name.is_none() { name = Some(v); } }
        if let Some(v) = extract_toml_string(t, "version") { if version.is_none() && v != "${file.jarVersion}" { version = Some(v); } }
        if let Some(v) = extract_toml_string(t, "logoFile") { if logo_file.is_none() { logo_file = Some(v); } }
    }

    if mod_id.is_none() && name.is_none() { return None; }
    Some(JarModInfo {
        jar_path: jar_path.to_path_buf(),
        mod_id, name, version,
        icon_path: logo_file,
    })
}

fn extract_toml_string(line: &str, key: &str) -> Option<String> {
    let prefix = format!("{}=", key);
    let prefix_sp = format!("{} =", key);
    let rest = line.strip_prefix(&prefix).or_else(|| line.strip_prefix(&prefix_sp))?;
    let rest = rest.trim();
    if let Some(stripped) = rest.strip_prefix('"') {
        let end = stripped.find('"')?;
        return Some(stripped[..end].to_string());
    }
    if let Some(stripped) = rest.strip_prefix('\'') {
        let end = stripped.find('\'')?;
        return Some(stripped[..end].to_string());
    }
    None
}

/// Extract a file from a jar to bytes.
pub fn read_jar_entry(jar_path: &Path, entry_name: &str) -> Result<Vec<u8>> {
    let file = std::fs::File::open(jar_path)?;
    let mut archive = zip::ZipArchive::new(file)?;
    let mut f = archive.by_name(entry_name)?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf)?;
    Ok(buf)
}
