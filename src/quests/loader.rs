use anyhow::{Context, Result};
use std::path::Path;
use walkdir::WalkDir;
use crate::util::snbt::{self, SnbtValue};
use super::model::{FileFormat, QuestFile, QuestFileKind};

pub fn load_quests_dir(dir: &Path) -> Result<Vec<QuestFile>> {
    let mut out = Vec::new();
    if !dir.exists() { return Ok(out); }

    // data file
    for name in ["data.snbt", "data.json5", "data.json"] {
        let p = dir.join(name);
        if p.exists() {
            if let Ok(qf) = load_one(&p, QuestFileKind::Data) { out.push(qf); }
            break;
        }
    }
    // chapter_groups
    for name in ["chapter_groups.snbt", "chapter_groups.json5", "chapter_groups.json"] {
        let p = dir.join(name);
        if p.exists() {
            if let Ok(qf) = load_one(&p, QuestFileKind::ChapterGroups) { out.push(qf); }
            break;
        }
    }

    // chapters
    let chapters = dir.join("chapters");
    if chapters.exists() {
        for entry in WalkDir::new(&chapters).min_depth(1).max_depth(1).into_iter().filter_map(|e| e.ok()) {
            let p = entry.path();
            if is_quest_file(p) {
                match load_one(p, QuestFileKind::Chapter) {
                    Ok(qf) => out.push(qf),
                    Err(e) => eprintln!("Failed to parse {}: {e:#}", p.display()),
                }
            }
        }
    }

    // reward_tables
    let rewards = dir.join("reward_tables");
    if rewards.exists() {
        for entry in WalkDir::new(&rewards).min_depth(1).max_depth(1).into_iter().filter_map(|e| e.ok()) {
            let p = entry.path();
            if is_quest_file(p) {
                match load_one(p, QuestFileKind::RewardTable) {
                    Ok(qf) => out.push(qf),
                    Err(e) => eprintln!("Failed to parse {}: {e:#}", p.display()),
                }
            }
        }
    }

    // lang (snbt/json/json5; sometimes dirs contain nested files - load recursively but keep shallow)
    let lang = dir.join("lang");
    if lang.exists() {
        for entry in WalkDir::new(&lang).min_depth(1).max_depth(3).into_iter().filter_map(|e| e.ok()) {
            let p = entry.path();
            if p.is_file() && is_quest_file(p) {
                match load_one(p, QuestFileKind::Lang) {
                    Ok(qf) => out.push(qf),
                    Err(e) => eprintln!("Failed to parse lang {}: {e:#}", p.display()),
                }
            }
        }
    }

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

fn is_quest_file(p: &Path) -> bool {
    matches!(p.extension().and_then(|s| s.to_str()), Some("snbt") | Some("json") | Some("json5"))
}

fn detect_format(path: &Path) -> FileFormat {
    match path.extension().and_then(|s| s.to_str()) {
        Some("snbt") => FileFormat::Snbt,
        Some("json5") => FileFormat::Json5,
        Some("json") => FileFormat::Json,
        _ => FileFormat::Snbt,
    }
}

fn load_one(path: &Path, kind: QuestFileKind) -> Result<QuestFile> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("reading {}", path.display()))?;
    let format = detect_format(path);
    let root = match format {
        FileFormat::Snbt => snbt::parse(&text)
            .with_context(|| format!("parsing snbt {}", path.display()))?,
        FileFormat::Json => {
            let v: serde_json::Value = serde_json::from_str(&text)
                .with_context(|| format!("parsing json {}", path.display()))?;
            json_to_snbt(v)
        }
        FileFormat::Json5 => {
            // json5 crate deserializes into serde_json::Value fine
            let v: serde_json::Value = json5::from_str(&text)
                .with_context(|| format!("parsing json5 {}", path.display()))?;
            json_to_snbt(v)
        }
    };
    Ok(QuestFile { path: path.to_path_buf(), root, kind, format })
}

pub fn save_quest_file(qf: &QuestFile) -> Result<()> {
    let text = match qf.format {
        FileFormat::Snbt => snbt::to_pretty_snbt(&qf.root),
        FileFormat::Json | FileFormat::Json5 => {
            // Write as JSON (valid JSON is also valid JSON5 for these files).
            let v = snbt_to_json(&qf.root);
            let mut s = serde_json::to_string_pretty(&v)?;
            s.push('\n');
            s
        }
    };
    std::fs::write(&qf.path, text)
        .with_context(|| format!("writing {}", qf.path.display()))?;
    Ok(())
}

pub fn json_to_snbt(v: serde_json::Value) -> SnbtValue {
    match v {
        serde_json::Value::Null => SnbtValue::String("null".into()),
        serde_json::Value::Bool(b) => SnbtValue::Bool(b),
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                // keep as Long by default; FTB quests use mixed numeric forms but value matters most
                if i >= i32::MIN as i64 && i <= i32::MAX as i64 {
                    // preserve small as Int-like? use Long only when big; but easier: Int for i32 range
                    // We'll use Int for ints to be safe for counts; SNBT writer emits plain number for Int.
                    SnbtValue::Long(i)
                } else {
                    SnbtValue::Long(i)
                }
            } else if let Some(f) = n.as_f64() {
                SnbtValue::Double(f)
            } else {
                SnbtValue::String(n.to_string())
            }
        }
        serde_json::Value::String(s) => SnbtValue::String(s),
        serde_json::Value::Array(arr) => SnbtValue::List(arr.into_iter().map(json_to_snbt).collect()),
        serde_json::Value::Object(map) => {
            SnbtValue::Compound(map.into_iter().map(|(k, v)| (k, json_to_snbt(v))).collect())
        }
    }
}

pub fn snbt_to_json(v: &SnbtValue) -> serde_json::Value {
    match v {
        SnbtValue::String(s) => serde_json::Value::String(s.clone()),
        SnbtValue::Bool(b) => serde_json::Value::Bool(*b),
        SnbtValue::Int(n) | SnbtValue::Long(n) => serde_json::Value::Number(serde_json::Number::from(*n)),
        SnbtValue::Float(n) | SnbtValue::Double(n) => {
            serde_json::Number::from_f64(*n).map(serde_json::Value::Number).unwrap_or(serde_json::Value::Null)
        }
        SnbtValue::Byte(n) => serde_json::Value::Number(serde_json::Number::from(*n as i64)),
        SnbtValue::List(items) => serde_json::Value::Array(items.iter().map(snbt_to_json).collect()),
        SnbtValue::Compound(entries) => {
            let mut map = serde_json::Map::new();
            for (k, val) in entries {
                map.insert(k.clone(), snbt_to_json(val));
            }
            serde_json::Value::Object(map)
        }
    }
}
