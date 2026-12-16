use anyhow::{Context, Result};
use std::path::Path;
use walkdir::WalkDir;
use crate::util::snbt;
use super::model::{QuestFile, QuestFileKind};

pub fn load_quests_dir(dir: &Path) -> Result<Vec<QuestFile>> {
    let mut out = Vec::new();
    if !dir.exists() { return Ok(out); }

    // data.snbt
    let data = dir.join("data.snbt");
    if data.exists() {
        if let Ok(qf) = load_one(&data, QuestFileKind::Data) { out.push(qf); }
    }
    // chapter_groups.snbt
    let groups = dir.join("chapter_groups.snbt");
    if groups.exists() {
        if let Ok(qf) = load_one(&groups, QuestFileKind::ChapterGroups) { out.push(qf); }
    }

    // chapters
    let chapters = dir.join("chapters");
    if chapters.exists() {
        for entry in WalkDir::new(&chapters).min_depth(1).max_depth(1).into_iter().filter_map(|e| e.ok()) {
            let p = entry.path();
            if p.extension().and_then(|s| s.to_str()) == Some("snbt") {
                match load_one(p, QuestFileKind::Chapter) {
                    Ok(qf) => out.push(qf),
                    Err(e) => eprintln!("Failed to parse {}: {e}", p.display()),
                }
            }
        }
    }

    // reward_tables
    let rewards = dir.join("reward_tables");
    if rewards.exists() {
        for entry in WalkDir::new(&rewards).min_depth(1).max_depth(1).into_iter().filter_map(|e| e.ok()) {
            let p = entry.path();
            if p.extension().and_then(|s| s.to_str()) == Some("snbt") {
                match load_one(p, QuestFileKind::RewardTable) {
                    Ok(qf) => out.push(qf),
                    Err(e) => eprintln!("Failed to parse {}: {e}", p.display()),
                }
            }
        }
    }

    // lang
    let lang = dir.join("lang");
    if lang.exists() {
        for entry in WalkDir::new(&lang).min_depth(1).max_depth(1).into_iter().filter_map(|e| e.ok()) {
            let p = entry.path();
            if p.extension().and_then(|s| s.to_str()) == Some("snbt") || p.extension().and_then(|s| s.to_str()) == Some("json") {
                match load_one(p, QuestFileKind::Lang) {
                    Ok(qf) => out.push(qf),
                    Err(_) => {}
                }
            }
        }
    }

    // sort: data/groups first, then chapters by name, then rewards
    out.sort_by(|a, b| {
        fn rank(k: &QuestFileKind) -> u8 {
            match k {
                QuestFileKind::Data => 0,
                QuestFileKind::ChapterGroups => 1,
                QuestFileKind::Chapter => 2,
                QuestFileKind::RewardTable => 3,
                QuestFileKind::Lang => 4,
                QuestFileKind::Other => 5,
            }
        }
        rank(&a.kind).cmp(&rank(&b.kind)).then(a.file_name().cmp(&b.file_name()))
    });

    Ok(out)
}

fn load_one(path: &Path, kind: QuestFileKind) -> Result<QuestFile> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("reading {}", path.display()))?;
    // lang json files: store as a string wrapper
    if path.extension().and_then(|s| s.to_str()) == Some("json") {
        let v: serde_json::Value = serde_json::from_str(&text)
            .with_context(|| format!("parsing json {}", path.display()))?;
        // convert to a pseudo snbt compound holding the json as a string for display
        let root = crate::util::snbt::SnbtValue::String(v.to_string());
        return Ok(QuestFile { path: path.to_path_buf(), root, kind });
    }
    let root = snbt::parse(&text)
        .with_context(|| format!("parsing snbt {}", path.display()))?;
    Ok(QuestFile { path: path.to_path_buf(), root, kind })
}

pub fn save_quest_file(qf: &QuestFile) -> Result<()> {
    let text = snbt::to_pretty_snbt(&qf.root);
    std::fs::write(&qf.path, text)
        .with_context(|| format!("writing {}", qf.path.display()))?;
    Ok(())
}
