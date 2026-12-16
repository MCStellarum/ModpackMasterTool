use anyhow::Result;
use std::path::Path;
use walkdir::WalkDir;
use super::model::{KubeJsProject, ScriptFile, ScriptKind};

pub fn scan_kubejs(root: &Path) -> Result<KubeJsProject> {
    let mut scripts = Vec::new();
    if !root.exists() {
        return Ok(KubeJsProject { root: root.to_path_buf(), scripts });
    }
    for entry in WalkDir::new(root).into_iter().filter_map(|e| e.ok()) {
        let p = entry.path();
        if !p.is_file() { continue; }
        let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
        let is_script = matches!(ext.as_str(), "js" | "ts" | "json" | "txt" | "toml" | "cfg" | "png" | "mcmeta" | "lang");
        if !is_script { continue; }
        let rel = p.strip_prefix(root).unwrap_or(p).to_string_lossy().replace("\\", "/");
        let kind = classify(&rel);
        scripts.push(ScriptFile { path: p.to_path_buf(), rel, kind });
    }
    scripts.sort_by(|a, b| a.rel.cmp(&b.rel));
    Ok(KubeJsProject { root: root.to_path_buf(), scripts })
}

fn classify(rel: &str) -> ScriptKind {
    let lower = rel.to_lowercase();
    if lower.starts_with("startup_scripts/") { return ScriptKind::Startup; }
    if lower.starts_with("server_scripts/") { return ScriptKind::Server; }
    if lower.starts_with("client_scripts/") { return ScriptKind::Client; }
    if lower.starts_with("assets/") { return ScriptKind::Asset; }
    if lower.starts_with("data/") { return ScriptKind::Data; }
    if lower.starts_with("config/") { return ScriptKind::Config; }
    ScriptKind::Other
}

/// Group scripts by their top-level folder under server/startup/client for a nicer tree.
pub fn group_key(script: &ScriptFile) -> String {
    let parts: Vec<&str> = script.rel.split('/').collect();
    if parts.len() >= 2 {
        format!("{}/{}", parts[0], parts[1])
    } else {
        script.kind.label().to_string()
    }
}
