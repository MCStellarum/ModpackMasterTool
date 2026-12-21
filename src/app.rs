use anyhow::{Context, Result};
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

fn open_file_location(path: &Path) {
    if path.as_os_str().is_empty() {
        return;
    }
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("explorer")
            .arg(format!("/select,{}", path.display()))
            .spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg("-R").arg(path).spawn();
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let target = if path.is_dir() {
            path.to_path_buf()
        } else {
            path.parent().unwrap_or(path).to_path_buf()
        };
        let _ = open::that(target);
    }
}

use crate::instances::{self, AppState, InstanceLibrary, SavedInstance};
use crate::kubejs::model::{KubeJsProject, ScriptKind};
use crate::kubejs::scan::scan_kubejs;
use crate::modpack::jar::{scan_mods_dir, JarModInfo};
use crate::modpack::modlist::{parse_modlist_html, ModEntry};
use crate::modpack::index::{ModIndex, ModSort};
use crate::modpack::db::ModCacheDb;
use crate::modpack::Modpack;
use crate::quests::loader::{load_quests_dir, save_quest_file};
use crate::quests::model::{self, summarize_quests, QuestFile, QuestFileKind};
use crate::util::snbt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Dashboard,
    KubeJs,
    Quests,
    Mods,
    Items,
    PackTools,
    Database,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ThemeMode {
    Dark,
    Light,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum QuestEditMode {
    Visual,
    Code,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum KubeBlockKind {
    Shaped,
    Shapeless,
    Smelting,
    Blasting,
    Smoking,
    CampfireCooking,
    Stonecutting,
    SmithingTransform,
    RemoveOutput,
    RemoveInput,
    RemoveMod,
    ReplaceInput,
    ReplaceOutput,
    Custom,
}

impl KubeBlockKind {
    fn label(&self) -> &'static str {
        match self {
            KubeBlockKind::Shaped => "Shaped crafting",
            KubeBlockKind::Shapeless => "Shapeless crafting",
            KubeBlockKind::Smelting => "Smelting",
            KubeBlockKind::Blasting => "Blasting",
            KubeBlockKind::Smoking => "Smoking",
            KubeBlockKind::CampfireCooking => "Campfire cooking",
            KubeBlockKind::Stonecutting => "Stonecutting",
            KubeBlockKind::SmithingTransform => "Smithing transform",
            KubeBlockKind::RemoveOutput => "Remove by output",
            KubeBlockKind::RemoveInput => "Remove by input",
            KubeBlockKind::RemoveMod => "Remove by mod",
            KubeBlockKind::ReplaceInput => "Replace input",
            KubeBlockKind::ReplaceOutput => "Replace output",
            KubeBlockKind::Custom => "Custom JS",
        }
    }

    fn palette() -> &'static [KubeBlockKind] {
        &[
            KubeBlockKind::Shaped,
            KubeBlockKind::Shapeless,
            KubeBlockKind::Smelting,
            KubeBlockKind::Blasting,
            KubeBlockKind::Smoking,
            KubeBlockKind::CampfireCooking,
            KubeBlockKind::Stonecutting,
            KubeBlockKind::SmithingTransform,
            KubeBlockKind::RemoveOutput,
            KubeBlockKind::RemoveInput,
            KubeBlockKind::RemoveMod,
            KubeBlockKind::ReplaceInput,
            KubeBlockKind::ReplaceOutput,
            KubeBlockKind::Custom,
        ]
    }
}

#[derive(Debug, Clone)]
struct KubeBlock {
    kind: KubeBlockKind,
    output: String,
    input: String,
    input2: String,
    pattern: [String; 3],
    keys: String, // "A=minecraft:stone,B=minecraft:stick"
    custom: String,
}

impl KubeBlock {
    fn new(kind: KubeBlockKind) -> Self {
        match kind {
            KubeBlockKind::Shaped => Self {
                kind,
                output: "minecraft:output_item".into(),
                input: String::new(),
                input2: String::new(),
                pattern: ["AAA".into(), " B ".into(), "AAA".into()],
                keys: "A=minecraft:stone,B=minecraft:stick".into(),
                custom: String::new(),
            },
            KubeBlockKind::Shapeless => Self {
                kind,
                output: "minecraft:output_item".into(),
                input: "minecraft:stone,minecraft:stick".into(),
                input2: String::new(),
                pattern: Default::default(),
                keys: String::new(),
                custom: String::new(),
            },
            KubeBlockKind::Smelting | KubeBlockKind::Blasting | KubeBlockKind::Smoking | KubeBlockKind::CampfireCooking | KubeBlockKind::Stonecutting => Self {
                kind,
                output: "minecraft:output_item".into(),
                input: "minecraft:input_item".into(),
                input2: String::new(),
                pattern: Default::default(),
                keys: String::new(),
                custom: String::new(),
            },
            KubeBlockKind::SmithingTransform => Self {
                kind,
                output: "minecraft:netherite_pickaxe".into(),
                input: "minecraft:netherite_upgrade_smithing_template".into(), // template
                input2: "minecraft:diamond_pickaxe,minecraft:netherite_ingot".into(), // base,addition
                pattern: Default::default(),
                keys: String::new(),
                custom: String::new(),
            },
            KubeBlockKind::RemoveOutput => Self { kind, output: "modid:item_id".into(), input: String::new(), input2: String::new(), pattern: Default::default(), keys: String::new(), custom: String::new() },
            KubeBlockKind::RemoveInput => Self { kind, output: String::new(), input: "modid:item_id".into(), input2: String::new(), pattern: Default::default(), keys: String::new(), custom: String::new() },
            KubeBlockKind::RemoveMod => Self { kind, output: String::new(), input: "modid".into(), input2: String::new(), pattern: Default::default(), keys: String::new(), custom: String::new() },
            KubeBlockKind::ReplaceInput => Self { kind, output: "minecraft:new_item".into(), input: "minecraft:old_item".into(), input2: String::new(), pattern: Default::default(), keys: String::new(), custom: String::new() },
            KubeBlockKind::ReplaceOutput => Self { kind, output: "minecraft:new_item".into(), input: "minecraft:old_item".into(), input2: String::new(), pattern: Default::default(), keys: String::new(), custom: String::new() },
            KubeBlockKind::Custom => Self {
                kind,
                output: String::new(),
                input: String::new(),
                input2: String::new(),
                pattern: Default::default(),
                keys: String::new(),
                custom: "  // custom KubeJS recipe code\n  // event.shaped('minecraft:stick', ['A','A'], { A: 'minecraft:oak_planks' })\n".into(),
            },
        }
    }

    fn title(&self) -> &'static str {
        self.kind.label()
    }

    fn to_js(&self) -> String {
        match self.kind {
            KubeBlockKind::Shaped => {
                let mut map_lines = Vec::new();
                for part in self.keys.split(',') {
                    let part = part.trim();
                    if part.is_empty() { continue; }
                    if let Some((k,v)) = part.split_once('=') {
                        let key = k.trim();
                        let val = v.trim();
                        if !key.is_empty() && !val.is_empty() {
                            map_lines.push(format!("    {}: '{}'", key, val));
                        }
                    }
                }
                let map = if map_lines.is_empty() { "    A: 'minecraft:air'".to_string() } else { map_lines.join(",\n") };
                format!(
"  event.shaped('{}', [\n    '{}',\n    '{}',\n    '{}'\n  ], {{\n{}\n  }})",
                    escape_js_single(self.output.trim()),
                    escape_js_single(&self.pattern[0]),
                    escape_js_single(&self.pattern[1]),
                    escape_js_single(&self.pattern[2]),
                    map
                )
            }
            KubeBlockKind::Shapeless => {
                let items: Vec<String> = self.input.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()).map(|s| format!("    '{}'", escape_js_single(s))).collect();
                let items = if items.is_empty() { "    'minecraft:air'".to_string() } else { items.join(",\n") };
                format!("  event.shapeless('{}', [\n{}\n  ])", escape_js_single(self.output.trim()), items)
            }
            KubeBlockKind::Smelting => format!("  event.smelting('{}', '{}')", escape_js_single(self.output.trim()), escape_js_single(self.input.trim())),
            KubeBlockKind::Blasting => format!("  event.blasting('{}', '{}')", escape_js_single(self.output.trim()), escape_js_single(self.input.trim())),
            KubeBlockKind::Smoking => format!("  event.smoking('{}', '{}')", escape_js_single(self.output.trim()), escape_js_single(self.input.trim())),
            KubeBlockKind::CampfireCooking => format!("  event.campfireCooking('{}', '{}')", escape_js_single(self.output.trim()), escape_js_single(self.input.trim())),
            KubeBlockKind::Stonecutting => format!("  event.stonecutting('{}', '{}')", escape_js_single(self.output.trim()), escape_js_single(self.input.trim())),
            KubeBlockKind::SmithingTransform => {
                let mut parts = self.input2.split(',').map(|s| s.trim()).filter(|s| !s.is_empty());
                let base = parts.next().unwrap_or("minecraft:diamond_pickaxe");
                let addition = parts.next().unwrap_or("minecraft:netherite_ingot");
                format!(
                    "  event.smithing('{}', '{}', '{}', '{}')",
                    escape_js_single(self.output.trim()),
                    escape_js_single(self.input.trim()),
                    escape_js_single(base),
                    escape_js_single(addition)
                )
            }
            KubeBlockKind::RemoveOutput => format!("  event.remove({{ output: '{}' }})", escape_js_single(self.output.trim())),
            KubeBlockKind::RemoveInput => format!("  event.remove({{ input: '{}' }})", escape_js_single(self.input.trim())),
            KubeBlockKind::RemoveMod => format!("  event.remove({{ mod: '{}' }})", escape_js_single(self.input.trim())),
            KubeBlockKind::ReplaceInput => format!("  event.replaceInput({{ input: '{}' }}, '{}', '{}')", escape_js_single(self.input.trim()), escape_js_single(self.input.trim()), escape_js_single(self.output.trim())),
            KubeBlockKind::ReplaceOutput => format!("  event.replaceOutput({{ output: '{}' }}, '{}', '{}')", escape_js_single(self.input.trim()), escape_js_single(self.input.trim()), escape_js_single(self.output.trim())),
            KubeBlockKind::Custom => {
                let mut c = self.custom.clone();
                if c.trim().is_empty() {
                    c = "  // custom code".to_string();
                }
                if !c.ends_with('\n') { c.push('\n'); }
                c
            }
        }
    }

    fn validate(&self) -> Vec<String> {
        let mut issues = Vec::new();
        let has_ns = |s: &str| s.contains(':') || s.trim().is_empty();
        match self.kind {
            KubeBlockKind::Shaped => {
                if self.output.trim().is_empty() { issues.push("Output item is empty".into()); }
                if !self.output.contains(':') && !self.output.trim().is_empty() { issues.push("Output should be namespaced (modid:item)".into()); }
                let mut used = std::collections::BTreeSet::new();
                for row in &self.pattern {
                    for ch in row.chars() { if ch != ' ' { used.insert(ch); } }
                }
                if used.is_empty() { issues.push("Pattern is empty".into()); }
                for part in self.keys.split(',') {
                    let part = part.trim();
                    if part.is_empty() { continue; }
                    if let Some((k,v)) = part.split_once('=') {
                        let k = k.trim();
                        let v = v.trim();
                        if k.len() != 1 { issues.push(format!("Key '{}' should be one character", k)); }
                        if !v.contains(':') { issues.push(format!("Key {} value should be namespaced", k)); }
                        used.remove(&k.chars().next().unwrap_or(' '));
                    } else {
                        issues.push(format!("Bad key mapping '{}', expected A=modid:item", part));
                    }
                }
                for missing in used { issues.push(format!("Pattern uses '{}' but no key mapping was provided", missing)); }
            }
            KubeBlockKind::Shapeless => {
                if self.output.trim().is_empty() { issues.push("Output item is empty".into()); }
                if !self.output.contains(':') && !self.output.trim().is_empty() { issues.push("Output should be namespaced (modid:item)".into()); }
                let items: Vec<_> = self.input.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
                if items.is_empty() { issues.push("No input items".into()); }
                for it in items { if !it.contains(':') { issues.push(format!("Input '{}' should be namespaced", it)); } }
            }
            KubeBlockKind::Smelting | KubeBlockKind::Blasting | KubeBlockKind::Smoking | KubeBlockKind::CampfireCooking | KubeBlockKind::Stonecutting => {
                if self.input.trim().is_empty() { issues.push("Input is empty".into()); }
                if self.output.trim().is_empty() { issues.push("Output is empty".into()); }
                if !self.input.trim().is_empty() && !self.input.contains(':') { issues.push("Input should be namespaced".into()); }
                if !self.output.trim().is_empty() && !self.output.contains(':') { issues.push("Output should be namespaced".into()); }
            }
            KubeBlockKind::SmithingTransform => {
                if self.output.trim().is_empty() { issues.push("Result is empty".into()); }
                if self.input.trim().is_empty() { issues.push("Template is empty".into()); }
                let parts: Vec<_> = self.input2.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
                if parts.len() < 2 { issues.push("Need base and addition (comma separated)".into()); }
                for s in [self.output.trim(), self.input.trim()].into_iter().chain(parts.into_iter()) {
                    if !s.is_empty() && !s.contains(':') { issues.push(format!("'{}' should be namespaced", s)); }
                }
            }
            KubeBlockKind::RemoveOutput => { if self.output.trim().is_empty() { issues.push("Output filter is empty".into()); } }
            KubeBlockKind::RemoveInput => { if self.input.trim().is_empty() { issues.push("Input filter is empty".into()); } }
            KubeBlockKind::RemoveMod => { if self.input.trim().is_empty() { issues.push("Mod id is empty".into()); } }
            KubeBlockKind::ReplaceInput | KubeBlockKind::ReplaceOutput => {
                if self.input.trim().is_empty() || self.output.trim().is_empty() { issues.push("Both old and new item ids are required".into()); }
                if !self.input.trim().is_empty() && !self.input.contains(':') { issues.push("Old item should be namespaced".into()); }
                if !self.output.trim().is_empty() && !self.output.contains(':') { issues.push("New item should be namespaced".into()); }
            }
            KubeBlockKind::Custom => { if self.custom.trim().is_empty() { issues.push("Custom block is empty".into()); } }
        }
        let _ = has_ns;
        issues
    }
}

fn escape_js_single(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\'', "\\'")
}

fn default_kube_builder_blocks() -> Vec<KubeBlock> {
    vec![KubeBlock::new(KubeBlockKind::Shaped)]
}

fn generate_kube_script(blocks: &[KubeBlock]) -> String {
    let mut inner = String::new();
    for b in blocks {
        inner.push_str(&b.to_js());
        if !inner.ends_with('\n') { inner.push('\n'); }
        inner.push('\n');
    }
    if inner.trim().is_empty() {
        inner.push_str("  // Add recipe blocks from the builder.\n");
    }
    format!("// Generated/edited by PackBench visual builder\nServerEvents.recipes(event => {{\n{}}})\n", inner)
}

#[derive(Debug, Clone)]
struct KubeDiag {
    line: usize,
    level: &'static str,
    message: String,
}

fn analyze_kube_script(text: &str) -> Vec<KubeDiag> {
    let mut diags = Vec::new();
    let mut stack: Vec<(char, usize)> = Vec::new();
    let mut in_str: Option<char> = None;
    let mut escape = false;
    let mut line = 1usize;
    for ch in text.chars() {
        if ch == '\n' { line += 1; }
        if let Some(q) = in_str {
            if escape { escape = false; continue; }
            if ch == '\\' { escape = true; continue; }
            if ch == q { in_str = None; }
            continue;
        }
        match ch {
            '\'' | '"' | '`' => in_str = Some(ch),
            '(' | '{' | '[' => stack.push((ch, line)),
            ')' => match stack.pop() {
                Some(('(', _)) => {}
                Some((other, l)) => diags.push(KubeDiag { line, level: "error", message: format!("Mismatched ')' (opened '{}' on line {})", other, l) }),
                None => diags.push(KubeDiag { line, level: "error", message: "Unexpected ')'".into() }),
            },
            '}' => match stack.pop() {
                Some(('{', _)) => {}
                Some((other, l)) => diags.push(KubeDiag { line, level: "error", message: format!("Mismatched '}}' (opened '{}' on line {})", other, l) }),
                None => diags.push(KubeDiag { line, level: "error", message: "Unexpected '}'".into() }),
            },
            ']' => match stack.pop() {
                Some(('[', _)) => {}
                Some((other, l)) => diags.push(KubeDiag { line, level: "error", message: format!("Mismatched ']' (opened '{}' on line {})", other, l) }),
                None => diags.push(KubeDiag { line, level: "error", message: "Unexpected ']'".into() }),
            },
            _ => {}
        }
    }
    if let Some(q) = in_str {
        diags.push(KubeDiag { line, level: "error", message: format!("Unclosed string ({})", q) });
    }
    for (ch, l) in stack {
        diags.push(KubeDiag { line: l, level: "error", message: format!("Unclosed '{}'", ch) });
    }
    let lower = text.to_lowercase();
    if !lower.contains("serverevents.recipes") && !lower.contains("serverevents.") && !lower.contains("startupjs") && !lower.contains("clientevents.") && !lower.contains("itemevents.") && !lower.contains("blockevents.") {
        if lower.contains("event.shaped") || lower.contains("event.shapeless") || lower.contains("event.smelting") {
            diags.push(KubeDiag { line: 1, level: "warn", message: "Recipe calls found but no ServerEvents.recipes(...) wrapper detected".into() });
        }
    }
    for (i, raw) in text.lines().enumerate() {
        let t = raw.trim();
        if t.starts_with("event.") {
            diags.push(KubeDiag { line: i + 1, level: "warn", message: "Found 'event.' at top level; did you mean inside a ServerEvents callback?".into() });
        }
    }
    if diags.is_empty() {
        diags.push(KubeDiag { line: 0, level: "ok", message: "No basic syntax issues found.".into() });
    }
    diags
}

#[derive(Debug, Clone)]
struct KubeSnapshot {
    script_text: String,
    script_dirty: bool,
    blocks: Vec<KubeBlock>,
    selected_block: Option<usize>,
    label: String,
    ts: std::time::SystemTime,
}

#[derive(Debug, Clone)]
struct ActionLogEntry {
    ts: std::time::SystemTime,
    message: String,
}

fn format_log_time(ts: std::time::SystemTime) -> String {
    let dur = ts.duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let secs = dur.as_secs() as i64;
    // local-ish simple UTC formatting without extra deps
    let s = secs % 86400;
    let h = (s / 3600) as u32;
    let m = ((s % 3600) / 60) as u32;
    let sec = (s % 60) as u32;
    format!("{:02}:{:02}:{:02} UTC", h, m, sec)
}

#[derive(Debug, Clone)]
enum JsLit {
    Str(String),
    Num(f64),
    Bool(bool),
    Null,
    Array(Vec<JsLit>),
    Object(Vec<(String, JsLit)>),
    Ident(String),
}

fn parse_js_string_at(s: &str, start: usize) -> Option<(String, usize)> {
    let bytes = s.as_bytes();
    let quote = *bytes.get(start)? as char;
    if quote != '\'' && quote != '"' && quote != '`' { return None; }
    let mut i = start + 1;
    let mut out = String::new();
    let mut esc = false;
    while i < s.len() {
        let ch = s[i..].chars().next()?;
        i += ch.len_utf8();
        if esc { out.push(ch); esc = false; continue; }
        if ch == '\\' { esc = true; continue; }
        if ch == quote { return Some((out, i)); }
        out.push(ch);
    }
    None
}

fn skip_ws_comments(s: &str, mut i: usize) -> usize {
    let b = s.as_bytes();
    loop {
        while i < b.len() && (b[i] as char).is_whitespace() { i += 1; }
        if i + 1 < b.len() && b[i] == b'/' && b[i+1] == b'/' {
            while i < b.len() && b[i] != b'\n' { i += 1; }
            continue;
        }
        if i + 1 < b.len() && b[i] == b'/' && b[i+1] == b'*' {
            i += 2;
            while i + 1 < b.len() && !(b[i] == b'*' && b[i+1] == b'/') { i += 1; }
            if i + 1 < b.len() { i += 2; }
            continue;
        }
        break;
    }
    i
}

fn parse_js_lit(s: &str, start: usize) -> Option<(JsLit, usize)> {
    let i = skip_ws_comments(s, start);
    let b = s.as_bytes();
    let ch = *b.get(i)? as char;
    if ch == '\'' || ch == '"' || ch == '`' {
        let (v, j) = parse_js_string_at(s, i)?;
        return Some((JsLit::Str(v), j));
    }
    if ch == '[' {
        let mut j = i + 1;
        let mut items = Vec::new();
        loop {
            j = skip_ws_comments(s, j);
            if j >= b.len() { return Some((JsLit::Array(items), j)); }
            if b[j] as char == ']' { return Some((JsLit::Array(items), j + 1)); }
            let (v, nj) = parse_js_lit(s, j)?;
            items.push(v);
            j = skip_ws_comments(s, nj);
            if j < b.len() && b[j] as char == ',' { j += 1; continue; }
            if j < b.len() && b[j] as char == ']' { return Some((JsLit::Array(items), j + 1)); }
        }
    }
    if ch == '{' {
        let mut j = i + 1;
        let mut map = Vec::new();
        loop {
            j = skip_ws_comments(s, j);
            if j >= b.len() { return Some((JsLit::Object(map), j)); }
            if b[j] as char == '}' { return Some((JsLit::Object(map), j + 1)); }
            // key
            let key: String;
            let c = b[j] as char;
            if c == '\'' || c == '"' || c == '`' {
                let (k, nj) = parse_js_string_at(s, j)?; key = k; j = nj;
            } else {
                let startk = j;
                while j < b.len() {
                    let cc = b[j] as char;
                    if cc.is_alphanumeric() || cc == '_' || cc == '$' || cc == '-' || cc == ':' { j += 1; } else { break; }
                }
                if j == startk { j += 1; continue; }
                key = s[startk..j].to_string();
            }
            j = skip_ws_comments(s, j);
            if j < b.len() && b[j] as char == ':' { j += 1; }
            let (v, nj) = parse_js_lit(s, j)?;
            map.push((key, v));
            j = skip_ws_comments(s, nj);
            if j < b.len() && b[j] as char == ',' { j += 1; continue; }
            if j < b.len() && b[j] as char == '}' { return Some((JsLit::Object(map), j + 1)); }
        }
    }
    if ch == '-' || ch.is_ascii_digit() {
        let mut j = i;
        if ch == '-' { j += 1; }
        while j < b.len() {
            let c = b[j] as char;
            if c.is_ascii_digit() || c == '.' { j += 1; } else { break; }
        }
        if let Ok(n) = s[i..j].parse::<f64>() { return Some((JsLit::Num(n), j)); }
    }
    if s[i..].starts_with("true") { return Some((JsLit::Bool(true), i + 4)); }
    if s[i..].starts_with("false") { return Some((JsLit::Bool(false), i + 5)); }
    if s[i..].starts_with("null") { return Some((JsLit::Null, i + 4)); }
    // identifier
    if ch.is_alphabetic() || ch == '_' || ch == '$' {
        let mut j = i + 1;
        while j < b.len() {
            let c = b[j] as char;
            if c.is_alphanumeric() || c == '_' || c == '$' || c == '.' { j += 1; } else { break; }
        }
        return Some((JsLit::Ident(s[i..j].to_string()), j));
    }
    None
}

fn js_lit_to_string(v: &JsLit) -> Option<String> {
    match v {
        JsLit::Str(s) => Some(s.clone()),
        JsLit::Ident(s) => Some(s.clone()),
        JsLit::Num(n) => {
            if (*n - n.round()).abs() < 0.000001 { Some(format!("{}", *n as i64)) } else { Some(n.to_string()) }
        }
        JsLit::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn parse_js_args(args_src: &str) -> Vec<JsLit> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < args_src.len() {
        i = skip_ws_comments(args_src, i);
        if i >= args_src.len() { break; }
        if args_src.as_bytes()[i] as char == ',' { i += 1; continue; }
        if let Some((v, j)) = parse_js_lit(args_src, i) {
            out.push(v);
            i = j;
        } else {
            i += args_src[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
        }
    }
    out
}

fn find_matching_paren(s: &str, open_idx: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    if *bytes.get(open_idx)? as char != '(' { return None; }
    let mut depth = 0i32;
    let mut i = open_idx;
    let mut in_str: Option<char> = None;
    let mut esc = false;
    while i < bytes.len() {
        let ch = s[i..].chars().next()?;
        let ch_len = ch.len_utf8();
        if let Some(q) = in_str {
            if esc { esc = false; i += ch_len; continue; }
            if ch == '\\' { esc = true; i += ch_len; continue; }
            if ch == q { in_str = None; }
            i += ch_len; continue;
        }
        match ch {
            '\'' | '"' | '`' => in_str = Some(ch),
            '(' => depth += 1,
            ')' => { depth -= 1; if depth == 0 { return Some(i); } }
            _ => {}
        }
        i += ch_len;
    }
    None
}

fn parse_recipe_blocks_from_script(text: &str) -> Vec<KubeBlock> {
    let mut blocks = Vec::new();
    // detect common event param names
    let mut event_names: Vec<String> = vec!["event".into(), "e".into(), "allthemods".into()];
    // very light detection: ServerEvents.recipes(name => ...)
    let lower = text.to_lowercase();
    if let Some(pos) = lower.find("serverevents.recipes") {
        let after = &text[pos..];
        if let Some(lp) = after.find('(') {
            let inside = &after[lp+1..];
            let trimmed = inside.trim_start();
            let mut name = String::new();
            for ch in trimmed.chars() {
                if ch.is_alphabetic() || ch == '_' || ch == '$' || (!name.is_empty() && ch.is_ascii_digit()) { name.push(ch); }
                else { break; }
            }
            if !name.is_empty() && !event_names.contains(&name) {
                event_names.insert(0, name);
            }
        }
    }

    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let ch = text[i..].chars().next().unwrap_or('\0');
        if !(ch.is_alphabetic() || ch == '_' || ch == '$') { i += ch.len_utf8(); continue; }
        let start = i;
        i += ch.len_utf8();
        while i < bytes.len() {
            let c = text[i..].chars().next().unwrap_or('\0');
            if c.is_alphanumeric() || c == '_' || c == '$' || c == '.' { i += c.len_utf8(); } else { break; }
        }
        let ident = &text[start..i];
        // match eventName.method( or name.recipes.<type>(...)
        let mut matched_method: Option<String> = None;
        for en in &event_names {
            let prefix = format!("{}.", en);
            if ident.starts_with(&prefix) {
                let m = &ident[prefix.len()..];
                // support recipes.gtceu.foo.bar not parsed as known simple; but handle direct methods
                matched_method = Some(m.to_string());
                break;
            }
        }
        let Some(method) = matched_method else { continue; };
        let j = skip_ws_comments(text, i);
        if j >= bytes.len() || bytes[j] as char != '(' { continue; }
        let Some(end_paren) = find_matching_paren(text, j) else { continue; };
        let args_src = &text[j+1..end_paren];
        let args = parse_js_args(args_src);

        let block = match method.as_str() {
            "shaped" => {
                let output = args.get(0).and_then(js_lit_to_string).unwrap_or_default();
                let mut pattern = [String::new(), String::new(), String::new()];
                if let Some(JsLit::Array(arr)) = args.get(1) {
                    for (idx, v) in arr.iter().take(3).enumerate() { pattern[idx] = js_lit_to_string(v).unwrap_or_default(); }
                }
                let mut keys: Vec<String> = Vec::new();
                if let Some(JsLit::Object(map)) = args.get(2) {
                    for (k,v) in map { if let Some(vs) = js_lit_to_string(v) { keys.push(format!("{}={}", k, vs)); } }
                }
                Some(KubeBlock { kind: KubeBlockKind::Shaped, output, input: String::new(), input2: String::new(), pattern, keys: keys.join(","), custom: String::new() })
            }
            "shapeless" => {
                let output = args.get(0).and_then(js_lit_to_string).unwrap_or_default();
                let mut inputs: Vec<String> = Vec::new();
                if let Some(JsLit::Array(arr)) = args.get(1) {
                    for v in arr { if let Some(s) = js_lit_to_string(v) { inputs.push(s); } }
                }
                Some(KubeBlock { kind: KubeBlockKind::Shapeless, output, input: inputs.join(","), input2: String::new(), pattern: Default::default(), keys: String::new(), custom: String::new() })
            }
            "smelting" => Some(KubeBlock { kind: KubeBlockKind::Smelting, output: args.get(0).and_then(js_lit_to_string).unwrap_or_default(), input: args.get(1).and_then(js_lit_to_string).unwrap_or_default(), input2: String::new(), pattern: Default::default(), keys: String::new(), custom: String::new() }),
            "blasting" => Some(KubeBlock { kind: KubeBlockKind::Blasting, output: args.get(0).and_then(js_lit_to_string).unwrap_or_default(), input: args.get(1).and_then(js_lit_to_string).unwrap_or_default(), input2: String::new(), pattern: Default::default(), keys: String::new(), custom: String::new() }),
            "smoking" => Some(KubeBlock { kind: KubeBlockKind::Smoking, output: args.get(0).and_then(js_lit_to_string).unwrap_or_default(), input: args.get(1).and_then(js_lit_to_string).unwrap_or_default(), input2: String::new(), pattern: Default::default(), keys: String::new(), custom: String::new() }),
            "campfireCooking" | "campfire_cooking" => Some(KubeBlock { kind: KubeBlockKind::CampfireCooking, output: args.get(0).and_then(js_lit_to_string).unwrap_or_default(), input: args.get(1).and_then(js_lit_to_string).unwrap_or_default(), input2: String::new(), pattern: Default::default(), keys: String::new(), custom: String::new() }),
            "stonecutting" => Some(KubeBlock { kind: KubeBlockKind::Stonecutting, output: args.get(0).and_then(js_lit_to_string).unwrap_or_default(), input: args.get(1).and_then(js_lit_to_string).unwrap_or_default(), input2: String::new(), pattern: Default::default(), keys: String::new(), custom: String::new() }),
            "smithing" => {
                let output = args.get(0).and_then(js_lit_to_string).unwrap_or_default();
                let template = args.get(1).and_then(js_lit_to_string).unwrap_or_default();
                let base = args.get(2).and_then(js_lit_to_string).unwrap_or_default();
                let addition = args.get(3).and_then(js_lit_to_string).unwrap_or_default();
                let input2 = [base, addition].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(",");
                Some(KubeBlock { kind: KubeBlockKind::SmithingTransform, output, input: template, input2, pattern: Default::default(), keys: String::new(), custom: String::new() })
            }
            "remove" => {
                // event.remove({output:'x'}) or {id:'x'} or {mod:'x'} or {input:'x'}
                if let Some(JsLit::Object(map)) = args.get(0) {
                    let get = |name: &str| map.iter().find(|(k,_)| k == name).and_then(|(_,v)| js_lit_to_string(v));
                    if let Some(v) = get("output") { Some(KubeBlock { kind: KubeBlockKind::RemoveOutput, output: v, input: String::new(), input2: String::new(), pattern: Default::default(), keys: String::new(), custom: String::new() }) }
                    else if let Some(v) = get("input") { Some(KubeBlock { kind: KubeBlockKind::RemoveInput, output: String::new(), input: v, input2: String::new(), pattern: Default::default(), keys: String::new(), custom: String::new() }) }
                    else if let Some(v) = get("mod") { Some(KubeBlock { kind: KubeBlockKind::RemoveMod, output: String::new(), input: v, input2: String::new(), pattern: Default::default(), keys: String::new(), custom: String::new() }) }
                    else { Some(KubeBlock { kind: KubeBlockKind::Custom, output: String::new(), input: String::new(), input2: String::new(), pattern: Default::default(), keys: String::new(), custom: format!("  {}.remove({})", event_names.get(0).cloned().unwrap_or_else(|| "event".into()), args_src.trim()) }) }
                } else {
                    Some(KubeBlock { kind: KubeBlockKind::Custom, output: String::new(), input: String::new(), input2: String::new(), pattern: Default::default(), keys: String::new(), custom: format!("  {}.remove({})", event_names.get(0).cloned().unwrap_or_else(|| "event".into()), args_src.trim()) })
                }
            }
            "replaceInput" => {
                // common: event.replaceInput({input:'old'}, 'old', 'new') OR ({}, 'old','new')
                let old = args.get(1).and_then(js_lit_to_string).or_else(|| args.get(0).and_then(|v| if let JsLit::Object(m)=v { m.iter().find(|(k,_)|k=="input").and_then(|(_,v)|js_lit_to_string(v)) } else { None })).unwrap_or_default();
                let newv = args.get(2).and_then(js_lit_to_string).unwrap_or_default();
                Some(KubeBlock { kind: KubeBlockKind::ReplaceInput, output: newv, input: old, input2: String::new(), pattern: Default::default(), keys: String::new(), custom: String::new() })
            }
            "replaceOutput" => {
                let old = args.get(1).and_then(js_lit_to_string).or_else(|| args.get(0).and_then(|v| if let JsLit::Object(m)=v { m.iter().find(|(k,_)|k=="output").and_then(|(_,v)|js_lit_to_string(v)) } else { None })).unwrap_or_default();
                let newv = args.get(2).and_then(js_lit_to_string).unwrap_or_default();
                Some(KubeBlock { kind: KubeBlockKind::ReplaceOutput, output: newv, input: old, input2: String::new(), pattern: Default::default(), keys: String::new(), custom: String::new() })
            }
            _ => {
                // skip internal/non-recipe chains by default; capture obvious recipe-like calls as custom
                let m = method.as_str();
                let recipe_like = m.contains("recipes.") || m.ends_with("shaped") || m.ends_with("shapeless") || m.ends_with("smelting") || m.contains("cutting") || m.contains("press") || m.contains("mix") || m.contains("crush") || m.contains("milling");
                if recipe_like || m == "custom" || m == "recipetype" {
                    let mut call = format!("  {}.{}({})", event_names.get(0).cloned().unwrap_or_else(|| "event".into()), m, args_src.trim());
                    // keep any chained .id(...) that immediately follows
                    let tail = &text[end_paren+1..];
                    let tail_trim = tail.trim_start();
                    if tail_trim.starts_with(".id(") {
                        if let Some(lp) = tail.find('(') {
                            let abs_lp = end_paren + 1 + lp;
                            if let Some(ep) = find_matching_paren(text, abs_lp) {
                                call.push_str(&text[end_paren+1..=ep]);
                            }
                        }
                    }
                    Some(KubeBlock { kind: KubeBlockKind::Custom, output: String::new(), input: String::new(), input2: String::new(), pattern: Default::default(), keys: String::new(), custom: call })
                } else {
                    None
                }
            }
        };
        if let Some(b) = block { blocks.push(b); }
        i = end_paren + 1;
    }
    blocks
}

fn kubejs_syntax_layouter(ui: &egui::Ui, text: &str, _wrap_width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::default();
    let font = egui::TextFormat::simple(egui::FontId::monospace(13.0), ui.visuals().text_color());
    let comment = egui::TextFormat::simple(egui::FontId::monospace(13.0), egui::Color32::from_rgb(120, 170, 120));
    let stringc = egui::TextFormat::simple(egui::FontId::monospace(13.0), egui::Color32::from_rgb(220, 190, 120));
    let keyw = egui::TextFormat::simple(egui::FontId::monospace(13.0), egui::Color32::from_rgb(120, 180, 255));
    let numc = egui::TextFormat::simple(egui::FontId::monospace(13.0), egui::Color32::from_rgb(200, 160, 255));
    let callc = egui::TextFormat::simple(egui::FontId::monospace(13.0), egui::Color32::from_rgb(255, 220, 140));

    let keywords = ["function","const","let","var","return","if","else","for","while","true","false","null","undefined","new","this"];
    let mut i = 0usize;
    let bytes = text.as_bytes();
    while i < bytes.len() {
        // comment //
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i+1] == b'/' {
            let start = i;
            while i < bytes.len() && bytes[i] != b'\n' { i += 1; }
            job.append(&text[start..i], 0.0, comment.clone());
            continue;
        }
        // strings
        if bytes[i] == b'\'' || bytes[i] == b'"' || bytes[i] == b'`' {
            let quote = bytes[i] as char;
            let start = i;
            i += 1;
            let mut esc = false;
            while i < bytes.len() {
                let ch = text[i..].chars().next().unwrap_or('\0');
                let ch_len = ch.len_utf8();
                if esc { esc = false; i += ch_len; continue; }
                if ch == '\\' { esc = true; i += ch_len; continue; }
                i += ch_len;
                if ch == quote { break; }
                if quote != '`' && ch == '\n' { break; }
            }
            job.append(&text[start..i], 0.0, stringc.clone());
            continue;
        }
        // number
        let ch = text[i..].chars().next().unwrap_or('\0');
        if ch.is_ascii_digit() {
            let start = i;
            i += ch.len_utf8();
            while i < bytes.len() {
                let c = text[i..].chars().next().unwrap_or('\0');
                if c.is_ascii_alphanumeric() || c == '.' || c == '_' { i += c.len_utf8(); } else { break; }
            }
            job.append(&text[start..i], 0.0, numc.clone());
            continue;
        }
        // identifier / keyword
        if ch.is_alphabetic() || ch == '_' || ch == '$' {
            let start = i;
            i += ch.len_utf8();
            while i < bytes.len() {
                let c = text[i..].chars().next().unwrap_or('\0');
                if c.is_alphanumeric() || c == '_' || c == '$' { i += c.len_utf8(); } else { break; }
            }
            let token = &text[start..i];
            let mut j = i;
            while j < bytes.len() && bytes[j] == b' ' { j += 1; }
            let is_call = j < bytes.len() && bytes[j] == b'(';
            if keywords.contains(&token) {
                job.append(token, 0.0, keyw.clone());
            } else if is_call || token.starts_with("ServerEvents") || token.starts_with("StartupEvents") || token.starts_with("ClientEvents") {
                job.append(token, 0.0, callc.clone());
            } else {
                job.append(token, 0.0, font.clone());
            }
            continue;
        }
        // other
        let len = ch.len_utf8();
        job.append(&text[i..i+len], 0.0, font.clone());
        i += len;
    }
    ui.fonts(|f| f.layout_job(job))
}

pub struct PackBenchApp {
    tab: Tab,
    theme: ThemeMode,
    modpack_path_input: String,
    modpack: Option<Modpack>,
    status: String,

    // Instances
    instance_library: InstanceLibrary,
    scanned_instances: Vec<SavedInstance>,
    new_folder_input: String,

    // KubeJS
    kube_project: Option<KubeJsProject>,
    selected_script: Option<usize>,
    script_text: String,
    script_dirty: bool,
    script_filter: String,
    script_kind_filter: Option<ScriptKind>,
    new_script_name: String,
    new_script_kind: ScriptKind,
    show_kubejs_code: bool,
    kube_builder_blocks: Vec<KubeBlock>,
    kube_selected_block: Option<usize>,
    kube_builder_output: String,
    kube_undo: Vec<KubeSnapshot>,
    kube_redo: Vec<KubeSnapshot>,
    kube_action_log: Vec<ActionLogEntry>,
    kube_history_limit: usize,
    kube_log_retention_minutes: u64,
    kube_last_edit_at: Option<std::time::Instant>,
    kube_pending_snapshot_label: Option<String>,
    kube_last_snapshot_text: String,
    kube_last_snapshot_blocks: String,
    ui: UiVisibility,

    // Quests
    quest_files: Vec<QuestFile>,
    selected_quest_file: Option<usize>,
    selected_quest: Option<usize>,
    quest_filter: String,
    quest_editor_raw: String,
    quest_editor_dirty: bool,
    quest_message: String,
    quest_edit_mode: QuestEditMode,
    show_code_editor: bool,
    show_quest_map: bool,
    selected_task: Option<usize>,
    selected_reward: Option<usize>,
    selected_reward_table_entry: Option<usize>,
    allow_lang_key_overwrite: bool,

    // Mods
    mod_entries: Vec<ModEntry>,
    jar_mods: Vec<JarModInfo>,
    mod_filter: String,
    show_jars: bool,

    // Item/mod index
    mod_index: ModIndex,
    mod_sort: ModSort,
    mod_sort_desc: bool,
    mod_detail_id: Option<String>,
    mod_detail_filter: String,
    mod_detail_tab: String,
    selected_mod_id: Option<String>,
    selected_mod_namespace: Option<String>,
    item_filter: String,
    group_by_namespace: bool,
    mod_scan_db: Option<ModCacheDb>,
    mod_scan_status: String,
    db_rows: Vec<crate::modpack::db::CachedScanRow>,
    db_stats: crate::modpack::db::DbStats,
    db_filter: String,
    db_status: String,

    // Quest art assets
    quest_asset_filter: String,
    app_state: AppState,
    icon_texture_cache: std::collections::HashMap<String, Option<PathBuf>>,
    icon_jobs_queued: std::collections::HashSet<String>,
    icon_rx: Option<std::sync::mpsc::Receiver<(String, Option<PathBuf>)>>,
    icon_loading_total: usize,
    icon_loading_done: usize,
    is_loading_modpack: bool,
    selected_quest_image: Option<usize>,

    // Pack tools (FancyMenu / Discord RPC / BisectHosting)
    pack_tool_status: String,
    sdrp_path: String,
    sdrp_text: String,
    sdrp_dirty: bool,
    bhmenu_path: String,
    bhmenu_partner_id: String,
    bhmenu_pack_id: String,
    bhmenu_raw_text: String,
    bhmenu_dirty: bool,
    fancymenu_files: Vec<PathBuf>,
    selected_fancymenu_file: Option<usize>,
    fancymenu_file_text: String,
    fancymenu_file_dirty: bool,
}


#[derive(Debug, Clone)]
struct QuestMapImage {
    index: usize,
    path: String,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    rotation: f64,
    order: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct UiVisibility {
    pub dashboard_summary: bool,
    pub dashboard_instances: bool,
    pub dashboard_defaults: bool,
    pub dashboard_folders: bool,
    pub dashboard_scanned: bool,
    pub kube_browser: bool,
    pub kube_editor: bool,
    pub kube_builder: bool,
    pub kube_checker: bool,
    pub kube_history: bool,
    pub quests_browser: bool,
    pub quests_editor: bool,
    pub quests_assets: bool,
    pub mods_browser: bool,
    pub mods_jars: bool,
    pub items_browser: bool,
    pub pack_bisect: bool,
    pub pack_sdrp: bool,
    pub pack_fancymenu: bool,
}

impl UiVisibility {
    fn default_on() -> Self {
        Self {
            dashboard_summary: true,
            dashboard_instances: true,
            dashboard_defaults: true,
            dashboard_folders: true,
            dashboard_scanned: true,
            kube_browser: true,
            kube_editor: true,
            kube_builder: true,
            kube_checker: true,
            kube_history: true,
            quests_browser: true,
            quests_editor: true,
            quests_assets: true,
            mods_browser: true,
            mods_jars: true,
            items_browser: true,
            pack_bisect: true,
            pack_sdrp: true,
            pack_fancymenu: true,
        }
    }
}
impl PackBenchApp {
    pub fn new(_cc: &eframe::CreationContext<'_>, modpack_path: Option<PathBuf>) -> Self {
        let app_state = AppState::load();
        let mut app = Self {
            tab: Tab::Dashboard,
            theme: ThemeMode::Dark,
            modpack_path_input: modpack_path
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default(),
            modpack: None,
            status: "Point at a modpack instance folder to begin.".to_string(),
            instance_library: InstanceLibrary::load(),
            scanned_instances: Vec::new(),
            new_folder_input: String::new(),
            kube_project: None,
            selected_script: None,
            script_text: String::new(),
            script_dirty: false,
            script_filter: String::new(),
            script_kind_filter: None,
            new_script_name: String::new(),
            new_script_kind: ScriptKind::Server,
            show_kubejs_code: false,
            kube_builder_blocks: default_kube_builder_blocks(),
            kube_selected_block: None,
            kube_builder_output: String::new(),
            kube_undo: Vec::new(),
            kube_redo: Vec::new(),
            kube_action_log: Vec::new(),
            kube_history_limit: 100,
            kube_log_retention_minutes: 120,
            kube_last_edit_at: None,
            kube_pending_snapshot_label: None,
            kube_last_snapshot_text: String::new(),
            kube_last_snapshot_blocks: String::new(),
            ui: UiVisibility::default_on(),
            quest_files: Vec::new(),
            selected_quest_file: None,
            selected_quest: None,
            quest_filter: String::new(),
            quest_editor_raw: String::new(),
            quest_editor_dirty: false,
            quest_message: String::new(),
            quest_edit_mode: QuestEditMode::Visual,
            show_code_editor: false,
            show_quest_map: true,
            selected_task: None,
            selected_reward: None,
            selected_reward_table_entry: None,
            allow_lang_key_overwrite: false,
            mod_entries: Vec::new(),
            jar_mods: Vec::new(),
            mod_filter: String::new(),
            show_jars: false,
            mod_index: ModIndex::default(),
            mod_sort: ModSort::Name,
            mod_sort_desc: false,
            mod_detail_id: None,
            mod_detail_filter: String::new(),
            mod_detail_tab: "items".to_string(),
            selected_mod_id: None,
            selected_mod_namespace: None,
            item_filter: String::new(),
            group_by_namespace: true,
            mod_scan_db: {
                let p = app_state.mod_db_path.trim().to_string();
                if p.is_empty() { ModCacheDb::open_default().ok() } else { ModCacheDb::open_path(std::path::PathBuf::from(p)).ok() }
            },
            mod_scan_status: String::new(),
            db_rows: Vec::new(),
            db_stats: crate::modpack::db::DbStats::default(),
            db_filter: String::new(),
            db_status: String::new(),
            quest_asset_filter: String::new(),
            app_state,
            icon_texture_cache: std::collections::HashMap::new(),
            icon_jobs_queued: std::collections::HashSet::new(),
            icon_rx: None,
            icon_loading_total: 0,
            icon_loading_done: 0,
            is_loading_modpack: false,
            selected_quest_image: None,

            pack_tool_status: String::new(),
            sdrp_path: String::new(),
            sdrp_text: String::new(),
            sdrp_dirty: false,
            bhmenu_path: String::new(),
            bhmenu_partner_id: String::new(),
            bhmenu_pack_id: String::new(),
            bhmenu_raw_text: String::new(),
            bhmenu_dirty: false,
            fancymenu_files: Vec::new(),
            selected_fancymenu_file: None,
            fancymenu_file_text: String::new(),
            fancymenu_file_dirty: false,
        };

        app.refresh_scanned_instances();
        if let Some(p) = modpack_path {
            let _ = app.load_modpack(&p);
        } else if app.app_state.resume_last_project && !app.app_state.last_modpack_path.trim().is_empty() {
            let p = PathBuf::from(app.app_state.last_modpack_path.trim());
            if p.exists() {
                app.modpack_path_input = app.app_state.last_modpack_path.clone();
                let _ = app.load_modpack(&p);
            }
        }
        app
    }

    fn load_modpack(&mut self, path: &Path) -> Result<()> {
        self.is_loading_modpack = true;
        self.status = format!("Loading modpack: {} ...", path.display());
        let res = (|| -> Result<()> {
            let mp = Modpack::discover(path).context("discover modpack")?;
            self.status = format!("Loaded modpack: {}", mp.name());

            // kubejs
            self.kube_project = mp.kubejs.as_ref().map(|p| scan_kubejs(p).unwrap_or_else(|_| KubeJsProject { root: p.clone(), scripts: vec![] }));
            self.selected_script = None;
            self.script_text.clear();
            self.script_dirty = false;

            // quests
            self.quest_files = mp.ftbquests.as_ref()
                .map(|p| load_quests_dir(p).unwrap_or_default())
                .unwrap_or_default();
            // default to first chapter
            self.selected_quest_file = self.quest_files.iter().position(|f| f.kind == QuestFileKind::Chapter).or(if self.quest_files.is_empty(){None}else{Some(0)});
            self.selected_quest = None;
            self.selected_task = None;
            self.selected_reward = None;
            self.selected_quest_image = None;
            self.quest_editor_raw.clear();
            self.quest_editor_dirty = false;
            self.reload_selected_quest_editor();

            // mods
            self.mod_entries = mp.modlist_html.as_ref()
                .and_then(|p| parse_modlist_html(p).ok())
                .unwrap_or_default();
            self.jar_mods = mp.mods_dir.as_ref()
                .and_then(|p| scan_mods_dir(p).ok())
                .unwrap_or_default();
            self.mod_index = ModIndex::build(&self.mod_entries, &self.jar_mods, mp.kubejs.as_deref());
            self.selected_mod_id = None;
            self.item_filter.clear();
            self.icon_texture_cache.clear();
            self.icon_jobs_queued.clear();
            self.icon_loading_total = 0;
            self.icon_loading_done = 0;
            self.enrich_mod_index_from_cache(false);

            self.modpack = Some(mp.clone());
            self.app_state.last_modpack_path = self.modpack_path_input.trim().trim_matches('"').to_string();
            if self.app_state.last_modpack_path.is_empty() {
                self.app_state.last_modpack_path = mp.root.display().to_string();
            }
            let _ = self.app_state.save();
            self.refresh_pack_tools(&mp);
            self.kickoff_icon_preload();
            Ok(())
        })();
        self.is_loading_modpack = false;
        res
    }

    fn enrich_mod_index_from_cache(&mut self, force_scan_missing: bool) {
        let db_path = self.mod_scan_db.as_ref().map(|d| d.path.display().to_string()).unwrap_or_else(|| "(no db)".to_string());
        let mut scans: Vec<crate::modpack::db::CachedJarScan> = Vec::new();
        let mut scanned = 0usize;
        let mut cached = 0usize;
        let mut errors = 0usize;

        let jar_mods = self.jar_mods.clone();
        if let Some(db) = self.mod_scan_db.as_ref() {
            for jar in &jar_mods {
                let mod_id = jar.mod_id.clone().or_else(|| jar.name.clone()).unwrap_or_else(|| jar.jar_path.file_stem().and_then(|s| s.to_str()).unwrap_or("unknown").to_string());
                let fp = match crate::modpack::db::ModCacheDb::fingerprint_for_path(&jar.jar_path) {
                    Ok(v) => v,
                    Err(_) => { errors += 1; continue; }
                };
                let mut scan = match db.get_cached_scan(&fp) {
                    Ok(Some(v)) => { cached += 1; v }
                    Ok(None) if force_scan_missing => {
                        match crate::modpack::jar_scan::scan_jar_contents(&jar.jar_path, &mod_id) {
                            Ok(mut v) => { if v.mod_id.is_empty() { v.mod_id = mod_id.clone(); } if db.store_scan(&fp, &jar.jar_path, jar, &v).is_err() { errors += 1; } scanned += 1; v }
                            Err(_) => { errors += 1; continue; }
                        }
                    }
                    Ok(None) => continue,
                    Err(_) => { errors += 1; continue; }
                };
                if scan.mod_id.is_empty() { scan.mod_id = mod_id.clone(); }
                scans.push(scan);
            }
        } else {
            self.mod_scan_status = "Cache DB unavailable.".into();
            return;
        }

        for scan in &scans { self.apply_cached_scan_to_index(scan); }
        self.mod_index.rebuild_from_current();
        self.mod_scan_status = format!("Mod cache: {} from cache, {} scanned now, {} errors. DB: {}", cached, scanned, errors, db_path);
    }

    fn force_rescan_selected_mod(&mut self) {
        let Some(sel) = self.mod_detail_id.clone().or(self.selected_mod_id.clone()) else {
            self.mod_scan_status = "Select a mod first (Details/Open items).".into();
            return;
        };
        let target = sel.to_lowercase();
        let mut did = false;
        let mut scans: Vec<crate::modpack::db::CachedJarScan> = Vec::new();
        let mut err: Option<String> = None;
        let jar_mods = self.jar_mods.clone();

        if let Some(db) = self.mod_scan_db.as_ref() {
            for jar in &jar_mods {
                let mod_id = jar.mod_id.clone().or_else(|| jar.name.clone()).unwrap_or_default().to_lowercase();
                let jar_name = jar.jar_path.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
                if mod_id != target && !mod_id.contains(&target) && !jar_name.contains(&target) { continue; }
                let fp = match crate::modpack::db::ModCacheDb::fingerprint_for_path(&jar.jar_path) {
                    Ok(v) => v, Err(_) => continue
                };
                match crate::modpack::jar_scan::scan_jar_contents(&jar.jar_path, &jar.mod_id.clone().unwrap_or_else(|| sel.clone())) {
                    Ok(mut scan) => {
                        if scan.mod_id.is_empty() { scan.mod_id = sel.clone(); }
                        let _ = db.store_scan(&fp, &jar.jar_path, jar, &scan);
                        scans.push(scan);
                        did = true;
                    }
                    Err(e) => { err = Some(format!("Rescan failed for {}: {e:#}", jar.jar_path.display())); break; }
                }
            }
        } else {
            self.mod_scan_status = "Cache DB unavailable.".into();
            return;
        }

        if let Some(e) = err { self.mod_scan_status = e; return; }
        for scan in &scans { self.apply_cached_scan_to_index(scan); }
        if did {
            self.mod_index.rebuild_from_current();
            self.mod_scan_status = format!("Force rescanned mod '{}' and updated cache.", sel);
        } else {
            self.mod_scan_status = format!("No matching jar found for '{}'.", sel);
        }
    }

    fn apply_cached_scan_to_index(&mut self, scan: &crate::modpack::db::CachedJarScan) {
        let mod_id = if scan.mod_id.is_empty() { "unknown".to_string() } else { scan.mod_id.clone() };
        self.mod_index.namespaces_seen.insert(mod_id.clone());
        let entry = self.mod_index.items_by_mod.entry(mod_id.clone()).or_default();
        for id in &scan.item_ids { entry.insert(id.clone()); }
        for (id, name) in &scan.item_names { self.mod_index.item_names.insert(id.clone(), name.clone()); }
        for (id, paths) in &scan.item_assets {
            let e = self.mod_index.item_assets.entry(id.clone()).or_default();
            for p in paths { if !e.iter().any(|x| x == p) { e.push(p.clone()); } }
        }
        // ensure mod record exists
        if !self.mod_index.by_mod_id.contains_key(&mod_id.to_lowercase()) {
            self.mod_index.mods.push(crate::modpack::index::ModRecord {
                mod_id: mod_id.clone(),
                name: scan.name.clone().unwrap_or_else(|| mod_id.clone()),
                version: scan.version.clone(),
                source: crate::modpack::index::ModSource::Jar,
                ..Default::default()
            });
        }
    }

    fn persist_instance_library(&mut self) {
        if let Err(e) = self.instance_library.save() {
            self.status = format!("Failed to save instance library: {e:#}");
        }
    }

    fn refresh_scanned_instances(&mut self) {
        let mut seen = std::collections::BTreeSet::new();
        let mut out = Vec::new();
        let folders = self.instance_library.folders.clone();
        for folder in folders {
            for inst in instances::scan_folder(&folder) {
                let key = inst.path.trim().to_string();
                if seen.insert(key.clone()) {
                    out.push(inst);
                }
            }
        }
        out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.path.cmp(&b.path)));
        self.scanned_instances = out;
    }

    fn open_instance_path(&mut self, path: &str) {
        let p = PathBuf::from(path.trim());
        self.modpack_path_input = path.trim().to_string();
        match self.load_modpack(&p) {
            Ok(_) => {}
            Err(e) => self.status = format!("Failed to load: {e:#}"),
        }
    }

    fn save_current_as_instance(&mut self) {
        let raw = self.modpack_path_input.trim().trim_matches('"').to_string();
        if raw.is_empty() {
            self.status = "Enter or load an instance path first.".into();
            return;
        }
        let p = PathBuf::from(&raw);
        if !p.exists() {
            self.status = format!("Path does not exist: {}", raw);
            return;
        }
        let name = if let Some(mp) = &self.modpack {
            if mp.root == p || mp.minecraft == p {
                mp.name()
            } else {
                instances::instance_name(&p)
            }
        } else {
            instances::instance_name(&p)
        };
        let added = self.instance_library.add_saved(name.clone(), raw.clone());
        self.persist_instance_library();
        self.status = if added {
            format!("Saved instance: {}", name)
        } else {
            format!("Updated saved instance: {}", name)
        };
    }

    fn pick_and_add_folder(&mut self) {
        if let Some(folder) = rfd::FileDialog::new().pick_folder() {
            let path = folder.display().to_string();
            let added = self.instance_library.add_folder(path.clone());
            self.refresh_scanned_instances();
            self.persist_instance_library();
            let count = instances::scan_folder(&path).len();
            self.status = if added {
                format!("Added folder ({} instance(s) found): {}", count, path)
            } else {
                format!("Folder already saved ({} instance(s) found): {}", count, path)
            };
        }
    }

    fn add_folder_from_input(&mut self) {
        let raw = self.new_folder_input.trim().trim_matches('"').to_string();
        if raw.is_empty() {
            self.status = "Enter a folder path first.".into();
            return;
        }
        let p = PathBuf::from(&raw);
        if !p.is_dir() {
            self.status = format!("Not a folder: {}", raw);
            return;
        }
        let added = self.instance_library.add_folder(raw.clone());
        self.refresh_scanned_instances();
        self.persist_instance_library();
        let count = instances::scan_folder(&raw).len();
        self.new_folder_input.clear();
        self.status = if added {
            format!("Added folder ({} instance(s) found): {}", count, raw)
        } else {
            format!("Folder already saved ({} instance(s) found): {}", count, raw)
        };
    }

    fn pick_modpack_folder(&mut self) {
        if let Some(folder) = rfd::FileDialog::new().pick_folder() {
            self.modpack_path_input = folder.display().to_string();
            match self.load_modpack(&folder) {
                Ok(_) => {}
                Err(e) => self.status = format!("Failed to load modpack: {e:#}"),
            }
        }
    }

    fn selected_script_path(&self) -> Option<PathBuf> {
        let proj = self.kube_project.as_ref()?;
        let idx = self.selected_script?;
        proj.scripts.get(idx).map(|s| s.path.clone())
    }

    fn save_current_script(&mut self) {
        let Some(path) = self.selected_script_path() else { self.status = "No script selected.".into(); return; };
        match std::fs::write(&path, &self.script_text) {
            Ok(_) => { self.script_dirty = false; self.status = format!("Saved {}", path.display()); }
            Err(e) => { self.status = format!("Save failed: {e}"); }
        }
    }

    fn create_new_script(&mut self) {
        let Some(mp) = self.modpack.as_ref() else { self.status = "Load a modpack first.".into(); return; };
        let Some(kube_root) = mp.kubejs.clone() else { self.status = "No kubejs folder found in modpack.".into(); return; };
        let name = self.new_script_name.trim();
        if name.is_empty() { self.status = "Enter a script name.".into(); return; }
        let (dir, template) = match self.new_script_kind {
            ScriptKind::Server => ("server_scripts", SERVER_TEMPLATE),
            ScriptKind::Startup => ("startup_scripts", STARTUP_TEMPLATE),
            ScriptKind::Client => ("client_scripts", CLIENT_TEMPLATE),
            _ => ("server_scripts", SERVER_TEMPLATE),
        };
        let mut file_name = name.to_string();
        if !file_name.ends_with(".js") { file_name.push_str(".js"); }
        let path = kube_root.join(dir).join(&file_name);
        if let Some(parent) = path.parent() { let _ = std::fs::create_dir_all(parent); }
        if path.exists() { self.status = format!("File already exists: {}", path.display()); return; }
        let content = template.replace("__NAME__", name);
        match std::fs::write(&path, &content) {
            Ok(_) => {
                self.status = format!("Created {}", path.display());
                self.new_script_name.clear();
                // rescan
                self.kube_project = scan_kubejs(&kube_root).ok();
                // select new file
                if let Some(proj) = &self.kube_project {
                    if let Some((i, _)) = proj.scripts.iter().enumerate().find(|(_, s)| s.path == path) {
                        self.selected_script = Some(i);
                        self.script_text = content;
                        self.script_dirty = false;
                    }
                }
            }
            Err(e) => self.status = format!("Failed to create script: {e}"),
        }
    }

    fn save_current_quest_file(&mut self) {
        let Some(idx) = self.selected_quest_file else { self.status = "No quest file selected.".into(); return; };
        let Some(qf) = self.quest_files.get(idx) else { return; };
        match save_quest_file(qf) {
            Ok(_) => { self.quest_editor_dirty = false; self.status = format!("Saved {}", qf.path.display()); self.quest_message = "Saved.".into(); }
            Err(e) => { self.status = format!("Save failed: {e:#}"); self.quest_message = format!("Save failed: {e:#}"); }
        }
    }

    fn reload_selected_quest_editor(&mut self) {
        let Some(qf_idx) = self.selected_quest_file else { self.quest_editor_raw.clear(); return; };
        let Some(qf) = self.quest_files.get(qf_idx) else { self.quest_editor_raw.clear(); return; };
        let value: Option<&snbt::SnbtValue> = if qf.kind == QuestFileKind::Chapter {
            if let Some(qidx) = self.selected_quest {
                qf.root.get("quests").and_then(|v| v.as_list()).and_then(|l| l.get(qidx))
            } else {
                Some(&qf.root)
            }
        } else {
            Some(&qf.root)
        };
        let Some(v) = value else { self.quest_editor_raw.clear(); return; };
        self.quest_editor_raw = self.serialize_for_editor(qf.format, v);
        self.quest_editor_dirty = false;
    }

    fn serialize_for_editor(&self, format: crate::quests::model::FileFormat, v: &snbt::SnbtValue) -> String {
        match format {
            crate::quests::model::FileFormat::Snbt => snbt::to_pretty_snbt(v),
            crate::quests::model::FileFormat::Json | crate::quests::model::FileFormat::Json5 => {
                let json = crate::quests::loader::snbt_to_json(v);
                let mut s = serde_json::to_string_pretty(&json).unwrap_or_else(|_| "{}".to_string());
                s.push('\n');
                s
            }
        }
    }

    fn parse_editor_value(&self, format: crate::quests::model::FileFormat, text: &str) -> Result<snbt::SnbtValue> {
        match format {
            crate::quests::model::FileFormat::Snbt => snbt::parse(text),
            crate::quests::model::FileFormat::Json => {
                let v: serde_json::Value = serde_json::from_str(text).context("parse JSON")?;
                Ok(crate::quests::loader::json_to_snbt(v))
            }
            crate::quests::model::FileFormat::Json5 => {
                let v: serde_json::Value = json5::from_str(text).map_err(|e| anyhow::anyhow!("parse JSON5: {e}"))?;
                Ok(crate::quests::loader::json_to_snbt(v))
            }
        }
    }

    fn apply_quest_editor(&mut self) {
        let Some(qf_idx) = self.selected_quest_file else { return; };
        let (format, kind) = {
            let Some(qf) = self.quest_files.get(qf_idx) else { return; };
            (qf.format, qf.kind.clone())
        };
        let parsed = match self.parse_editor_value(format, &self.quest_editor_raw) {
            Ok(v) => v,
            Err(e) => { self.quest_message = format!("Parse error: {e:#}"); return; }
        };
        let Some(qf) = self.quest_files.get_mut(qf_idx) else { return; };
        if kind == QuestFileKind::Chapter {
            if let Some(qidx) = self.selected_quest {
                if let Some(quests) = qf.root.get("quests").cloned() {
                    if let snbt::SnbtValue::List(mut list) = quests {
                        if qidx < list.len() {
                            list[qidx] = parsed;
                            qf.root.set("quests", snbt::SnbtValue::List(list));
                            self.quest_editor_dirty = true;
                            self.quest_message = "Applied edit to quest (not saved to disk yet).".into();
                            return;
                        }
                    }
                }
                self.quest_message = "Could not locate quest in chapter.".into();
            } else {
                qf.root = parsed;
                self.quest_editor_dirty = true;
                self.quest_message = "Applied edit to file (not saved to disk yet).".into();
            }
        } else {
            qf.root = parsed;
            self.quest_editor_dirty = true;
            self.quest_message = "Applied edit to file (not saved to disk yet).".into();
        }
    }

    fn add_new_quest(&mut self) {
        let Some(qf_idx) = self.selected_quest_file else { self.quest_message = "Select a chapter first.".into(); return; };
        let Some(qf) = self.quest_files.get_mut(qf_idx) else { return; };
        if qf.kind != QuestFileKind::Chapter { self.quest_message = "Selected file is not a chapter.".into(); return; }
        let new_id = make_hex_id();
        let new_quest = snbt::parse(&format!(r#"{{
	id: "{new_id}"
	tasks: [{{
		id: "{task_id}"
		type: "checkmark"
	}}]
	title: "New Quest"
	x: 0.0d
	y: 0.0d
}}"#, new_id=new_id, task_id=make_hex_id())).unwrap();
        let mut quests = match qf.root.get("quests").cloned() {
            Some(snbt::SnbtValue::List(l)) => l,
            _ => Vec::new(),
        };
        quests.push(new_quest);
        let new_index = quests.len() - 1;
        qf.root.set("quests", snbt::SnbtValue::List(quests));
        self.selected_quest = Some(new_index);
        self.quest_editor_dirty = true;
        self.reload_selected_quest_editor();
        self.quest_message = format!("Added new quest {new_id}. Remember to save.");
    }

    fn auto_layout_selected_chapter(&mut self) {
        let Some(qf_idx) = self.selected_quest_file else { return; };
        let Some(qf) = self.quest_files.get_mut(qf_idx) else { return; };
        if qf.kind != QuestFileKind::Chapter { self.quest_message = "Not a chapter.".into(); return; }
        let Some(snbt::SnbtValue::List(mut quests)) = qf.root.get("quests").cloned() else { self.quest_message = "No quests.".into(); return; };
        // Simple grid layout preserving order, centered around (0,0)
        let cols = 8usize;
        let spacing = 2.0f64;
        let total = quests.len();
        let rows = ((total as f64) / (cols as f64)).ceil().max(1.0);
        let x_off = ((cols as f64) - 1.0) / 2.0;
        let y_off = (rows - 1.0) / 2.0;
        for (i, q) in quests.iter_mut().enumerate() {
            let row = (i / cols) as f64;
            let col = (i % cols) as f64;
            q.set("x", snbt::SnbtValue::Double((col - x_off) * spacing));
            q.set("y", snbt::SnbtValue::Double((row - y_off) * spacing));
        }
        qf.root.set("quests", snbt::SnbtValue::List(quests));
        self.quest_editor_dirty = true;
        self.reload_selected_quest_editor();
        self.quest_message = "Auto-laid out quests in a centered grid (0,0 center, not saved yet).".into();
    }
}

impl eframe::App for PackBenchApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.apply_theme(ctx);
        self.poll_icon_results(ctx);
        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.heading(egui::RichText::new("PackBench").strong());
                ui.label(egui::RichText::new("KubeJS + FTBQuests Workbench").weak());
                ui.separator();
                ui.selectable_value(&mut self.tab, Tab::Dashboard, "Dashboard");
                ui.selectable_value(&mut self.tab, Tab::KubeJs, "KubeJS");
                ui.selectable_value(&mut self.tab, Tab::Quests, "FTBQuests");
                ui.selectable_value(&mut self.tab, Tab::Mods, "Mods");
                ui.selectable_value(&mut self.tab, Tab::Items, "Items / Groups");
                ui.selectable_value(&mut self.tab, Tab::PackTools, "Pack Tools");
                ui.selectable_value(&mut self.tab, Tab::Database, "Database");
                ui.separator();
                ui.label("Modpack:");
                ui.add(egui::TextEdit::singleline(&mut self.modpack_path_input).desired_width(360.0).hint_text("Path to Prism instance or minecraft folder"));
                if ui.button("Load").clicked() {
                    let p = PathBuf::from(self.modpack_path_input.trim().trim_matches('"'));
                    match self.load_modpack(&p) {
                        Ok(_) => {}
                        Err(e) => self.status = format!("Failed to load: {e:#}"),
                    }
                }
                if ui.button("Browse...").clicked() {
                    self.pick_modpack_folder();
                }
                if ui.button("Save").clicked() {
                    self.save_current_as_instance();
                }
                ui.separator();
                let mut resume = self.app_state.resume_last_project;
                if ui.checkbox(&mut resume, "Resume last project on launch").changed() {
                    self.app_state.resume_last_project = resume;
                    let _ = self.app_state.save();
                }
                ui.separator();
                let theme_label = match self.theme { ThemeMode::Dark => "Theme: Dark", ThemeMode::Light => "Theme: Light" };
                if ui.button(theme_label).clicked() {
                    self.theme = match self.theme { ThemeMode::Dark => ThemeMode::Light, ThemeMode::Light => ThemeMode::Dark };
                }
            });
        });

        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(&self.status);
                if self.is_loading_modpack {
                    ui.add(egui::Spinner::new());
                    ui.label(egui::RichText::new("Loading...").small());
                }
                if self.icon_loading_total > 0 && self.icon_loading_done < self.icon_loading_total {
                    let done = self.icon_loading_done;
                    let total = self.icon_loading_total;
                    ui.add(egui::ProgressBar::new(done as f32 / total as f32).text(format!("Icons {}/{}", done, total)).desired_width(180.0));
                }
            });
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            match self.tab {
                Tab::Dashboard => self.ui_dashboard(ui),
                Tab::KubeJs => self.ui_kubejs(ui),
                Tab::Quests => self.ui_quests(ui),
                Tab::Mods => self.ui_mods(ui),
                Tab::Items => self.ui_items(ui),
                Tab::PackTools => self.ui_pack_tools(ui),
                Tab::Database => self.ui_database(ui),
            }
        });
    }
}

impl PackBenchApp {
    fn apply_theme(&self, ctx: &egui::Context) {
        let mut visuals = match self.theme {
            ThemeMode::Dark => egui::Visuals::dark(),
            ThemeMode::Light => egui::Visuals::light(),
        };
        // PackBench accent (emerald/teal) + readable contrast
        let accent = egui::Color32::from_rgb(72, 199, 142);
        let accent_soft = egui::Color32::from_rgb(46, 140, 102);
        visuals.selection.bg_fill = accent_soft;
        visuals.selection.stroke.color = accent;
        visuals.hyperlink_color = accent;
        visuals.widgets.hovered.bg_stroke.color = accent;
        visuals.widgets.active.bg_stroke.color = accent;
        visuals.widgets.active.fg_stroke.color = egui::Color32::WHITE;
        if matches!(self.theme, ThemeMode::Dark) {
            visuals.extreme_bg_color = egui::Color32::from_rgb(18, 22, 28);
            visuals.panel_fill = egui::Color32::from_rgb(24, 29, 36);
            visuals.window_fill = egui::Color32::from_rgb(28, 34, 42);
            visuals.faint_bg_color = egui::Color32::from_rgb(34, 41, 50);
        }
        ctx.set_visuals(visuals);
    }

    fn ui_dashboard(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.heading("Modpack Workspace");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                egui::ComboBox::from_id_salt("dashboard_view")
                    .selected_text("⚙ View")
                    .show_ui(ui, |ui| {
                        ui.checkbox(&mut self.ui.dashboard_summary, "Summary / quick cards");
                        ui.checkbox(&mut self.ui.dashboard_instances, "Saved instances");
                        ui.checkbox(&mut self.ui.dashboard_defaults, "Default launcher locations");
                        ui.checkbox(&mut self.ui.dashboard_folders, "Bound folders");
                        ui.checkbox(&mut self.ui.dashboard_scanned, "Instances found in folders");
                        if ui.button("Show all").clicked() {
                            self.ui = UiVisibility::default_on();
                        }
                    });
            });
        });
        ui.add_space(8.0);
        if self.ui.dashboard_summary {
        if let Some(mp) = &self.modpack {
            ui.group(|ui| {
                ui.label(mp.summary());
            });
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                ui.group(|ui| {
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new("KubeJS").strong());
                        let count = self.kube_project.as_ref().map(|p| p.scripts.len()).unwrap_or(0);
                        ui.label(format!("{} script/asset files scanned", count));
                        if ui.button("Open KubeJS workspace").clicked() { self.tab = Tab::KubeJs; }
                    });
                });
                ui.group(|ui| {
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new("FTBQuests").strong());
                        let chapters = self.quest_files.iter().filter(|f| f.kind == QuestFileKind::Chapter).count();
                        let quests: usize = self.quest_files.iter().map(|f| f.quest_count()).sum();
                        ui.label(format!("{} chapters, {} quests total", chapters, quests));
                        if ui.button("Open Quests workspace").clicked() { self.tab = Tab::Quests; }
                    });
                });
                ui.group(|ui| {
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new("Mods").strong());
                        ui.label(format!("{} mod records, {} jars scanned", self.mod_index.mods.len(), self.jar_mods.len()));
                        if ui.button("Open Mods").clicked() { self.tab = Tab::Mods; }
                    });
                });
                ui.group(|ui| {
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new("Items / Groups").strong());
                        let items: usize = self.mod_index.items_by_mod.values().map(|s| s.len()).sum();
                        let nss = self.mod_index.items_by_mod.len();
                        ui.label(format!("{} item IDs across {} namespaces", items, nss));
                        if ui.button("Open Items / Groups").clicked() { self.tab = Tab::Items; }
                    });
                });
            });

            ui.add_space(10.0);
            ui.collapsing("ProbeJS / data integration notes", |ui| {
                ui.label("ProbeJS definitions are used for recipe/item/type autocomplete in-game. This tool detects probe dumps if present.");
                if mp.probe_dirs.is_empty() {
                    ui.label("Status: no ProbeJS dump found in this instance.");
                    ui.label("Tip: run ProbeJS in-game (e.g. /probejs dump) then reload this modpack. Common locations: kubejs/probe, kubejs/config/probejs.json, .probe.");
                } else {
                    ui.label("Detected ProbeJS-related paths:");
                    for p in &mp.probe_dirs { ui.monospace(p.display().to_string()); }
                }
            });
            ui.add_space(12.0);
            ui.separator();
            ui.add_space(8.0);
        } else {
            ui.label("No modpack loaded.");
            ui.label("Use the path box above, or pick a saved instance below.");
            ui.add_space(8.0);
        }
        }

        if self.ui.dashboard_instances {
        ui.heading("Instances");
        ui.label("Save a single instance, or bind a folder that contains many instances (Prism/launcher instances folder). Both work.");
        ui.add_space(6.0);

        ui.horizontal_wrapped(|ui| {
            if ui.button("Save current path as instance").clicked() {
                self.save_current_as_instance();
            }
            if ui.button("Browse + add instance folder").clicked() {
                self.pick_and_add_folder();
            }
            if ui.button("Rescan folders").clicked() {
                self.refresh_scanned_instances();
                self.status = format!("Scanned {} folder(s), found {} instance(s).", self.instance_library.folders.len(), self.scanned_instances.len());
            }
        });
        ui.horizontal(|ui| {
            ui.label("Folder path:");
            ui.add(egui::TextEdit::singleline(&mut self.new_folder_input).desired_width(420.0).hint_text("Folder that contains instance folders"));
            if ui.button("Add folder").clicked() {
                self.add_folder_from_input();
            }
        });

        if self.ui.dashboard_defaults {
        ui.collapsing("Default launcher locations (CurseForge / Prism / MultiMC / Modrinth)", |ui| {
            ui.small("Detected common defaults for this OS. Add one, or add all detected folders that exist.");
            let defaults = instances::default_instance_folders();
            let mut add_one: Option<String> = None;
            let mut add_all = false;
            ui.horizontal(|ui| {
                if ui.button("Add all detected").clicked() {
                    add_all = true;
                }
            });
            ui.add_space(4.0);
            for d in &defaults {
                let already = self.instance_library.folders.iter().any(|f| f == &d.path);
                ui.horizontal_wrapped(|ui| {
                    let status = if d.exists { "found" } else { "not found" };
                    let label = format!("[{}] {}  —  {}", d.launcher, status, d.path);
                    if already {
                        ui.add_enabled(false, egui::Button::new("Added"));
                    } else if ui.button("Add").clicked() {
                        add_one = Some(d.path.clone());
                    }
                    if d.exists {
                        ui.label(label);
                    } else {
                        ui.label(egui::RichText::new(label).weak());
                    }
                });
            }
            if add_all {
                let mut added = 0usize;
                let mut found = 0usize;
                for d in defaults.iter().filter(|d| d.exists) {
                    found += 1;
                    if self.instance_library.add_folder(d.path.clone()) {
                        added += 1;
                    }
                }
                self.refresh_scanned_instances();
                self.persist_instance_library();
                self.status = format!("Added {} default folder(s) ({} detected).", added, found);
            } else if let Some(path) = add_one {
                let existed = instances::scan_folder(&path).len();
                let added = self.instance_library.add_folder(path.clone());
                self.refresh_scanned_instances();
                self.persist_instance_library();
                self.status = if added {
                    format!("Added folder ({} instance(s) found): {}", existed, path)
                } else {
                    format!("Folder already saved ({} instance(s) found): {}", existed, path)
                };
            }
        });
        }

        ui.label(egui::RichText::new(format!("Library file: {}", instances::config_location_label())).weak().small());
        ui.label(egui::RichText::new(format!("State file: {}", instances::state_location_label())).weak().small());
        ui.add_space(8.0);

        let total_w = ui.available_width().max(400.0);
        let left_w = (total_w * 0.5).clamp(220.0, total_w - 220.0);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(egui::vec2(left_w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                egui::Resize::default().id_salt("saved_instances_resize").default_width(left_w).default_height(260.0).min_width(120.0).min_height(80.0).max_width(total_w - 120.0).show(ui, |ui| {
                    ui.group(|ui| {
                        ui.set_min_width(ui.available_width());
                        ui.label(egui::RichText::new("Saved instances").strong());
                        ui.small("Pinned instances for one-click open.");
                        ui.separator();
                        if self.instance_library.saved.is_empty() {
                            ui.label(egui::RichText::new("No saved instances yet.").weak());
                        } else {
                            let mut open_path: Option<String> = None;
                            let mut remove_path: Option<String> = None;
                            egui::ScrollArea::both().id_salt("saved_instances").auto_shrink([false, false]).show(ui, |ui| {
                                for inst in &self.instance_library.saved {
                                    ui.horizontal(|ui| {
                                        let label = format!("{}  —  {}", inst.name, inst.path);
                                        if ui.button("Open").clicked() {
                                            open_path = Some(inst.path.clone());
                                        }
                                        if ui.small_button("Remove").clicked() {
                                            remove_path = Some(inst.path.clone());
                                        }
                                        ui.label(label);
                                    });
                                }
                            });
                            if let Some(p) = open_path {
                                self.open_instance_path(&p);
                            }
                            if let Some(p) = remove_path {
                                self.instance_library.remove_saved(&p);
                                self.persist_instance_library();
                                self.status = "Removed saved instance.".into();
                            }
                        }
                    });
                });
            });
            ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                egui::Resize::default().id_salt("instance_folders_resize").default_height(260.0).min_width(120.0).min_height(80.0).show(ui, |ui| {
                    ui.group(|ui| {
                        ui.set_min_width(ui.available_width());
                        ui.label(egui::RichText::new("Instance folders").strong());
                        ui.small("Folders scanned for instances (bind a whole launcher folder).");
                        ui.separator();
                        if self.instance_library.folders.is_empty() {
                            ui.label(egui::RichText::new("No folders bound yet.").weak());
                        } else {
                            let mut remove_folder: Option<String> = None;
                            egui::ScrollArea::both().id_salt("instance_folders").auto_shrink([false, false]).show(ui, |ui| {
                                for folder in &self.instance_library.folders.clone() {
                                    ui.horizontal(|ui| {
                                        if ui.small_button("Remove").clicked() {
                                            remove_folder = Some(folder.clone());
                                        }
                                        ui.label(folder);
                                    });
                                }
                            });
                            if let Some(f) = remove_folder {
                                self.instance_library.remove_folder(&f);
                                self.refresh_scanned_instances();
                                self.persist_instance_library();
                                self.status = "Removed folder.".into();
                            }
                        }
                    });
                });
            });
        });

        if self.ui.dashboard_scanned {
        ui.add_space(8.0);
        egui::Resize::default().id_salt("scanned_instances_resize").default_height(260.0).min_width(120.0).min_height(80.0).show(ui, |ui| {
            ui.group(|ui| {
                ui.set_min_width(ui.available_width());
                ui.label(egui::RichText::new("Instances found in bound folders").strong());
                ui.small("Click Open to load. Click Pin to also save it as a named instance.");
                ui.separator();
                if self.scanned_instances.is_empty() {
                    ui.label(egui::RichText::new("No instances found. Add a folder that contains instance subfolders.").weak());
                } else {
                    let mut open_path: Option<String> = None;
                    let mut pin_inst: Option<SavedInstance> = None;
                    egui::ScrollArea::both().id_salt("scanned_instances").auto_shrink([false, false]).show(ui, |ui| {
                        for inst in &self.scanned_instances {
                            ui.horizontal(|ui| {
                                if ui.button("Open").clicked() {
                                    open_path = Some(inst.path.clone());
                                }
                                if ui.small_button("Pin").clicked() {
                                    pin_inst = Some(inst.clone());
                                }
                                ui.label(format!("{}  —  {}", inst.name, inst.path));
                            });
                        }
                    });
                    if let Some(p) = open_path {
                        self.open_instance_path(&p);
                    }
                    if let Some(inst) = pin_inst {
                        let added = self.instance_library.add_saved(inst.name.clone(), inst.path.clone());
                        self.persist_instance_library();
                        self.status = if added {
                            format!("Saved instance: {}", inst.name)
                        } else {
                            format!("Instance already saved: {}", inst.name)
                        };
                    }
                }
            });
        });
        }
        }
    }

    fn ui_kubejs(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading("KubeJS Workspace");
            if let Some(proj) = &self.kube_project {
                ui.label(format!("({} files)", proj.scripts.len()));
                ui.label(format!("Root: {}", proj.root.display()));
            }
            ui.separator();
            let label = if self.show_kubejs_code { "Show visual builder" } else { "Show code editor" };
            if ui.button(label).clicked() { self.show_kubejs_code = !self.show_kubejs_code; }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                egui::ComboBox::from_id_salt("kube_view").selected_text("⚙ View").show_ui(ui, |ui| {
                    ui.checkbox(&mut self.ui.kube_browser, "Script browser");
                    ui.checkbox(&mut self.ui.kube_editor, "Code editor");
                    ui.checkbox(&mut self.ui.kube_builder, "Visual builder");
                    ui.checkbox(&mut self.ui.kube_checker, "Diagnostics/checker");
                    ui.checkbox(&mut self.ui.kube_history, "History / undo");
                    if ui.button("Show all").clicked() { self.ui = UiVisibility::default_on(); }
                });
            });
        });
        ui.separator();

        let Some(proj) = self.kube_project.clone() else {
            ui.label("No kubejs folder detected. Load a modpack that contains a kubejs/ directory.");
            return;
        };

        let mut open_script: Option<usize> = None;
        let mut do_create_script = false;

        if self.ui.kube_browser {
        egui::SidePanel::left("kubejs_list").resizable(true).default_width(300.0).width_range(60.0..=1600.0).show_inside(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("Filter:");
                ui.text_edit_singleline(&mut self.script_filter);
            });
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.script_kind_filter, None, "All");
                ui.selectable_value(&mut self.script_kind_filter, Some(ScriptKind::Startup), "startup");
                ui.selectable_value(&mut self.script_kind_filter, Some(ScriptKind::Server), "server");
                ui.selectable_value(&mut self.script_kind_filter, Some(ScriptKind::Client), "client");
                ui.selectable_value(&mut self.script_kind_filter, Some(ScriptKind::Asset), "assets");
            });
            ui.separator();
            ui.label("New script:");
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("new_kind")
                    .selected_text(self.new_script_kind.label())
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.new_script_kind, ScriptKind::Server, "server");
                        ui.selectable_value(&mut self.new_script_kind, ScriptKind::Startup, "startup");
                        ui.selectable_value(&mut self.new_script_kind, ScriptKind::Client, "client");
                    });
                ui.text_edit_singleline(&mut self.new_script_name);
                if ui.button("Create").clicked() {
                    do_create_script = true;
                }
            });
            ui.separator();
            egui::ScrollArea::vertical().auto_shrink([false,false]).show(ui, |ui| {
                let filter = self.script_filter.to_lowercase();
                let kind_filter = self.script_kind_filter.clone();
                for (i, s) in proj.scripts.iter().enumerate() {
                    if let Some(kind) = &kind_filter {
                        if &s.kind != kind { continue; }
                    }
                    if !filter.is_empty() && !s.rel.to_lowercase().contains(&filter) { continue; }
                    let label = format!("[{}] {}", s.kind.label(), s.rel);
                    let selected = self.selected_script == Some(i);
                    if ui.selectable_label(selected, label).clicked() {
                        open_script = Some(i);
                    }
                }
            });
        });
        }

        if do_create_script {
            self.create_new_script();
        }
        if let Some(i) = open_script {
            if let Some(s) = self.kube_project.as_ref().and_then(|p| p.scripts.get(i)).cloned() {
                match std::fs::read_to_string(&s.path) {
                    Ok(text) => {
                        self.selected_script = Some(i);
                        self.script_text = text.clone();
                        self.script_dirty = false;
                        self.kube_builder_blocks = parse_recipe_blocks_from_script(&text);
                        self.kube_selected_block = None;
                        self.kube_undo.clear();
                        self.kube_redo.clear();
                        self.kube_last_snapshot_text = self.script_text.clone();
                        self.kube_last_snapshot_blocks = format!("{:?}", self.kube_builder_blocks);
                        self.kube_pending_snapshot_label = None;
                        self.kube_last_edit_at = None;
                        self.kube_log(format!("Opened script {} ({} recipe blocks parsed)", s.rel, self.kube_builder_blocks.len()));
                        self.status = format!("Opened {}", s.rel);
                    }
                    Err(e) => {
                        self.status = format!("Failed to read {}: {e}", s.rel);
                    }
                }
            }
        }

        egui::CentralPanel::default().show_inside(ui, |ui| {
            let selected_name = self.selected_script
                .and_then(|i| proj.scripts.get(i))
                .map(|s| s.rel.clone())
                .unwrap_or_else(|| "(no file selected)".to_string());
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(&selected_name).strong());
                if self.script_dirty { ui.colored_label(egui::Color32::YELLOW, "modified"); }
                if ui.button("Undo").clicked() { self.kube_undo_action(); }
                if ui.button("Redo").clicked() { self.kube_redo_action(); }
                if ui.button("Save").clicked() { self.save_current_script(); }
                if ui.button("Reload from disk").clicked() {
                    if let Some(i) = self.selected_script {
                        if let Some(s) = proj.scripts.get(i) {
                            if let Ok(text) = std::fs::read_to_string(&s.path) {
                                self.kube_push_undo("Before reload from disk");
                                self.script_text = text.clone();
                                self.script_dirty = false;
                                self.kube_builder_blocks = parse_recipe_blocks_from_script(&text);
                                self.kube_selected_block = None;
                                self.kube_sync_snapshot_baseline();
                                self.kube_log(format!("Reloaded {} from disk ({} recipe blocks parsed)", s.rel, self.kube_builder_blocks.len()));
                                self.status = format!("Reloaded {}", s.rel);
                            }
                        }
                    }
                }
                if ui.button("Parse script -> builder").clicked() {
                    self.kube_push_undo("Parse script into builder");
                    self.kube_builder_blocks = parse_recipe_blocks_from_script(&self.script_text);
                    self.kube_selected_block = None;
                    self.kube_sync_snapshot_baseline();
                    self.kube_log(format!("Parsed script into {} recipe blocks", self.kube_builder_blocks.len()));
                    self.status = format!("Parsed {} recipe block(s) from script.", self.kube_builder_blocks.len());
                }
                if ui.button("Open folder").clicked() {
                    if let Some(i) = self.selected_script {
                        if let Some(s) = proj.scripts.get(i) {
                            if let Some(parent) = s.path.parent() { let _ = open::that(parent); }
                        }
                    }
                }
                if ui.button("Open file location").clicked() {
                    if let Some(i) = self.selected_script {
                        if let Some(s) = proj.scripts.get(i) {
                            open_file_location(&s.path);
                        }
                    }
                }
            });
            ui.separator();

            if self.show_kubejs_code {
                if self.ui.kube_editor {
                    self.ui_kubejs_code_editor(ui, &selected_name);
                } else {
                    ui.label("Code editor hidden (enable in ⚙ View).");
                }
            } else {
                if self.ui.kube_builder {
                    self.ui_kubejs_builder(ui);
                } else {
                    ui.label("Visual builder hidden (enable in ⚙ View).");
                }
            }

            if self.ui.kube_history {
                self.kube_history_panel(ui);
            }
        });
    }

    fn ui_kubejs_code_editor(&mut self, ui: &mut egui::Ui, selected_name: &str) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Snippets:");
            if ui.button("Recipe event").clicked() { self.insert_snippet(SNIPPET_RECIPE_EVENT); }
            if ui.button("Shaped").clicked() { self.insert_snippet(SNIPPET_SHAPED); }
            if ui.button("Shapeless").clicked() { self.insert_snippet(SNIPPET_SHAPELESS); }
            if ui.button("Smelting").clicked() { self.insert_snippet(SNIPPET_SMELTING); }
            if ui.button("Remove").clicked() { self.insert_snippet(SNIPPET_REMOVE); }
            if ui.button("Startup item").clicked() { self.insert_snippet(SNIPPET_STARTUP_ITEM); }
            ui.separator();
            if ui.button("Parse script -> builder").clicked() {
                self.kube_push_undo("Parse script into builder");
                self.kube_builder_blocks = parse_recipe_blocks_from_script(&self.script_text);
                self.kube_selected_block = None;
                self.kube_sync_snapshot_baseline();
                self.kube_log(format!("Parsed script into {} recipe blocks", self.kube_builder_blocks.len()));
                self.status = format!("Parsed {} recipe block(s) from script.", self.kube_builder_blocks.len());
            }
        });
        ui.separator();

        let diagnostics = analyze_kube_script(&self.script_text);
        let error_count = diagnostics.iter().filter(|d| d.level == "error").count();
        let warn_count = diagnostics.iter().filter(|d| d.level == "warn").count();

        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.monospace("EDITOR");
                ui.separator();
                ui.label(egui::RichText::new(selected_name).monospace());
                if self.script_dirty { ui.colored_label(egui::Color32::YELLOW, "●"); }
                ui.separator();
                let line_count = self.script_text.lines().count().max(1);
                ui.small(format!("Lines: {}   Chars: {}", line_count, self.script_text.chars().count()));
                if error_count > 0 {
                    ui.colored_label(egui::Color32::from_rgb(255, 120, 120), format!("{} error(s)", error_count));
                } else if warn_count > 0 {
                    ui.colored_label(egui::Color32::from_rgb(255, 210, 120), format!("{} warning(s)", warn_count));
                } else {
                    ui.colored_label(egui::Color32::from_rgb(120, 220, 140), "basic checks OK");
                }
            });
            ui.separator();
            egui::ScrollArea::both().auto_shrink([false, false]).id_salt("kube_code_editor").max_height(360.0).show(ui, |ui| {
                let mut layouter = |ui: &egui::Ui, text: &str, wrap_width: f32| kubejs_syntax_layouter(ui, text, wrap_width);
                let response = ui.add(
                    egui::TextEdit::multiline(&mut self.script_text)
                        .font(egui::TextStyle::Monospace)
                        .code_editor()
                        .desired_width(f32::INFINITY)
                        .lock_focus(true)
                        .desired_rows(24)
                        .layouter(&mut layouter)
                );
                if response.changed() {
                    if self.kube_last_edit_at.map(|t| t.elapsed() > std::time::Duration::from_secs(2)).unwrap_or(true) {
                        self.kube_push_undo("Edit script text");
                    } else {
                        self.kube_last_edit_at = Some(std::time::Instant::now());
                    }
                    self.script_dirty = true;
                }
            });
        });

        if self.ui.kube_checker {
        ui.add_space(6.0);
        ui.label(egui::RichText::new("Basic checker").strong());
        ui.small("Lightweight checks (brackets/strings/common KubeJS wrapper hints). Not a full JavaScript parser.");
        egui::Frame::group(ui.style()).show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("kube_diag_scroll").max_height(140.0).show(ui, |ui| {
                for d in diagnostics {
                    let prefix = match d.level { "error" => "ERROR", "warn" => "WARN", _ => "OK" };
                    let color = match d.level {
                        "error" => egui::Color32::from_rgb(255, 120, 120),
                        "warn" => egui::Color32::from_rgb(255, 210, 120),
                        _ => egui::Color32::from_rgb(120, 220, 140),
                    };
                    let line = if d.line > 0 { format!("line {}: ", d.line) } else { String::new() };
                    ui.colored_label(color, format!("[{}] {}{}", prefix, line, d.message));
                }
            });
        });
        }
    }

    fn ui_kubejs_builder(&mut self, ui: &mut egui::Ui) {
        ui.label(egui::RichText::new("Visual recipe builder (drag-and-drop blocks)").strong());
        ui.small("Drag a recipe type from the palette into the builder, or click Add. Drag block handles to reorder. Each recipe type has its own fields.");
        ui.add_space(4.0);

        let mut add_kind: Option<KubeBlockKind> = None;
        let mut palette_drag_kind: Option<KubeBlockKind> = None;

        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.label(egui::RichText::new("Recipe palette").strong());
            ui.small("Drag a card into the builder area below, or click it to add.");
            ui.horizontal_wrapped(|ui| {
                for kind in KubeBlockKind::palette() {
                    let id = ui.make_persistent_id(("kube_palette", kind.label()));
                    let resp = ui.dnd_drag_source(id, kind.clone(), |ui| {
                        let _ = ui.add(egui::Button::new(kind.label()).min_size(egui::vec2(130.0, 28.0)));
                    }).response;
                    if resp.clicked() { add_kind = Some(kind.clone()); }
                    if resp.dragged() { palette_drag_kind = Some(kind.clone()); }
                    resp.on_hover_text("Drag into builder or click to add");
                }
            });
        });

        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if ui.button("Generate script").clicked() {
                self.kube_builder_output = generate_kube_script(&self.kube_builder_blocks);
                self.kube_log(format!("Generated script preview from {} builder block(s)", self.kube_builder_blocks.len()));
                self.status = "Generated KubeJS script from builder blocks.".into();
            }
            if ui.button("Insert into editor").clicked() {
                let out = generate_kube_script(&self.kube_builder_blocks);
                self.insert_snippet(&out);
                self.status = "Inserted generated builder script into code editor.".into();
            }
            if ui.button("Replace editor with generated").clicked() {
                self.kube_push_undo("Replace editor with generated builder script");
                let out = generate_kube_script(&self.kube_builder_blocks);
                self.script_text = out;
                self.script_dirty = true;
                self.kube_sync_snapshot_baseline();
                self.kube_log("Replaced editor content with generated builder script");
                self.status = "Replaced editor content with generated builder script.".into();
            }
            if ui.button("Copy generated").clicked() {
                let out = generate_kube_script(&self.kube_builder_blocks);
                ui.ctx().copy_text(out);
                self.kube_log("Copied generated KubeJS script");
                self.status = "Copied generated KubeJS script.".into();
            }
            if ui.button("Clear blocks").clicked() {
                if !self.kube_builder_blocks.is_empty() {
                    self.kube_push_undo("Clear builder blocks");
                    self.kube_builder_blocks.clear();
                    self.kube_selected_block = None;
                    self.kube_log("Cleared builder blocks");
                }
            }
        });

        if let Some(kind) = add_kind {
            self.kube_push_undo(format!("Add {} block", kind.label()));
            self.kube_builder_blocks.push(KubeBlock::new(kind.clone()));
            self.kube_selected_block = Some(self.kube_builder_blocks.len().saturating_sub(1));
            self.kube_log(format!("Added recipe block: {}", kind.label()));
        }

        ui.separator();

        let mut move_up: Option<usize> = None;
        let mut move_down: Option<usize> = None;
        let mut delete_idx: Option<usize> = None;
        let mut duplicate_idx: Option<usize> = None;
        let mut drop_insert: Option<(usize, KubeBlock)> = None;
        let mut drag_reorder: Option<(usize, usize)> = None; // from, to

        let builder_frame = egui::Frame::group(ui.style()).inner_margin(8.0);
        builder_frame.show(ui, |ui| {
            ui.label(egui::RichText::new("Recipe builder").strong());
            ui.small("Drop palette recipes here. Reorder blocks by dragging the ☰ handle.");
            ui.add_space(4.0);
            egui::ScrollArea::vertical().auto_shrink([false, false]).id_salt("kube_builder_scroll").show(ui, |ui| {
                if self.kube_builder_blocks.is_empty() {
                    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 80.0), egui::Sense::hover());
                    ui.painter().rect_stroke(rect, 6.0, egui::Stroke::new(1.0, egui::Color32::from_gray(90)), egui::StrokeKind::Inside);
                    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "Drop a recipe block here", egui::FontId::proportional(16.0), egui::Color32::from_gray(150));
                    if resp.hovered() {
                        if let Some(kind) = palette_drag_kind.clone() {
                            ui.ctx().memory_mut(|m| m.data.insert_temp(egui::Id::new("kube_palette_drop_kind"), kind));
                        }
                    }
                }

                let mut i = 0usize;
                while i < self.kube_builder_blocks.len() {
                    let block_title = self.kube_builder_blocks[i].title().to_string();
                    let selected = self.kube_selected_block == Some(i);
                    let block_id = ui.make_persistent_id(("kube_block", i, block_title.clone()));

                    // Drop target before block
                    let drop_resp = ui.interact(ui.available_rect_before_wrap().shrink2(egui::vec2(0.0, 0.0)), ui.make_persistent_id(("kube_drop_before", i)), egui::Sense::hover());
                    let _ = drop_resp;

                    let mut frame = egui::Frame::group(ui.style());
                    frame = frame.stroke(if selected { egui::Stroke::new(1.0, egui::Color32::from_rgb(120,200,255)) } else { egui::Stroke::new(1.0, egui::Color32::from_gray(70)) });
                    frame.show(ui, |ui| {
                        ui.horizontal(|ui| {
                            // drag handle
                            let handle = ui.add(egui::Label::new(egui::RichText::new("☰").strong()).sense(egui::Sense::drag()));
                            if handle.drag_started() {
                                ui.ctx().memory_mut(|m| m.data.insert_temp(egui::Id::new("kube_drag_from"), i));
                            }
                            if handle.dragged() {
                                ui.ctx().memory_mut(|m| m.data.insert_temp(egui::Id::new("kube_drag_from"), i));
                                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                            }
                            handle.on_hover_text("Drag to reorder");

                            if ui.selectable_label(selected, egui::RichText::new(format!("{}  #{}", block_title, i + 1)).strong()).clicked() {
                                self.kube_selected_block = Some(i);
                            }
                            if ui.small_button("Up").clicked() { move_up = Some(i); }
                            if ui.small_button("Down").clicked() { move_down = Some(i); }
                            if ui.small_button("Duplicate").clicked() { duplicate_idx = Some(i); }
                            if ui.small_button("Delete").clicked() { delete_idx = Some(i); }
                        });

                        // if dragging over this block, mark as potential target
                        let block_rect = ui.min_rect();
                        if let Some(pointer) = ui.ctx().pointer_hover_pos() {
                            if block_rect.expand(4.0).contains(pointer) {
                                if ui.ctx().memory(|m| m.data.get_temp::<usize>(egui::Id::new("kube_drag_from"))).is_some() {
                                    ui.painter().rect_stroke(block_rect, 4.0, egui::Stroke::new(1.0, egui::Color32::from_rgb(120,200,255)), egui::StrokeKind::Inside);
                                    ui.ctx().memory_mut(|m| m.data.insert_temp(egui::Id::new("kube_drag_to"), i));
                                }
                                if ui.ctx().memory(|m| m.data.get_temp::<KubeBlockKind>(egui::Id::new("kube_palette_drop_kind"))).is_some() {
                                    ui.painter().rect_stroke(block_rect, 4.0, egui::Stroke::new(1.0, egui::Color32::from_rgb(120,220,140)), egui::StrokeKind::Inside);
                                    ui.ctx().memory_mut(|m| m.data.insert_temp(egui::Id::new("kube_palette_drop_index"), i));
                                }
                            }
                        }

                        let b = &mut self.kube_builder_blocks[i];
                        match b.kind.clone() {
                            KubeBlockKind::Shaped => {
                                ui.small("3x3 crafting grid. Use one-letter keys and map them to item IDs.");
                                egui::Grid::new(format!("kube_block_grid_{}", i)).num_columns(2).spacing([8.0,4.0]).show(ui, |ui| {
                                    ui.label("Output"); ui.text_edit_singleline(&mut b.output); ui.end_row();
                                    ui.label("Row 1"); ui.text_edit_singleline(&mut b.pattern[0]); ui.end_row();
                                    ui.label("Row 2"); ui.text_edit_singleline(&mut b.pattern[1]); ui.end_row();
                                    ui.label("Row 3"); ui.text_edit_singleline(&mut b.pattern[2]); ui.end_row();
                                    ui.label("Keys (A=item,B=item)"); ui.text_edit_singleline(&mut b.keys); ui.end_row();
                                });
                                // small visual preview
                                ui.horizontal(|ui| {
                                    ui.label("Preview:");
                                    egui::Grid::new(format!("kube_shape_preview_{}", i)).spacing([2.0,2.0]).show(ui, |ui| {
                                        for r in 0..3 {
                                            for c in 0..3 {
                                                let ch = b.pattern[r].chars().nth(c).unwrap_or(' ');
                                                let txt = if ch == ' ' { ".".to_string() } else { ch.to_string() };
                                                ui.add_sized([24.0, 24.0], egui::Label::new(egui::RichText::new(txt).monospace()).sense(egui::Sense::hover()));
                                            }
                                            ui.end_row();
                                        }
                                    });
                                });
                            }
                            KubeBlockKind::Shapeless => {
                                ui.small("Comma-separated input item IDs.");
                                egui::Grid::new(format!("kube_block_grid_{}", i)).num_columns(2).spacing([8.0,4.0]).show(ui, |ui| {
                                    ui.label("Output"); ui.text_edit_singleline(&mut b.output); ui.end_row();
                                    ui.label("Inputs (comma separated)"); ui.text_edit_singleline(&mut b.input); ui.end_row();
                                });
                            }
                            KubeBlockKind::Smelting | KubeBlockKind::Blasting | KubeBlockKind::Smoking | KubeBlockKind::CampfireCooking | KubeBlockKind::Stonecutting => {
                                ui.small("Cooking/processing recipe: one input -> one output.");
                                egui::Grid::new(format!("kube_block_grid_{}", i)).num_columns(2).spacing([8.0,4.0]).show(ui, |ui| {
                                    ui.label("Input"); ui.text_edit_singleline(&mut b.input); ui.end_row();
                                    ui.label("Output"); ui.text_edit_singleline(&mut b.output); ui.end_row();
                                });
                            }
                            KubeBlockKind::SmithingTransform => {
                                ui.small("Smithing transform: template, base, addition -> result.");
                                egui::Grid::new(format!("kube_block_grid_{}", i)).num_columns(2).spacing([8.0,4.0]).show(ui, |ui| {
                                    ui.label("Template"); ui.text_edit_singleline(&mut b.input); ui.end_row();
                                    ui.label("Base,Addition (comma separated)"); ui.text_edit_singleline(&mut b.input2); ui.end_row();
                                    ui.label("Result"); ui.text_edit_singleline(&mut b.output); ui.end_row();
                                });
                            }
                            KubeBlockKind::RemoveOutput => {
                                egui::Grid::new(format!("kube_block_grid_{}", i)).num_columns(2).spacing([8.0,4.0]).show(ui, |ui| {
                                    ui.label("Output filter (modid:item)"); ui.text_edit_singleline(&mut b.output); ui.end_row();
                                });
                            }
                            KubeBlockKind::RemoveInput => {
                                egui::Grid::new(format!("kube_block_grid_{}", i)).num_columns(2).spacing([8.0,4.0]).show(ui, |ui| {
                                    ui.label("Input filter (modid:item)"); ui.text_edit_singleline(&mut b.input); ui.end_row();
                                });
                            }
                            KubeBlockKind::RemoveMod => {
                                egui::Grid::new(format!("kube_block_grid_{}", i)).num_columns(2).spacing([8.0,4.0]).show(ui, |ui| {
                                    ui.label("Mod id"); ui.text_edit_singleline(&mut b.input); ui.end_row();
                                });
                            }
                            KubeBlockKind::ReplaceInput => {
                                egui::Grid::new(format!("kube_block_grid_{}", i)).num_columns(2).spacing([8.0,4.0]).show(ui, |ui| {
                                    ui.label("Old input (to replace)"); ui.text_edit_singleline(&mut b.input); ui.end_row();
                                    ui.label("New input"); ui.text_edit_singleline(&mut b.output); ui.end_row();
                                });
                            }
                            KubeBlockKind::ReplaceOutput => {
                                egui::Grid::new(format!("kube_block_grid_{}", i)).num_columns(2).spacing([8.0,4.0]).show(ui, |ui| {
                                    ui.label("Old output (to replace)"); ui.text_edit_singleline(&mut b.input); ui.end_row();
                                    ui.label("New output"); ui.text_edit_singleline(&mut b.output); ui.end_row();
                                });
                            }
                            KubeBlockKind::Custom => {
                                ui.label("Custom JS (inserted inside ServerEvents.recipes callback):");
                                ui.add(egui::TextEdit::multiline(&mut b.custom).font(egui::TextStyle::Monospace).desired_rows(5).desired_width(f32::INFINITY).code_editor());
                            }
                        }

                        let issues = b.validate();
                        if issues.is_empty() {
                            ui.small(egui::RichText::new("Validation: OK").color(egui::Color32::from_rgb(120, 220, 140)));
                        } else {
                            for issue in issues {
                                ui.small(egui::RichText::new(format!("Validation: {}", issue)).color(egui::Color32::from_rgb(255, 200, 120)));
                            }
                        }

                        ui.collapsing("Generated JS", |ui| {
                            ui.code(b.to_js());
                        });
                    });
                    ui.add_space(4.0);
                    i += 1;
                }

                // end drop zone
                let (end_rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 28.0), egui::Sense::hover());
                if let Some(pointer) = ui.ctx().pointer_hover_pos() {
                    if end_rect.expand(4.0).contains(pointer) {
                        if ui.ctx().memory(|m| m.data.get_temp::<KubeBlockKind>(egui::Id::new("kube_palette_drop_kind"))).is_some() {
                            ui.painter().rect_stroke(end_rect, 4.0, egui::Stroke::new(1.0, egui::Color32::from_rgb(120,220,140)), egui::StrokeKind::Inside);
                            ui.ctx().memory_mut(|m| m.data.insert_temp(egui::Id::new("kube_palette_drop_index"), self.kube_builder_blocks.len()));
                        }
                        if ui.ctx().memory(|m| m.data.get_temp::<usize>(egui::Id::new("kube_drag_from"))).is_some() {
                            ui.ctx().memory_mut(|m| m.data.insert_temp(egui::Id::new("kube_drag_to"), self.kube_builder_blocks.len().saturating_sub(1)));
                        }
                    }
                }
            });
        });

        // handle palette drop on release
        let pointer_released = ui.input(|inp| inp.pointer.any_released());
        if pointer_released {
            if let Some(kind) = ui.ctx().memory(|m| m.data.get_temp::<KubeBlockKind>(egui::Id::new("kube_palette_drop_kind"))) {
                let idx = ui.ctx().memory(|m| m.data.get_temp::<usize>(egui::Id::new("kube_palette_drop_index"))).unwrap_or(self.kube_builder_blocks.len());
                let idx = idx.min(self.kube_builder_blocks.len());
                self.kube_push_undo(format!("Drop {} block", kind.label()));
                self.kube_builder_blocks.insert(idx, KubeBlock::new(kind.clone()));
                self.kube_selected_block = Some(idx);
                self.kube_log(format!("Dropped recipe block: {}", kind.label()));
                self.status = "Added recipe block from palette.".into();
            }
            if let Some(from) = ui.ctx().memory(|m| m.data.get_temp::<usize>(egui::Id::new("kube_drag_from"))) {
                if let Some(to) = ui.ctx().memory(|m| m.data.get_temp::<usize>(egui::Id::new("kube_drag_to"))) {
                    if from != to && from < self.kube_builder_blocks.len() {
                        self.kube_push_undo("Reorder recipe block");
                        let block = self.kube_builder_blocks.remove(from);
                        let mut insert_at = to.min(self.kube_builder_blocks.len());
                        if from < insert_at && insert_at > 0 { insert_at -= 1; }
                        let insert_at = insert_at.min(self.kube_builder_blocks.len());
                        self.kube_builder_blocks.insert(insert_at, block);
                        self.kube_selected_block = Some(insert_at);
                        self.kube_log("Reordered recipe block by drag");
                    }
                }
            }
            ui.ctx().memory_mut(|m| {
                m.data.remove::<KubeBlockKind>(egui::Id::new("kube_palette_drop_kind"));
                m.data.remove::<usize>(egui::Id::new("kube_palette_drop_index"));
                m.data.remove::<usize>(egui::Id::new("kube_drag_from"));
                m.data.remove::<usize>(egui::Id::new("kube_drag_to"));
            });
        } else {
            // keep drag kind alive while dragging
            if let Some(kind) = palette_drag_kind {
                ui.ctx().memory_mut(|m| m.data.insert_temp(egui::Id::new("kube_palette_drop_kind"), kind));
            } else if !ui.input(|inp| inp.pointer.any_down()) {
                ui.ctx().memory_mut(|m| m.data.remove::<KubeBlockKind>(egui::Id::new("kube_palette_drop_kind")));
            }
        }

        if let Some(idx) = move_up {
            if idx > 0 && idx < self.kube_builder_blocks.len() {
                self.kube_push_undo("Move recipe block up");
                self.kube_builder_blocks.swap(idx, idx-1);
                self.kube_selected_block = Some(idx-1);
                self.kube_log("Moved recipe block up");
            }
        }
        if let Some(idx) = move_down {
            if idx + 1 < self.kube_builder_blocks.len() {
                self.kube_push_undo("Move recipe block down");
                self.kube_builder_blocks.swap(idx, idx+1);
                self.kube_selected_block = Some(idx+1);
                self.kube_log("Moved recipe block down");
            }
        }
        if let Some(idx) = duplicate_idx {
            if idx < self.kube_builder_blocks.len() {
                self.kube_push_undo("Duplicate recipe block");
                let mut c = self.kube_builder_blocks[idx].clone();
                if c.output.is_empty() { c.output = "copy".into(); }
                self.kube_builder_blocks.insert(idx+1, c);
                self.kube_selected_block = Some(idx+1);
                self.kube_log("Duplicated recipe block");
            }
        }
        if let Some(idx) = delete_idx {
            if idx < self.kube_builder_blocks.len() {
                self.kube_push_undo("Delete recipe block");
                self.kube_builder_blocks.remove(idx);
                self.kube_selected_block = None;
                self.kube_log("Deleted recipe block");
            }
        }
    }

    fn kube_log(&mut self, message: impl Into<String>) {
        self.kube_action_log.push(ActionLogEntry { ts: std::time::SystemTime::now(), message: message.into() });
        self.kube_prune_logs();
    }

    fn kube_prune_logs(&mut self) {
        let keep = std::time::Duration::from_secs(self.kube_log_retention_minutes.saturating_mul(60));
        let now = std::time::SystemTime::now();
        self.kube_action_log.retain(|e| now.duration_since(e.ts).unwrap_or_default() <= keep);
        if self.kube_action_log.len() > 2000 {
            let drop = self.kube_action_log.len() - 2000;
            self.kube_action_log.drain(0..drop);
        }
    }

    fn kube_snapshot(&self, label: impl Into<String>) -> KubeSnapshot {
        KubeSnapshot {
            script_text: self.script_text.clone(),
            script_dirty: self.script_dirty,
            blocks: self.kube_builder_blocks.clone(),
            selected_block: self.kube_selected_block,
            label: label.into(),
            ts: std::time::SystemTime::now(),
        }
    }

    fn kube_sync_snapshot_baseline(&mut self) {
        self.kube_last_snapshot_text = self.script_text.clone();
        self.kube_last_snapshot_blocks = format!("{:?}", self.kube_builder_blocks);
    }

    fn kube_push_undo(&mut self, label: impl Into<String>) {
        let snap = self.kube_snapshot(label);
        self.kube_undo.push(snap);
        if self.kube_history_limit > 0 && self.kube_undo.len() > self.kube_history_limit {
            let drop = self.kube_undo.len() - self.kube_history_limit;
            self.kube_undo.drain(0..drop);
        }
        self.kube_redo.clear();
        self.kube_sync_snapshot_baseline();
    }

    fn kube_begin_edit(&mut self, label: impl Into<String>) {
        let now = std::time::Instant::now();
        let should_push = match self.kube_last_edit_at {
            Some(last) => now.duration_since(last) > std::time::Duration::from_secs(2),
            None => true,
        };
        if should_push {
            self.kube_push_undo(label);
        } else {
            // keep baseline fresh so manual checks don't misfire
        }
        self.kube_last_edit_at = Some(now);
    }

    fn kube_apply_snapshot(&mut self, snap: KubeSnapshot) {
        self.script_text = snap.script_text;
        self.script_dirty = snap.script_dirty;
        self.kube_builder_blocks = snap.blocks;
        self.kube_selected_block = snap.selected_block;
        self.kube_sync_snapshot_baseline();
        self.kube_last_edit_at = None;
    }

    fn kube_undo_action(&mut self) {
        if let Some(snap) = self.kube_undo.pop() {
            let redo = self.kube_snapshot(format!("Redo: {}", snap.label));
            self.kube_redo.push(redo);
            let label = snap.label.clone();
            self.kube_apply_snapshot(snap);
            self.status = format!("Undid: {}", label);
            self.kube_log(format!("Undo: {}", label));
        } else {
            self.status = "Nothing to undo.".into();
        }
    }

    fn kube_redo_action(&mut self) {
        if let Some(snap) = self.kube_redo.pop() {
            let undo = self.kube_snapshot(format!("Undo: {}", snap.label));
            self.kube_undo.push(undo);
            let label = snap.label.clone();
            self.kube_apply_snapshot(snap);
            self.status = format!("Redid: {}", label);
            self.kube_log(format!("Redo: {}", label));
        } else {
            self.status = "Nothing to redo.".into();
        }
    }

    fn kube_history_limit_clamp(&mut self) {
        if self.kube_history_limit < 10 { self.kube_history_limit = 10; }
        if self.kube_history_limit > 1000 { self.kube_history_limit = 1000; }
        if self.kube_undo.len() > self.kube_history_limit {
            let drop = self.kube_undo.len() - self.kube_history_limit;
            self.kube_undo.drain(0..drop);
        }
    }

    fn insert_snippet(&mut self, snippet: &str) {
        self.kube_push_undo("Insert snippet");
        if !self.script_text.is_empty() && !self.script_text.ends_with('\n') {
            self.script_text.push('\n');
        }
        self.script_text.push_str(snippet);
        if !self.script_text.ends_with('\n') { self.script_text.push('\n'); }
        self.script_dirty = true;
        self.kube_log("Inserted snippet into script");
        self.kube_sync_snapshot_baseline();
    }
    fn kube_history_panel(&mut self, ui: &mut egui::Ui) {
        ui.add_space(8.0);
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("History / undo").strong());
            ui.label(format!("Undo: {}  Redo: {}", self.kube_undo.len(), self.kube_redo.len()));
            ui.label("Undo/redo limit:");
            if ui.add(egui::DragValue::new(&mut self.kube_history_limit).range(10..=1000).speed(1)).changed() {
                self.kube_history_limit_clamp();
                self.kube_log(format!("Set undo/redo limit to {}", self.kube_history_limit));
            }
            ui.label("Log retention (minutes):");
            let mut mins = self.kube_log_retention_minutes as i64;
            if ui.add(egui::DragValue::new(&mut mins).range(5..=10080).speed(1)).changed() {
                self.kube_log_retention_minutes = mins.max(5) as u64;
                self.kube_prune_logs();
            }
            if ui.button("Prune logs now").clicked() { self.kube_prune_logs(); }
            if ui.button("Clear logs").clicked() { self.kube_action_log.clear(); }
        });
        ui.small("Undo/redo covers script text + recipe builder blocks. Log retention only affects the visible action log.");
        egui::Frame::group(ui.style()).show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("kube_action_log").max_height(140.0).stick_to_bottom(true).show(ui, |ui| {
                if self.kube_action_log.is_empty() {
                    ui.small("No actions yet.");
                } else {
                    for entry in self.kube_action_log.iter().rev().take(200) {
                        ui.small(format!("{}  {}", format_log_time(entry.ts), entry.message));
                    }
                }
            });
        });
    }

    fn ui_quests(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading("FTBQuests Workspace");
            let chapters = self.quest_files.iter().filter(|f| f.kind == QuestFileKind::Chapter).count();
            ui.label(format!("{} files / {} chapters", self.quest_files.len(), chapters));
            ui.separator();
            ui.label("Mode:");
            ui.selectable_value(&mut self.quest_edit_mode, QuestEditMode::Visual, "Visual (no-code)");
            ui.selectable_value(&mut self.quest_edit_mode, QuestEditMode::Code, "Code (raw)");
            let code_label = if self.show_code_editor { "Hide code panel" } else { "Show code panel" };
            if ui.button(code_label).clicked() { self.show_code_editor = !self.show_code_editor; }
            ui.checkbox(&mut self.show_quest_map, "Show map");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                egui::ComboBox::from_id_salt("quests_view").selected_text("⚙ View").show_ui(ui, |ui| {
                    ui.checkbox(&mut self.ui.quests_browser, "Quest browser");
                    ui.checkbox(&mut self.ui.quests_editor, "Editor/details panel");
                    ui.checkbox(&mut self.ui.quests_assets, "Quest assets panel");
                    if ui.button("Show all").clicked() { self.ui = UiVisibility::default_on(); }
                });
            });
        });
        ui.separator();

        if self.quest_files.is_empty() {
            ui.label("No FTBQuests data found. Load a modpack with config/ftbquests/quests (or defaultconfigs/ftbquests/quests).");
            return;
        }

        let file_list: Vec<(usize, String, QuestFileKind, usize, crate::quests::model::FileFormat)> = self.quest_files.iter().enumerate()
            .map(|(i, f)| (i, f.display_title(), f.kind.clone(), f.quest_count(), f.format)).collect();

        if self.ui.quests_browser {
        egui::SidePanel::left("quests_files").resizable(true).default_width(280.0).width_range(40.0..=1600.0).show_inside(ui, |ui| {
            ui.label("Chapters / pages");
            ui.small("Select a chapter to view its map. Quests are grouped under their chapter.");
            ui.separator();
            egui::ScrollArea::vertical().auto_shrink([false,false]).show(ui, |ui| {
                for (i, title, kind, qcount, fmt) in &file_list {
                    match kind {
                        QuestFileKind::Chapter => {
                            let selected_file = self.selected_quest_file == Some(*i);
                            let (header, hover) = if let Some(qf) = self.quest_files.get(*i) {
                                let hint = qf.unresolved_name_hint();
                                (format!("📘 {} ({} quests)", title, qcount), hint)
                            } else {
                                (format!("📘 {} ({} quests)", title, qcount), String::new())
                            };
                            let collapsing = egui::CollapsingHeader::new(header)
                                .default_open(selected_file)
                                .id_salt(("chapter_hdr", *i))
                                .show(ui, |ui| {
                                    if ui.selectable_label(selected_file && self.selected_quest.is_none(), "Open chapter map").clicked() {
                                        self.selected_quest_file = Some(*i);
                                        self.selected_quest = None;
                                        self.selected_task = None;
                                        self.selected_reward = None;
                                        self.reload_selected_quest_editor();
                                        self.quest_message.clear();
                                    }
                                    if let Some(qf) = self.quest_files.get(*i) {
                                        let summaries = crate::quests::model::summarize_quests_with_lang(&qf.root, &qf.lang);
                                        for q in summaries {
                                            let qname = if q.title.is_empty() {
                                                if !q.subtitle.is_empty() { q.subtitle.clone() }
                                                else if !q.icon.is_empty() { q.icon.rsplit(':').next().unwrap_or("Quest").replace('_', " ") }
                                                else { format!("Quest #{}", q.index + 1) }
                                            } else { q.title.clone() };
                                            let qsel = self.selected_quest_file == Some(*i) && self.selected_quest == Some(q.index);
                                            let icon_prefix = if q.icon.is_empty() { "  • ".to_string() } else { "  ◆ ".to_string() };
                                            let resp = ui.selectable_label(qsel, format!("{}{}", icon_prefix, qname));
                                            let hover = if q.raw_title.trim().is_empty() {
                                                format!("ID: {}", q.id)
                                            } else {
                                                format!("ID: {}\nRaw title: {}", q.id, q.raw_title)
                                            };
                                            let resp = resp.on_hover_text(hover);
                                            if resp.clicked() {
                                                self.selected_quest_file = Some(*i);
                                                self.selected_quest = Some(q.index);
                                                self.selected_task = None;
                                                self.selected_reward = None;
                                                self.selected_reward_table_entry = None;
                                                self.reload_selected_quest_editor();
                                                self.quest_message.clear();
                                            }
                                        }
                                    }
                                });
                            let hdr = collapsing.header_response.on_hover_text(if hover.is_empty() { "Chapter".to_string() } else { hover.clone() });
                            if hdr.clicked() && !selected_file {
                                // selecting chapter header also opens it
                                self.selected_quest_file = Some(*i);
                                self.selected_quest = None;
                                self.selected_task = None;
                                self.selected_reward = None;
                                self.selected_reward_table_entry = None;
                                self.selected_quest_image = None;
                                self.reload_selected_quest_editor();
                                self.quest_message.clear();
                            }
                        }
                        _ => {
                            let label = match kind {
                                QuestFileKind::Data => format!("⚙ {} [{}]", title, fmt.label()),
                                QuestFileKind::ChapterGroups => format!("🗂 {} [{}]", title, fmt.label()),
                                QuestFileKind::RewardTable => format!("🎁 {} [{}]", title, fmt.label()),
                                QuestFileKind::Lang => format!("🌐 {} [{}]", title, fmt.label()),
                                QuestFileKind::Other => format!("📄 {} [{}]", title, fmt.label()),
                                QuestFileKind::Chapter => unreachable!(),
                            };
                            let selected = self.selected_quest_file == Some(*i);
                            if ui.selectable_label(selected, label).clicked() {
                                self.selected_quest_file = Some(*i);
                                self.selected_quest = None;
                                self.selected_task = None;
                                self.selected_reward = None;
                                self.selected_reward_table_entry = None;
                                self.selected_quest_image = None;
                                self.reload_selected_quest_editor();
                                self.quest_message.clear();
                            }
                        }
                    }
                }
            });
        });
        }

        if self.ui.quests_editor {
        egui::SidePanel::right("quest_detail").resizable(true).default_width(470.0).width_range(60.0..=1600.0).show_inside(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Editor").strong());
                if self.quest_editor_dirty { ui.colored_label(egui::Color32::YELLOW, "unsaved changes"); }
            });
            ui.horizontal_wrapped(|ui| {
                if ui.button("Save file to disk").clicked() { self.save_current_quest_file(); }
                if ui.button("Reload editor").clicked() { self.reload_selected_quest_editor(); self.quest_message = "Reloaded editor from in-memory file state.".into(); }
                if ui.button("Add new quest").clicked() { self.add_new_quest(); }
                if ui.button("Auto-layout grid").clicked() { self.auto_layout_selected_chapter(); }
            });
            if !self.quest_message.is_empty() {
                ui.colored_label(egui::Color32::LIGHT_BLUE, &self.quest_message);
            }
            ui.separator();

            if self.quest_edit_mode == QuestEditMode::Visual {
                self.ui_quest_visual_editor(ui);
            } else {
                ui.label("Code mode. Raw data is hidden by default; use the top button to show it.");
            }

            if self.show_code_editor {
                ui.add_space(8.0);
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Raw code (SNBT/JSON)").strong());
                    if ui.button("Apply raw to memory").clicked() { self.apply_quest_editor(); }
                });
                ui.small("Advanced: raw quest/file data. Apply to memory, then Save file to disk.");
                egui::ScrollArea::both().auto_shrink([false,false]).id_salt("quest_editor_scroll").show(ui, |ui| {
                    let _resp = ui.add(
                        egui::TextEdit::multiline(&mut self.quest_editor_raw)
                            .font(egui::TextStyle::Monospace)
                            .code_editor()
                            .desired_width(f32::INFINITY)
                            .desired_rows(24)
                            .lock_focus(true)
                    );
                });
            }

            ui.add_space(8.0);
            ui.separator();
            if self.ui.quests_assets {
                self.ui_quest_assets_panel(ui);
            } else {
                ui.small("Quest assets panel hidden (enable in ⚙ View).");
            }
        });
        }

        egui::CentralPanel::default().show_inside(ui, |ui| {
            let Some(qf_idx) = self.selected_quest_file else {
                ui.label("Select a quest file from the left.");
                return;
            };
            let Some(qf) = self.quest_files.get(qf_idx).cloned() else { return; };

            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(qf.display_title()).strong());
                ui.label(format!("[{}]", qf.format.label()));
                ui.small(format!("{}", qf.path.display()));
                if ui.small_button("Open file location").clicked() {
                    open_file_location(&qf.path);
                }
            });
            ui.separator();

            match qf.kind {
                QuestFileKind::Chapter => {
                    ui.horizontal(|ui| {
                        ui.label("Filter quests:");
                        ui.text_edit_singleline(&mut self.quest_filter);
                    });
                    if ui.button("Open quest file location").clicked() {
                        open_file_location(&qf.path);
                    }
                    let summaries = crate::quests::model::summarize_quests_with_lang(&qf.root, &qf.lang);
                    let filter = self.quest_filter.to_lowercase();
                    let mut clicked_quest: Option<usize> = None;
                    if self.show_quest_map {
                        let mut map_images: Vec<QuestMapImage> = Vec::new();
                        if let Some(list) = qf.root.get("images").and_then(|v| v.as_list()) {
                            for (img_idx, img) in list.iter().enumerate() {
                                let path = img.get_str("image").unwrap_or("").to_string();
                                if path.is_empty() { continue; }
                                map_images.push(QuestMapImage {
                                    index: img_idx,
                                    path: path.clone(),
                                    x: img.get_f64("x").unwrap_or(0.0),
                                    y: img.get_f64("y").unwrap_or(0.0),
                                    w: img.get_f64("width").unwrap_or(1.0),
                                    h: img.get_f64("height").unwrap_or(1.0),
                                    rotation: img.get_f64("rotation").unwrap_or(0.0),
                                    order: img.get_i64("order").unwrap_or(0),
                                });
                            }
                        }
                        map_images.sort_by_key(|m| m.order);
                        let asset_roots = self.modpack.as_ref().map(|m| m.asset_roots.clone()).unwrap_or_default();
                        ui.group(|ui| {
                            ui.label(egui::RichText::new("Quest map (x/y, 0,0 is center)").strong());
                            ui.small("Drag to pan. Scroll to zoom. Click a node to select. Chapter art images are rendered in this view.");
                            clicked_quest = self.quest_map_ui(ui, &summaries, &map_images, &asset_roots);
                        });
                        ui.add_space(6.0);
                    }
                    ui.label(egui::RichText::new("Quest list").small().weak());
                    egui::ScrollArea::vertical().auto_shrink([false,false]).id_salt("quest_list").max_height(ui.available_height().max(120.0)).show(ui, |ui| {
                        egui::Grid::new("quest_grid").striped(true).min_col_width(40.0).show(ui, |ui| {
                            ui.strong("#"); ui.strong("Title"); ui.strong("Icon"); ui.strong("Pos"); ui.strong("Deps"); ui.strong("Tasks"); ui.strong("Rewards"); ui.strong("ID"); ui.end_row();
                            for q in &summaries {
                                let hay = format!("{} {} {} {} {}", q.id, q.title, q.raw_title, q.subtitle, q.icon).to_lowercase();
                                if !filter.is_empty() && !hay.contains(&filter) { continue; }
                                let selected = self.selected_quest == Some(q.index);
                                if ui.selectable_label(selected, q.index.to_string()).clicked() {
                                    clicked_quest = Some(q.index);
                                }
                                let qname = if q.title.is_empty() {
                                    if !q.subtitle.is_empty() { q.subtitle.clone() }
                                    else if !q.icon.is_empty() { q.icon.rsplit(':').next().unwrap_or("Quest").replace('_', " ") }
                                    else { format!("Quest #{}", q.index + 1) }
                                } else { q.title.clone() };
                                let title_resp = ui.label(qname);
                                let hover = if q.raw_title.trim().is_empty() { format!("ID: {}", q.id) } else { format!("ID: {}\nRaw title: {}", q.id, q.raw_title) };
                                title_resp.on_hover_text(hover);
                                ui.label(if q.icon.is_empty() { "-" } else { &q.icon });
                                ui.label(format!("{:.1}, {:.1}", q.x, q.y));
                                ui.label(if q.dependencies.is_empty() { "-".into() } else { format!("{}", q.dependencies.len()) });
                                ui.label(q.task_count.to_string());
                                ui.label(q.reward_count.to_string());
                                ui.monospace(&q.id);
                                ui.end_row();
                            }
                        });
                    });
                    if let Some(idx) = clicked_quest {
                        self.selected_quest = Some(idx);
                        self.selected_task = None;
                        self.selected_reward = None;
                        self.selected_reward_table_entry = None;
                        self.reload_selected_quest_editor();
                    }
                }
                _ => {
                    ui.label("Non-chapter file. Use Visual mode for basic fields or the Code panel for full raw editing.");
                    ui.label("After edits: Save file to disk.");
                    if let Some(title) = qf.root.get_str("title") { ui.label(format!("title: {}", title)); }
                    if let Some(icon) = qf.root.get_str("icon") { ui.label(format!("icon: {}", icon)); }
                }
            }
        });
    }


    fn selected_quest_mut(&mut self) -> Option<&mut snbt::SnbtValue> {
        let qf_idx = self.selected_quest_file?;
        let qidx = self.selected_quest?;
        let qf = self.quest_files.get_mut(qf_idx)?;
        let quests = qf.root.get("quests")?.as_list()?;
        if qidx >= quests.len() { return None; }
        let quests = qf.root.get_mut("quests")?;
        let list = quests.as_list_mut()?;
        list.get_mut(qidx)
    }

    fn selected_quest_ref(&self) -> Option<&snbt::SnbtValue> {
        let qf_idx = self.selected_quest_file?;
        let qidx = self.selected_quest?;
        let qf = self.quest_files.get(qf_idx)?;
        qf.root.get("quests")?.as_list()?.get(qidx)
    }

    fn ui_quest_visual_editor(&mut self, ui: &mut egui::Ui) {
        let Some(qf_idx) = self.selected_quest_file else {
            ui.label("Select a quest file.");
            return;
        };
        let Some(kind) = self.quest_files.get(qf_idx).map(|f| f.kind.clone()) else { return; };

        if kind == QuestFileKind::RewardTable {
            self.ui_reward_table_editor(ui);
            return;
        }

        if kind != QuestFileKind::Chapter {
            let Some(qf) = self.quest_files.get_mut(qf_idx) else { return; };
            ui.label("Visual fields (file-level). Unknown fields are preserved.");
            ui.add_space(4.0);
            let mut changed = false;
            let mut title = qf.root.get_str("title").unwrap_or("").to_string();
            let mut icon = qf.root.get_str("icon").unwrap_or("").to_string();
            egui::Grid::new("file_fields").num_columns(2).spacing([8.0,6.0]).show(ui, |ui| {
                ui.label("Title"); if ui.text_edit_singleline(&mut title).changed() { changed = true; } ui.end_row();
                ui.label("Icon"); if ui.text_edit_singleline(&mut icon).changed() { changed = true; } ui.end_row();
            });
            if changed {
                if title.is_empty() { qf.root.remove("title"); } else { qf.root.set("title", snbt::SnbtValue::String(title)); }
                if icon.is_empty() { qf.root.remove("icon"); } else { qf.root.set("icon", snbt::SnbtValue::String(icon)); }
                self.quest_editor_dirty = true;
                self.quest_message = "Edited file fields (not saved to disk yet).".into();
                self.reload_selected_quest_editor();
                self.quest_editor_dirty = true;
            }
            ui.add_space(8.0);
            ui.small("Use the raw code panel toggle for full structure.");
            return;
        }

        let Some(qidx) = self.selected_quest else {
            ui.label("Select a quest from the list/map to edit it.");
            ui.small("Tip: click a node on the map or a row in the list.");
            return;
        };

        let Some(q) = self.selected_quest_ref().cloned() else {
            ui.label("Selected quest not found.");
            return;
        };

        let quest_id = q.get_str("id").unwrap_or("").to_string();
        let chapter_id = self.quest_files.get(qf_idx).and_then(|f| f.root.get_str("id")).unwrap_or("").to_string();
        let uses_lang = !self.quest_files.get(qf_idx).map(|f| f.lang.is_empty()).unwrap_or(true);

        ui.label(egui::RichText::new(format!("Quest #{}  ({})", qidx, if quest_id.is_empty() { "?" } else { &quest_id })).strong());
        ui.small("Edits apply to memory. Save file to disk when ready.");
        ui.add_space(6.0);

        let mut title = q.get_str("title").unwrap_or("").to_string();
        let mut subtitle = q.get_str("subtitle").unwrap_or("").to_string();
        let mut icon = model::quest_icon(&q);
        let mut x = q.get_f64("x").unwrap_or(0.0);
        let mut y = q.get_f64("y").unwrap_or(0.0);
        let mut shape = q.get_str("shape").unwrap_or("").to_string();
        let mut size = q.get_f64("size").unwrap_or(1.0);
        let mut desc = q.get("description").and_then(|v| v.as_list())
            .map(|l| l.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect::<Vec<_>>().join("\n"))
            .or_else(|| q.get_str("description").map(|s| s.to_string()))
            .unwrap_or_default();
        let mut deps = q.get("dependencies").and_then(|v| v.as_list())
            .map(|l| l.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect::<Vec<_>>().join("\n"))
            .unwrap_or_default();

        let mut changed = false;
        egui::Grid::new("quest_fields").num_columns(2).spacing([8.0,6.0]).show(ui, |ui| {
            ui.label("Title"); if ui.text_edit_singleline(&mut title).changed() { changed = true; } ui.end_row();
            ui.label("Subtitle"); if ui.text_edit_singleline(&mut subtitle).changed() { changed = true; } ui.end_row();
            ui.label("Icon (item id)"); if ui.text_edit_singleline(&mut icon).changed() { changed = true; } ui.end_row();
            ui.label("X (0 = center)"); if ui.add(egui::DragValue::new(&mut x).speed(0.1)).changed() { changed = true; } ui.end_row();
            ui.label("Y (0 = center)"); if ui.add(egui::DragValue::new(&mut y).speed(0.1)).changed() { changed = true; } ui.end_row();
            ui.label("Shape"); if ui.text_edit_singleline(&mut shape).changed() { changed = true; } ui.end_row();
            ui.label("Size"); if ui.add(egui::DragValue::new(&mut size).speed(0.1).range(0.1..=10.0)).changed() { changed = true; } ui.end_row();
        });
        ui.add_space(4.0);
        ui.label("Description (one line per entry):");
        if ui.add(egui::TextEdit::multiline(&mut desc).desired_rows(3).desired_width(f32::INFINITY)).changed() { changed = true; }
        ui.label("Dependencies (one quest ID per line):");
        if ui.add(egui::TextEdit::multiline(&mut deps).desired_rows(2).desired_width(f32::INFINITY)).changed() { changed = true; }

        if changed {
            if let Some(quest) = self.selected_quest_mut() {
                set_or_remove_str(quest, "title", &title);
                set_or_remove_str(quest, "subtitle", &subtitle);
                let existing_icon_obj = matches!(quest.get("icon"), Some(snbt::SnbtValue::Compound(_)));
                if icon.trim().is_empty() {
                    quest.remove("icon");
                } else if existing_icon_obj {
                    if let Some(snbt::SnbtValue::Compound(entries)) = quest.get_mut("icon") {
                        if let Some(e) = entries.iter_mut().find(|(k,_)| k=="id" || k=="item") { e.1 = snbt::SnbtValue::String(icon.clone()); }
                        else { entries.push(("id".into(), snbt::SnbtValue::String(icon.clone()))); }
                    }
                } else {
                    quest.set("icon", snbt::SnbtValue::String(icon.clone()));
                }
                quest.set("x", snbt::SnbtValue::Double(x));
                quest.set("y", snbt::SnbtValue::Double(y));
                set_or_remove_str(quest, "shape", &shape);
                if (size - 1.0).abs() < 0.0001 { quest.remove("size"); } else { quest.set("size", snbt::SnbtValue::Double(size)); }

                let desc_lines: Vec<snbt::SnbtValue> = desc.lines().map(|l| snbt::SnbtValue::String(l.to_string())).collect();
                if desc_lines.is_empty() { quest.remove("description"); } else { quest.set("description", snbt::SnbtValue::List(desc_lines)); }

                let dep_list: Vec<snbt::SnbtValue> = deps.lines().map(|l| l.trim()).filter(|l| !l.is_empty()).map(|l| snbt::SnbtValue::String(l.to_string())).collect();
                if dep_list.is_empty() { quest.remove("dependencies"); } else { quest.set("dependencies", snbt::SnbtValue::List(dep_list)); }
            }
            self.quest_editor_dirty = true;
            self.quest_message = "Edited quest (not saved to disk yet).".into();
            self.reload_selected_quest_editor();
            self.quest_editor_dirty = true;
        }

        ui.add_space(8.0);
        ui.separator();
        ui.label(egui::RichText::new("Lang / names").strong());
        ui.small("Generate lang keys for this quest (useful for ATM-style packs). This writes to lang/en_us.snbt in the quest folder.");
        ui.checkbox(&mut self.allow_lang_key_overwrite, "Allow overwriting existing lang keys (dup key override)");
        if ui.button("Create/Update lang entry for this quest").clicked() {
            self.create_lang_entry_for_selected_quest();
        }
        if uses_lang && !quest_id.is_empty() {
            ui.small(format!("Title key: {} | Subtitle key: {} | Desc key: {}", model::quest_title_key(&quest_id), model::quest_subtitle_key(&quest_id), model::quest_desc_key(&quest_id)));
        } else if !quest_id.is_empty() {
            ui.small(format!("Suggested keys: {} / {}", model::quest_title_key(&quest_id), model::quest_subtitle_key(&quest_id)));
        }
        if !chapter_id.is_empty() {
            ui.small(format!("Chapter title key: {}", model::chapter_title_key(&chapter_id)));
        }

        ui.add_space(8.0);
        ui.separator();
        ui.label(egui::RichText::new("Tasks").strong());
        self.ui_quest_tasks_editor(ui);

        ui.add_space(8.0);
        ui.separator();
        ui.label(egui::RichText::new("Rewards").strong());
        self.ui_quest_rewards_editor(ui);
    }

    fn ui_reward_table_editor(&mut self, ui: &mut egui::Ui) {
        let Some(qf_idx) = self.selected_quest_file else {
            ui.label("Select a reward table file.");
            return;
        };
        let Some((path, root, format)) = self.quest_files.get(qf_idx).map(|f| (f.path.clone(), f.root.clone(), f.format)) else {
            return;
        };

        let mut root = root;
        let mut changed = false;

        ui.label(egui::RichText::new("Reward table").strong());
        ui.small(format!("{} [{}]", path.display(), format.label()));
        ui.add_space(4.0);

        let mut title = root.get_str("title").unwrap_or("").to_string();
        let mut icon = root.get("icon").map(model::item_display_id).unwrap_or_default();
        let mut loot_size = root.get_i64("loot_size").unwrap_or(1);
        let mut hide_tooltip = root.get_bool("hide_tooltip").unwrap_or(false);
        let mut use_title = root.get_bool("use_title").unwrap_or(false);

        egui::Grid::new("reward_table_fields").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
            ui.label("Title");
            if ui.text_edit_singleline(&mut title).changed() { changed = true; }
            ui.end_row();
            ui.label("Icon");
            if ui.text_edit_singleline(&mut icon).changed() { changed = true; }
            ui.end_row();
            ui.label("Loot size");
            if ui.add(egui::DragValue::new(&mut loot_size).range(1..=9999)).changed() { changed = true; }
            ui.end_row();
            ui.label("Hide tooltip");
            if ui.checkbox(&mut hide_tooltip, "").changed() { changed = true; }
            ui.end_row();
            ui.label("Use title");
            if ui.checkbox(&mut use_title, "").changed() { changed = true; }
            ui.end_row();
        });

        if title.is_empty() { root.remove("title"); } else { root.set("title", snbt::SnbtValue::String(title)); }
        if icon.is_empty() { root.remove("icon"); } else { root.set("icon", snbt::SnbtValue::String(icon)); }
        root.set("loot_size", snbt::SnbtValue::Long(loot_size.max(1)));
        if hide_tooltip { root.set("hide_tooltip", snbt::SnbtValue::Bool(true)); } else { root.remove("hide_tooltip"); }
        if use_title { root.set("use_title", snbt::SnbtValue::Bool(true)); } else { root.remove("use_title"); }

        ui.add_space(8.0);
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("Rewards / loot entries").strong());
            if ui.button("+ Item").clicked() {
                let mut list = root.get("rewards").and_then(|v| v.as_list()).cloned().unwrap_or_default();
                list.push(default_reward_table_item());
                self.selected_reward_table_entry = Some(list.len().saturating_sub(1));
                root.set("rewards", snbt::SnbtValue::List(list));
                changed = true;
            }
            if ui.button("+ XP").clicked() {
                let mut list = root.get("rewards").and_then(|v| v.as_list()).cloned().unwrap_or_default();
                list.push(snbt::SnbtValue::Compound(vec![
                    ("type".into(), snbt::SnbtValue::String("xp".into())),
                    ("xp".into(), snbt::SnbtValue::Long(10)),
                ]));
                self.selected_reward_table_entry = Some(list.len().saturating_sub(1));
                root.set("rewards", snbt::SnbtValue::List(list));
                changed = true;
            }
            if ui.button("+ Command").clicked() {
                let mut list = root.get("rewards").and_then(|v| v.as_list()).cloned().unwrap_or_default();
                list.push(snbt::SnbtValue::Compound(vec![
                    ("type".into(), snbt::SnbtValue::String("command".into())),
                    ("command".into(), snbt::SnbtValue::String(String::new())),
                ]));
                self.selected_reward_table_entry = Some(list.len().saturating_sub(1));
                root.set("rewards", snbt::SnbtValue::List(list));
                changed = true;
            }
        });

        let rewards = root.get("rewards").and_then(|v| v.as_list()).cloned().unwrap_or_default();
        ui.small(format!("{} entr{} (each entry can have weight/count/random_bonus depending on type)", rewards.len(), if rewards.len() == 1 { "y" } else { "ies" }));
        if rewards.is_empty() {
            ui.label("No rewards in this table yet.");
        } else {
            egui::ScrollArea::vertical().id_salt("reward_table_entries").max_height(180.0).show(ui, |ui| {
                for (i, r) in rewards.iter().enumerate() {
                    let selected = self.selected_reward_table_entry == Some(i);
                    let label = format!("#{} {}", i, model::reward_summary(r));
                    if ui.selectable_label(selected, label).clicked() {
                        self.selected_reward_table_entry = Some(i);
                    }
                }
            });
        }

        let mut delete_idx: Option<usize> = None;
        let mut move_up: Option<usize> = None;
        let mut move_down: Option<usize> = None;
        let selected_idx = self.selected_reward_table_entry.filter(|i| *i < rewards.len());
        if let Some(ridx) = selected_idx {
            let reward = rewards[ridx].clone();
            ui.add_space(6.0);
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(format!("Entry #{}", ridx)).strong());
                    if ui.button("Move up").clicked() && ridx > 0 { move_up = Some(ridx); }
                    if ui.button("Move down").clicked() && ridx + 1 < rewards.len() { move_down = Some(ridx); }
                    if ui.button("Delete entry").clicked() { delete_idx = Some(ridx); }
                });

                let mut rtype = reward.get_str("type").unwrap_or("item").to_string();
                let mut item_id = reward.get("item").map(model::item_display_id).unwrap_or_default();
                let mut count = reward.get_i64("count").unwrap_or(1);
                let mut weight = reward.get_f64("weight").unwrap_or(1.0) as f32;
                let mut random_bonus = reward.get_i64("random_bonus").unwrap_or(0);
                let mut xp = reward.get_i64("xp").or_else(|| reward.get_i64("xp_levels")).unwrap_or(0);
                let mut command = reward.get_str("command").unwrap_or("").to_string();
                let mut table = reward.get_str("table_id").or_else(|| reward.get_str("loot_table")).unwrap_or("").to_string();
                let mut local_changed = false;

                egui::Grid::new("reward_table_entry_fields").num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
                    ui.label("Type");
                    egui::ComboBox::from_id_salt("reward_table_entry_type").selected_text(&rtype).show_ui(ui, |ui| {
                        for opt in ["item", "xp", "xp_levels", "command", "loot", "random", "choice"] {
                            if ui.selectable_value(&mut rtype, opt.to_string(), opt).clicked() { local_changed = true; }
                        }
                    });
                    ui.end_row();

                    match rtype.as_str() {
                        "item" => {
                            ui.label("Item ID");
                            if ui.text_edit_singleline(&mut item_id).changed() { local_changed = true; }
                            ui.end_row();
                            ui.label("Count");
                            if ui.add(egui::DragValue::new(&mut count).range(1..=999999)).changed() { local_changed = true; }
                            ui.end_row();
                            ui.label("Weight");
                            if ui.add(egui::DragValue::new(&mut weight).range(0.0..=999999.0).speed(0.1)).changed() { local_changed = true; }
                            ui.end_row();
                            ui.label("Random bonus");
                            if ui.add(egui::DragValue::new(&mut random_bonus).range(0..=999999)).changed() { local_changed = true; }
                            ui.end_row();
                        }
                        "xp" | "xp_levels" => {
                            ui.label("Amount");
                            if ui.add(egui::DragValue::new(&mut xp).range(0..=9999999)).changed() { local_changed = true; }
                            ui.end_row();
                            ui.label("Weight");
                            if ui.add(egui::DragValue::new(&mut weight).range(0.0..=999999.0).speed(0.1)).changed() { local_changed = true; }
                            ui.end_row();
                        }
                        "command" => {
                            ui.label("Command");
                            if ui.add(egui::TextEdit::multiline(&mut command).desired_rows(2).desired_width(f32::INFINITY)).changed() { local_changed = true; }
                            ui.end_row();
                            ui.label("Weight");
                            if ui.add(egui::DragValue::new(&mut weight).range(0.0..=999999.0).speed(0.1)).changed() { local_changed = true; }
                            ui.end_row();
                        }
                        "loot" | "random" | "choice" => {
                            ui.label("Table ID");
                            if ui.text_edit_singleline(&mut table).changed() { local_changed = true; }
                            ui.end_row();
                        }
                        _ => {
                            ui.label("Fields");
                            ui.small("Use the raw code panel for this reward type.");
                            ui.end_row();
                        }
                    }
                });

                if local_changed {
                    let mut list = root.get("rewards").and_then(|v| v.as_list()).cloned().unwrap_or_default();
                    if let Some(rm) = list.get_mut(ridx) {
                        rm.set("type", snbt::SnbtValue::String(rtype.clone()));
                        match rtype.as_str() {
                            "item" => {
                                rm.set("item", snbt::SnbtValue::String(item_id.clone()));
                                if count <= 1 { rm.remove("count"); } else { rm.set("count", snbt::SnbtValue::Long(count)); }
                                if (weight - 1.0).abs() < f32::EPSILON { rm.remove("weight"); } else { rm.set("weight", snbt::SnbtValue::Double(weight as f64)); }
                                if random_bonus <= 0 { rm.remove("random_bonus"); } else { rm.set("random_bonus", snbt::SnbtValue::Long(random_bonus)); }
                                rm.remove("xp"); rm.remove("xp_levels"); rm.remove("command"); rm.remove("table_id"); rm.remove("loot_table");
                            }
                            "xp" => {
                                rm.set("xp", snbt::SnbtValue::Long(xp)); rm.remove("xp_levels");
                                if (weight - 1.0).abs() < f32::EPSILON { rm.remove("weight"); } else { rm.set("weight", snbt::SnbtValue::Double(weight as f64)); }
                                rm.remove("item"); rm.remove("count"); rm.remove("random_bonus"); rm.remove("command"); rm.remove("table_id"); rm.remove("loot_table");
                            }
                            "xp_levels" => {
                                rm.set("xp_levels", snbt::SnbtValue::Long(xp)); rm.remove("xp");
                                if (weight - 1.0).abs() < f32::EPSILON { rm.remove("weight"); } else { rm.set("weight", snbt::SnbtValue::Double(weight as f64)); }
                                rm.remove("item"); rm.remove("count"); rm.remove("random_bonus"); rm.remove("command"); rm.remove("table_id"); rm.remove("loot_table");
                            }
                            "command" => {
                                rm.set("command", snbt::SnbtValue::String(command));
                                if (weight - 1.0).abs() < f32::EPSILON { rm.remove("weight"); } else { rm.set("weight", snbt::SnbtValue::Double(weight as f64)); }
                                rm.remove("item"); rm.remove("count"); rm.remove("random_bonus"); rm.remove("xp"); rm.remove("xp_levels"); rm.remove("table_id"); rm.remove("loot_table");
                            }
                            "loot" | "random" | "choice" => {
                                rm.set("table_id", snbt::SnbtValue::String(table));
                                rm.remove("item"); rm.remove("count"); rm.remove("random_bonus"); rm.remove("xp"); rm.remove("xp_levels"); rm.remove("command"); rm.remove("loot_table");
                            }
                            _ => {}
                        }
                    }
                    root.set("rewards", snbt::SnbtValue::List(list));
                    changed = true;
                }
                ui.small("For NBT/components/advanced fields, use the raw code panel.");
            });
        } else {
            ui.small("Select an entry to edit.");
        }

        if let Some(idx) = delete_idx {
            let mut list = root.get("rewards").and_then(|v| v.as_list()).cloned().unwrap_or_default();
            if idx < list.len() { list.remove(idx); }
            root.set("rewards", snbt::SnbtValue::List(list));
            self.selected_reward_table_entry = None;
            changed = true;
        }
        if let Some(idx) = move_up {
            let mut list = root.get("rewards").and_then(|v| v.as_list()).cloned().unwrap_or_default();
            if idx > 0 && idx < list.len() { list.swap(idx - 1, idx); self.selected_reward_table_entry = Some(idx - 1); }
            root.set("rewards", snbt::SnbtValue::List(list));
            changed = true;
        }
        if let Some(idx) = move_down {
            let mut list = root.get("rewards").and_then(|v| v.as_list()).cloned().unwrap_or_default();
            if idx + 1 < list.len() { list.swap(idx, idx + 1); self.selected_reward_table_entry = Some(idx + 1); }
            root.set("rewards", snbt::SnbtValue::List(list));
            changed = true;
        }

        if changed {
            if let Some(qf) = self.quest_files.get_mut(qf_idx) {
                qf.root = root;
            }
            self.quest_editor_dirty = true;
            self.quest_message = "Edited reward table (not saved to disk yet).".into();
            self.reload_selected_quest_editor();
            self.quest_editor_dirty = true;
        }
    }

    fn ui_quest_tasks_editor(&mut self, ui: &mut egui::Ui) {
        let Some(q) = self.selected_quest_ref().cloned() else { return; };
        let tasks = q.get("tasks").and_then(|v| v.as_list()).cloned().unwrap_or_default();
        ui.horizontal_wrapped(|ui| {
            ui.small(format!("{} task(s)", tasks.len()));
            if ui.button("+ Item").clicked() { self.add_task("item"); }
            if ui.button("+ Checkmark").clicked() { self.add_task("checkmark"); }
            if ui.button("+ Kill").clicked() { self.add_task("kill"); }
            if ui.button("+ Advancement").clicked() { self.add_task("advancement"); }
        });
        for (i, t) in tasks.iter().enumerate() {
            let selected = self.selected_task == Some(i);
            let label = format!("#{} {}", i, model::task_summary(t));
            if ui.selectable_label(selected, label).clicked() { self.selected_task = Some(i); }
        }
        let Some(tidx) = self.selected_task else { ui.small("Select a task to edit."); return; };
        if tidx >= tasks.len() { self.selected_task = None; return; }
        let task = tasks[tidx].clone();
        ui.add_space(4.0);
        ui.group(|ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(format!("Task #{}", tidx)).strong());
                if ui.button("Delete task").clicked() { self.delete_task(tidx); return; }
            });
            let mut task_type = task.get_str("type").unwrap_or("item").to_string();
            let mut changed = false;
            egui::Grid::new("task_type_grid").num_columns(2).spacing([8.0,4.0]).show(ui, |ui| {
                ui.label("Type");
                egui::ComboBox::from_id_salt("task_type").selected_text(&task_type).show_ui(ui, |ui| {
                    for opt in ["item","checkmark","kill","advancement","xp","dimension","observation","location"] {
                        if ui.selectable_value(&mut task_type, opt.to_string(), opt).clicked() { changed = true; }
                    }
                });
                ui.end_row();
            });
            let mut item_id = task.get("item").map(model::item_display_id).unwrap_or_default();
            let mut count = task.get_i64("count").unwrap_or(1);
            let mut entity = task.get_str("entity").unwrap_or("").to_string();
            let mut value = task.get_i64("value").unwrap_or(1);
            let mut advancement = task.get_str("advancement").unwrap_or("").to_string();
            let mut dimension = task.get_str("dimension").unwrap_or("").to_string();
            egui::Grid::new("task_fields2").num_columns(2).spacing([8.0,4.0]).show(ui, |ui| {
                match task_type.as_str() {
                    "item" => {
                        ui.label("Item ID"); if ui.text_edit_singleline(&mut item_id).changed() { changed = true; } ui.end_row();
                        ui.label("Count"); if ui.add(egui::DragValue::new(&mut count).range(1..=999999)).changed() { changed = true; } ui.end_row();
                    }
                    "kill" => {
                        ui.label("Entity"); if ui.text_edit_singleline(&mut entity).changed() { changed = true; } ui.end_row();
                        ui.label("Value"); if ui.add(egui::DragValue::new(&mut value).range(1..=999999)).changed() { changed = true; } ui.end_row();
                    }
                    "advancement" => { ui.label("Advancement"); if ui.text_edit_singleline(&mut advancement).changed() { changed = true; } ui.end_row(); }
                    "xp" => { ui.label("XP value"); if ui.add(egui::DragValue::new(&mut value).range(0..=9999999)).changed() { changed = true; } ui.end_row(); }
                    "dimension" => { ui.label("Dimension"); if ui.text_edit_singleline(&mut dimension).changed() { changed = true; } ui.end_row(); }
                    _ => { ui.label("Fields"); ui.small("Use raw code panel for this task type."); ui.end_row(); }
                }
            });
            if changed {
                if let Some(qm) = self.selected_quest_mut() {
                    if let Some(snbt::SnbtValue::List(list)) = qm.get_mut("tasks") {
                        if let Some(taskm) = list.get_mut(tidx) {
                            taskm.set("type", snbt::SnbtValue::String(task_type.clone()));
                            match task_type.as_str() {
                                "item" => {
                                    let had_obj = matches!(taskm.get("item"), Some(snbt::SnbtValue::Compound(_)));
                                    if had_obj {
                                        if let Some(snbt::SnbtValue::Compound(entries)) = taskm.get_mut("item") {
                                            if let Some(e) = entries.iter_mut().find(|(k,_)| k=="id" || k=="item") { e.1 = snbt::SnbtValue::String(item_id.clone()); }
                                            else { entries.push(("id".into(), snbt::SnbtValue::String(item_id.clone()))); }
                                        }
                                    } else {
                                        taskm.set("item", snbt::SnbtValue::String(item_id.clone()));
                                    }
                                    if count <= 1 { taskm.remove("count"); } else { taskm.set("count", snbt::SnbtValue::Long(count)); }
                                }
                                "kill" => { taskm.set("entity", snbt::SnbtValue::String(entity)); taskm.set("value", snbt::SnbtValue::Long(value)); }
                                "advancement" => { taskm.set("advancement", snbt::SnbtValue::String(advancement)); }
                                "xp" => { taskm.set("value", snbt::SnbtValue::Long(value)); }
                                "dimension" => { taskm.set("dimension", snbt::SnbtValue::String(dimension)); }
                                _ => {}
                            }
                        }
                    }
                }
                self.quest_editor_dirty = true;
                self.quest_message = "Edited task (not saved to disk yet).".into();
                self.reload_selected_quest_editor();
                self.quest_editor_dirty = true;
            }
            ui.small("For complex task fields (NBT matchers, etc.) use the raw code panel.");
        });
    }

    fn create_lang_entry_for_selected_quest(&mut self) {
        let Some(qf_idx) = self.selected_quest_file else { self.quest_message = "Select a chapter first.".into(); return; };
        let Some(quest_idx) = self.selected_quest else { self.quest_message = "Select a quest first.".into(); return; };
        let (chapter_path, chapter_root) = {
            let Some(qf) = self.quest_files.get(qf_idx) else { return; };
            (qf.path.clone(), qf.root.clone())
        };
        let Some(quests) = chapter_root.get("quests").and_then(|v| v.as_list()) else {
            self.quest_message = "Selected file has no quests list.".into(); return;
        };
        let Some(q) = quests.get(quest_idx) else { self.quest_message = "Quest not found.".into(); return; };

        let quest_id = q.get_str("id").unwrap_or("").trim().to_string();
        if quest_id.is_empty() {
            self.quest_message = "Quest has no id; cannot generate lang keys.".into();
            return;
        }

        let title = q.get_str("title").unwrap_or("").trim().to_string();
        let subtitle = q.get_str("subtitle").unwrap_or("").trim().to_string();
        let desc = q.get("description").and_then(|v| v.as_list())
            .map(|l| l.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect::<Vec<_>>().join("\n"))
            .or_else(|| q.get_str("description").map(|s| s.to_string()))
            .unwrap_or_default();

        if title.is_empty() && subtitle.is_empty() && desc.trim().is_empty() {
            self.quest_message = "Nothing to write: set a title/subtitle/description first.".into();
            return;
        }

        // Resolve quest dir (contains chapters/, lang/, data.snbt etc.)
        let quest_dir = chapter_path.parent().and_then(|p| p.parent()).map(|p| p.to_path_buf());
        let Some(quest_dir) = quest_dir else {
            self.quest_message = "Could not resolve quest directory for lang file.".into();
            return;
        };
        let lang_dir = quest_dir.join("lang");
        let lang_file = lang_dir.join("en_us.snbt");
        if let Err(e) = std::fs::create_dir_all(&lang_dir) {
            self.quest_message = format!("Failed to create lang dir: {e}").into();
            return;
        }

        let mut root = if lang_file.exists() {
            match std::fs::read_to_string(&lang_file) {
                Ok(text) => match crate::util::snbt::parse(&text) {
                    Ok(v) => v,
                    Err(e) => { self.quest_message = format!("Failed to parse {}: {e:#}", lang_file.display()); return; }
                },
                Err(e) => { self.quest_message = format!("Failed to read {}: {e}", lang_file.display()); return; }
            }
        } else {
            crate::util::snbt::SnbtValue::Compound(Vec::new())
        };

        let mut entries = match &root {
            crate::util::snbt::SnbtValue::Compound(m) => m.clone(),
            _ => { self.quest_message = "en_us.snbt root is not a compound/object; refusing to overwrite.".into(); return; }
        };

        let mut dupes: Vec<String> = Vec::new();
        let mut to_set: Vec<(String, String)> = Vec::new();
        let title_key = model::quest_title_key(&quest_id);
        let subtitle_key = model::quest_subtitle_key(&quest_id);
        let desc_key = model::quest_desc_key(&quest_id);

        if !title.is_empty() { to_set.push((title_key.clone(), title.clone())); }
        if !subtitle.is_empty() { to_set.push((subtitle_key.clone(), subtitle.clone())); }
        if !desc.trim().is_empty() { to_set.push((desc_key.clone(), desc.clone())); }

        // Also add chapter title key if chapter has a literal title and an id
        if let Some(ch_id) = chapter_root.get_str("id") {
            if let Some(ch_title) = chapter_root.get_str("title") {
                if !ch_title.trim().is_empty() && !ch_title.trim().starts_with('{') {
                    to_set.push((model::chapter_title_key(ch_id), ch_title.trim().to_string()));
                }
            }
        }

        for (k, _) in &to_set {
            if entries.iter().any(|(ek, _)| ek == k) {
                dupes.push(k.clone());
            }
        }
        if !dupes.is_empty() && !self.allow_lang_key_overwrite {
            dupes.sort();
            dupes.dedup();
            self.quest_message = format!("Duplicate lang key(s) exist (not written): {}. Enable 'Allow overwriting existing lang keys' to replace them.", dupes.join(", "));
            return;
        }

        for (k, v) in &to_set {
            if let Some(existing) = entries.iter_mut().find(|(ek, _)| ek == k) {
                existing.1 = crate::util::snbt::SnbtValue::String(v.clone());
            } else {
                entries.push((k.clone(), crate::util::snbt::SnbtValue::String(v.clone())));
            }
        }
        // Keep stable-ish ordering: sort by key
        entries.sort_by(|a,b| a.0.cmp(&b.0));
        root = crate::util::snbt::SnbtValue::Compound(entries);

        let text = crate::util::snbt::to_pretty_snbt(&root);
        if let Err(e) = std::fs::write(&lang_file, text) {
            self.quest_message = format!("Failed to write {}: {e}", lang_file.display());
            return;
        }

        // Update quest/chapter fields to reference keys (so it works in lang-based packs)
        if let Some(qf) = self.quest_files.get_mut(qf_idx) {
            if let Some(quests_val) = qf.root.get_mut("quests") {
                if let Some(list) = quests_val.as_list_mut() {
                    if let Some(quest_mut) = list.get_mut(quest_idx) {
                        if !title.is_empty() { quest_mut.set("title", crate::util::snbt::SnbtValue::String(title_key.clone())); }
                        if !subtitle.is_empty() { quest_mut.set("subtitle", crate::util::snbt::SnbtValue::String(subtitle_key.clone())); }
                        if !desc.trim().is_empty() {
                            // keep as list of lines when multiline
                            let lines: Vec<crate::util::snbt::SnbtValue> = desc.lines().map(|l| crate::util::snbt::SnbtValue::String(l.to_string())).collect();
                            if lines.len() <= 1 {
                                quest_mut.set("description", crate::util::snbt::SnbtValue::String(desc_key.clone()));
                            } else {
                                // store key as single string reference (common in some packs) for simplicity
                                quest_mut.set("description", crate::util::snbt::SnbtValue::String(desc_key.clone()));
                            }
                        }
                    }
                }
            }
            // also set chapter title key if applied
            if let Some(ch_id) = qf.root.get_str("id").map(|s| s.to_string()) {
                if let Some(ch_title) = qf.root.get_str("title") {
                    if !ch_title.trim().is_empty() && !ch_title.trim().starts_with('{') {
                        let key = model::chapter_title_key(&ch_id);
                        qf.root.set("title", crate::util::snbt::SnbtValue::String(key));
                    }
                }
            }
            qf.lang.insert(title_key.clone(), title.clone());
            qf.lang.insert(subtitle_key.clone(), subtitle.clone());
            if !desc.trim().is_empty() { qf.lang.insert(desc_key.clone(), desc.clone()); }
        }

        self.quest_editor_dirty = true;
        self.reload_selected_quest_editor();
        self.quest_editor_dirty = true;
        self.quest_message = format!("Wrote lang entries to {} and set quest to use lang keys. Save the chapter file to persist key refs.", lang_file.display());
    }

    fn ui_quest_rewards_editor(&mut self, ui: &mut egui::Ui) {
        let Some(q) = self.selected_quest_ref().cloned() else { return; };
        let rewards = q.get("rewards").and_then(|v| v.as_list()).cloned().unwrap_or_default();
        ui.horizontal_wrapped(|ui| {
            ui.small(format!("{} reward(s)", rewards.len()));
            if ui.button("+ Item").clicked() { self.add_reward("item"); }
            if ui.button("+ XP").clicked() { self.add_reward("xp"); }
            if ui.button("+ Command").clicked() { self.add_reward("command"); }
            if ui.button("+ Loot").clicked() { self.add_reward("loot"); }
        });
        for (i, r) in rewards.iter().enumerate() {
            let selected = self.selected_reward == Some(i);
            let label = format!("#{} {}", i, model::reward_summary(r));
            if ui.selectable_label(selected, label).clicked() { self.selected_reward = Some(i); }
        }
        let Some(ridx) = self.selected_reward else { ui.small("Select a reward to edit."); return; };
        if ridx >= rewards.len() { self.selected_reward = None; return; }
        let reward = rewards[ridx].clone();
        ui.add_space(4.0);
        ui.group(|ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(format!("Reward #{}", ridx)).strong());
                if ui.button("Delete reward").clicked() { self.delete_reward(ridx); return; }
            });
            let mut rtype = reward.get_str("type").unwrap_or("item").to_string();
            let mut changed = false;
            egui::Grid::new("reward_type").num_columns(2).spacing([8.0,4.0]).show(ui, |ui| {
                ui.label("Type");
                egui::ComboBox::from_id_salt("reward_type").selected_text(&rtype).show_ui(ui, |ui| {
                    for opt in ["item","xp","xp_levels","command","loot","random","choice"] {
                        if ui.selectable_value(&mut rtype, opt.to_string(), opt).clicked() { changed = true; }
                    }
                });
                ui.end_row();
            });
            let mut item_id = reward.get("item").map(model::item_display_id).unwrap_or_default();
            let mut count = reward.get_i64("count").unwrap_or(1);
            let mut xp = reward.get_i64("xp").or_else(|| reward.get_i64("xp_levels")).unwrap_or(0);
            let mut command = reward.get_str("command").unwrap_or("").to_string();
            let mut table = reward.get_str("table_id").or_else(|| reward.get_str("loot_table")).unwrap_or("").to_string();
            egui::Grid::new("reward_fields").num_columns(2).spacing([8.0,4.0]).show(ui, |ui| {
                match rtype.as_str() {
                    "item" => {
                        ui.label("Item ID"); if ui.text_edit_singleline(&mut item_id).changed() { changed = true; } ui.end_row();
                        ui.label("Count"); if ui.add(egui::DragValue::new(&mut count).range(1..=999999)).changed() { changed = true; } ui.end_row();
                    }
                    "xp" | "xp_levels" => { ui.label("Amount"); if ui.add(egui::DragValue::new(&mut xp).range(0..=9999999)).changed() { changed = true; } ui.end_row(); }
                    "command" => { ui.label("Command"); if ui.add(egui::TextEdit::multiline(&mut command).desired_rows(2).desired_width(f32::INFINITY)).changed() { changed = true; } ui.end_row(); }
                    "loot" | "random" | "choice" => { ui.label("Table ID"); if ui.text_edit_singleline(&mut table).changed() { changed = true; } ui.end_row(); }
                    _ => { ui.label("Fields"); ui.small("Use raw code panel for this reward type."); ui.end_row(); }
                }
            });
            if changed {
                if let Some(qm) = self.selected_quest_mut() {
                    if let Some(snbt::SnbtValue::List(list)) = qm.get_mut("rewards") {
                        if let Some(rm) = list.get_mut(ridx) {
                            rm.set("type", snbt::SnbtValue::String(rtype.clone()));
                            match rtype.as_str() {
                                "item" => {
                                    let had_obj = matches!(rm.get("item"), Some(snbt::SnbtValue::Compound(_)));
                                    if had_obj {
                                        if let Some(snbt::SnbtValue::Compound(entries)) = rm.get_mut("item") {
                                            if let Some(e) = entries.iter_mut().find(|(k,_)| k=="id" || k=="item") { e.1 = snbt::SnbtValue::String(item_id.clone()); }
                                            else { entries.push(("id".into(), snbt::SnbtValue::String(item_id.clone()))); }
                                            if let Some(e) = entries.iter_mut().find(|(k,_)| k=="count" || k=="Count") { e.1 = snbt::SnbtValue::Long(count); }
                                        }
                                    } else {
                                        rm.set("item", snbt::SnbtValue::String(item_id.clone()));
                                    }
                                    if count <= 1 { rm.remove("count"); } else { rm.set("count", snbt::SnbtValue::Long(count)); }
                                }
                                "xp" => { rm.set("xp", snbt::SnbtValue::Long(xp)); rm.remove("xp_levels"); }
                                "xp_levels" => { rm.set("xp_levels", snbt::SnbtValue::Long(xp)); rm.remove("xp"); }
                                "command" => { rm.set("command", snbt::SnbtValue::String(command)); }
                                "loot" | "random" | "choice" => { rm.set("table_id", snbt::SnbtValue::String(table)); }
                                _ => {}
                            }
                        }
                    }
                }
                self.quest_editor_dirty = true;
                self.quest_message = "Edited reward (not saved to disk yet).".into();
                self.reload_selected_quest_editor();
                self.quest_editor_dirty = true;
            }
            ui.small("For complex reward fields (NBT/components) use the raw code panel.");
        });
    }

    fn add_task(&mut self, task_type: &str) {
        let id = make_hex_id();
        let task = match task_type {
            "checkmark" => snbt::SnbtValue::Compound(vec![
                ("id".into(), snbt::SnbtValue::String(make_hex_id())),
                ("type".into(), snbt::SnbtValue::String("checkmark".into())),
            ]),
            "kill" => snbt::SnbtValue::Compound(vec![
                ("id".into(), snbt::SnbtValue::String(id)),
                ("type".into(), snbt::SnbtValue::String("kill".into())),
                ("entity".into(), snbt::SnbtValue::String("minecraft:zombie".into())),
                ("value".into(), snbt::SnbtValue::Long(1)),
            ]),
            "advancement" => snbt::SnbtValue::Compound(vec![
                ("id".into(), snbt::SnbtValue::String(id)),
                ("type".into(), snbt::SnbtValue::String("advancement".into())),
                ("advancement".into(), snbt::SnbtValue::String("minecraft:story/root".into())),
                ("criterion".into(), snbt::SnbtValue::String("".into())),
            ]),
            _ => snbt::SnbtValue::Compound(vec![
                ("id".into(), snbt::SnbtValue::String(id)),
                ("type".into(), snbt::SnbtValue::String("item".into())),
                ("item".into(), snbt::SnbtValue::String("minecraft:stone".into())),
            ]),
        };
        if let Some(q) = self.selected_quest_mut() {
            let mut list = q.get("tasks").and_then(|v| v.as_list()).cloned().unwrap_or_default();
            list.push(task);
            q.set("tasks", snbt::SnbtValue::List(list.clone()));
            self.selected_task = Some(list.len().saturating_sub(1));
        }
        self.quest_editor_dirty = true;
        self.quest_message = "Added task (not saved to disk yet).".into();
        self.reload_selected_quest_editor();
        self.quest_editor_dirty = true;
    }

    fn delete_task(&mut self, idx: usize) {
        if let Some(q) = self.selected_quest_mut() {
            let mut list = q.get("tasks").and_then(|v| v.as_list()).cloned().unwrap_or_default();
            if idx < list.len() { list.remove(idx); }
            q.set("tasks", snbt::SnbtValue::List(list));
        }
        self.selected_task = None;
        self.quest_editor_dirty = true;
        self.quest_message = "Deleted task (not saved to disk yet).".into();
        self.reload_selected_quest_editor();
        self.quest_editor_dirty = true;
    }

    fn add_reward(&mut self, reward_type: &str) {
        let id = make_hex_id();
        let reward = match reward_type {
            "xp" => snbt::SnbtValue::Compound(vec![
                ("id".into(), snbt::SnbtValue::String(id)),
                ("type".into(), snbt::SnbtValue::String("xp".into())),
                ("xp".into(), snbt::SnbtValue::Long(10)),
            ]),
            "command" => snbt::SnbtValue::Compound(vec![
                ("id".into(), snbt::SnbtValue::String(id)),
                ("type".into(), snbt::SnbtValue::String("command".into())),
                ("command".into(), snbt::SnbtValue::String("".into())),
            ]),
            "loot" | "random" | "choice" => snbt::SnbtValue::Compound(vec![
                ("id".into(), snbt::SnbtValue::String(id)),
                ("type".into(), snbt::SnbtValue::String(reward_type.into())),
                ("table_id".into(), snbt::SnbtValue::String("".into())),
            ]),
            _ => snbt::SnbtValue::Compound(vec![
                ("id".into(), snbt::SnbtValue::String(id)),
                ("type".into(), snbt::SnbtValue::String("item".into())),
                ("item".into(), snbt::SnbtValue::String("minecraft:stone".into())),
            ]),
        };
        if let Some(q) = self.selected_quest_mut() {
            let mut list = q.get("rewards").and_then(|v| v.as_list()).cloned().unwrap_or_default();
            list.push(reward);
            q.set("rewards", snbt::SnbtValue::List(list.clone()));
            self.selected_reward = Some(list.len().saturating_sub(1));
        }
        self.quest_editor_dirty = true;
        self.quest_message = "Added reward (not saved to disk yet).".into();
        self.reload_selected_quest_editor();
        self.quest_editor_dirty = true;
    }

    fn delete_reward(&mut self, idx: usize) {
        if let Some(q) = self.selected_quest_mut() {
            let mut list = q.get("rewards").and_then(|v| v.as_list()).cloned().unwrap_or_default();
            if idx < list.len() { list.remove(idx); }
            q.set("rewards", snbt::SnbtValue::List(list));
        }
        self.selected_reward = None;
        self.quest_editor_dirty = true;
        self.quest_message = "Deleted reward (not saved to disk yet).".into();
        self.reload_selected_quest_editor();
        self.quest_editor_dirty = true;
    }


    fn ui_quest_assets_panel(&mut self, ui: &mut egui::Ui) {
        ui.label(egui::RichText::new("Quest assets (icons + art)").strong());
        ui.small("Shows chapter image art (images[]) and icon references used by quests/chapter. Click a path to copy it.");
        ui.horizontal(|ui| {
            ui.label("Filter:");
            ui.text_edit_singleline(&mut self.quest_asset_filter);
        });

        let Some(qf_idx) = self.selected_quest_file else { ui.small("No file selected."); return; };
        let Some(qf) = self.quest_files.get(qf_idx).cloned() else { return; };

        let mut images: Vec<(String, String)> = Vec::new(); // (label, path)
        let mut icons: Vec<String> = Vec::new();

        // chapter-level icon
        if let Some(icon) = qf.root.get("icon") {
            let id = model::item_display_id(icon);
            if !id.is_empty() { icons.push(id); }
        }

        // chapter images[] (quest art)
        if let Some(list) = qf.root.get("images").and_then(|v| v.as_list()) {
            for (i, img) in list.iter().enumerate() {
                let path = img.get_str("image").unwrap_or("").to_string();
                if path.is_empty() { continue; }
                let w = img.get_f64("width").unwrap_or(0.0);
                let h = img.get_f64("height").unwrap_or(0.0);
                let x = img.get_f64("x").unwrap_or(0.0);
                let y = img.get_f64("y").unwrap_or(0.0);
                let label = format!("#{} {} ({:.1}x{:.1} @ {:.1},{:.1})", i, path, w, h, x, y);
                images.push((label, path));
            }
        }

        // quest icons
        if let Some(quests) = qf.root.get("quests").and_then(|v| v.as_list()) {
            for q in quests {
                let icon = model::quest_icon(q);
                if !icon.is_empty() { icons.push(icon); }
                // also tasks/rewards may reference items that are useful as icon refs? keep to icons/images only.
            }
        }
        icons.sort();
        icons.dedup();

        let filter = self.quest_asset_filter.to_lowercase();
        let asset_roots = self.modpack.as_ref().map(|m| m.asset_roots.clone()).unwrap_or_default();

        egui::CollapsingHeader::new(format!("Chapter images / art ({})", images.len())).default_open(true).show(ui, |ui| {
            if images.is_empty() {
                ui.small("No chapter images[] on this file.");
            } else {
                egui::ScrollArea::vertical().id_salt("quest_images_assets").max_height(240.0).show(ui, |ui| {
                    for (img_idx, (label, path)) in images.iter().enumerate() {
                        if !filter.is_empty() && !label.to_lowercase().contains(&filter) { continue; }
                        let selected = self.selected_quest_image == Some(img_idx);
                        let frame = if selected { egui::Frame::group(ui.style()).stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(120,200,255))) } else { egui::Frame::group(ui.style()) };
                        frame.show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                if ui.small_button("Copy path").clicked() {
                                    ui.ctx().copy_text(path.clone());
                                    self.status = format!("Copied asset path: {}", path);
                                }
                                if ui.small_button(if selected { "Selected" } else { "Select on map" }).clicked() {
                                    self.selected_quest_image = Some(img_idx);
                                    self.selected_quest = None;
                                    self.status = format!("Selected chapter image #{}", img_idx);
                                }
                                ui.monospace(path);
                            });
                            if let Some(resolved) = resolve_asset_path(&asset_roots, path) {
                                ui.small(format!("File: {}", resolved.display()));
                                // show preview if image
                                let uri = format!("file://{}", resolved.display());
                                let img = egui::Image::new(uri).max_size(egui::vec2(320.0, 180.0));
                                ui.add(img);
                            } else {
                                ui.small(egui::RichText::new("File not found in known asset roots (kubejs/assets, kubegroovy/assets, config/ftbquests/assets, resourcepacks).").weak());
                            }
                            ui.small(label);
                        });
                    }
                });
            }
        });

        egui::CollapsingHeader::new(format!("Icon references ({})", icons.len())).default_open(false).show(ui, |ui| {
            if icons.is_empty() {
                ui.small("No icon references found.");
            } else {
                egui::ScrollArea::vertical().id_salt("quest_icon_refs").max_height(180.0).show(ui, |ui| {
                    for icon in &icons {
                        if !filter.is_empty() && !icon.to_lowercase().contains(&filter) { continue; }
                        ui.horizontal(|ui| {
                            if ui.small_button("Copy").clicked() { ui.ctx().copy_text(icon.clone()); }
                            if let Some(icon_path) = resolve_item_icon_path_cached(&mut self.icon_texture_cache, &asset_roots, icon) {
                                let uri = format!("file://{}", icon_path.display());
                                ui.add(egui::Image::new(uri).fit_to_exact_size(egui::vec2(18.0,18.0)));
                            }
                            ui.monospace(icon);
                        });
                    }
                });
            }
            ui.small("Note: item icons usually come from mod assets/jars; chapter art images are the file-backed assets shown above.");
        });

        if !asset_roots.is_empty() {
            ui.small(format!("Asset roots: {}", asset_roots.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(" | ")));
        }
    }

    fn quest_map_ui(&mut self, ui: &mut egui::Ui, quests: &[crate::quests::model::QuestSummary], map_images: &[QuestMapImage], asset_roots: &[PathBuf]) -> Option<usize> {
        let id = ui.id().with("quest_map_state");
        #[derive(Clone, Copy)]
        struct MapState { pan: egui::Vec2, zoom: f32, height: f32 }
        impl Default for MapState { fn default() -> Self { Self { pan: egui::Vec2::ZERO, zoom: 28.0, height: 320.0 } } }
        let mut state = ui.ctx().data_mut(|d| d.get_temp::<MapState>(id)).unwrap_or_default();

        ui.horizontal(|ui| {
            ui.label("Map height");
            ui.add(egui::DragValue::new(&mut state.height).range(120.0..=1200.0).speed(1.0));
            if ui.small_button("Reset view").clicked() { state.pan = egui::Vec2::ZERO; state.zoom = 28.0; }
        });

        let desired = egui::vec2(ui.available_width().max(200.0), state.height.clamp(120.0, 1200.0));
        let (rect, resp) = ui.allocate_exact_size(desired, egui::Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 4.0, egui::Color32::from_rgb(20, 24, 30));
        painter.rect_stroke(rect, 4.0, egui::Stroke::new(1.0, egui::Color32::from_gray(70)), egui::StrokeKind::Inside);

        if resp.dragged() { state.pan += resp.drag_delta(); }
        if resp.hovered() {
            let scroll = ui.ctx().input(|i| i.raw_scroll_delta.y);
            if scroll != 0.0 {
                let factor = (1.0 + scroll * 0.002).clamp(0.8, 1.25);
                state.zoom = (state.zoom * factor).clamp(8.0, 120.0);
            }
        }
        ui.ctx().data_mut(|d| d.insert_temp(id, state));

        let center = rect.center() + state.pan;
        let to_screen = |x: f64, y: f64| -> egui::Pos2 {
            egui::pos2(center.x + (x as f32) * state.zoom, center.y + (y as f32) * state.zoom)
        };

        // grid/axes around 0,0
        let grid_color = egui::Color32::from_gray(45);
        let axis_color = egui::Color32::from_rgb(110, 140, 110);
        let step = 1.0f64;
        let min_x = ((rect.min.x - center.x) / state.zoom) as f64 - 1.0;
        let max_x = ((rect.max.x - center.x) / state.zoom) as f64 + 1.0;
        let min_y = ((rect.min.y - center.y) / state.zoom) as f64 - 1.0;
        let max_y = ((rect.max.y - center.y) / state.zoom) as f64 + 1.0;
        let mut gx = (min_x / step).floor() * step;
        while gx <= max_x {
            let p = to_screen(gx, 0.0).x;
            let color = if gx.abs() < 0.001 { axis_color } else { grid_color };
            painter.line_segment([egui::pos2(p, rect.min.y), egui::pos2(p, rect.max.y)], egui::Stroke::new(1.0, color));
            gx += step;
        }
        let mut gy = (min_y / step).floor() * step;
        while gy <= max_y {
            let p = to_screen(0.0, gy).y;
            let color = if gy.abs() < 0.001 { axis_color } else { grid_color };
            painter.line_segment([egui::pos2(rect.min.x, p), egui::pos2(rect.max.x, p)], egui::Stroke::new(1.0, color));
            gy += step;
        }
        painter.text(to_screen(0.0, 0.0) + egui::vec2(4.0, 4.0), egui::Align2::LEFT_TOP, "0,0", egui::FontId::proportional(10.0), egui::Color32::from_gray(160));

        let prev_clip = ui.clip_rect();
        ui.set_clip_rect(rect);

        // chapter art images (FTBQuests images[]). Coordinates/sizes are in quest-space units (1.0 = 1 grid).
        for img in map_images.iter() {
            let Some(resolved) = resolve_asset_path(asset_roots, &img.path) else { continue; };
            let center_pt = to_screen(img.x, img.y);
            let size = egui::vec2((img.w as f32) * state.zoom, (img.h as f32) * state.zoom);
            if size.x.abs() < 1.0 || size.y.abs() < 1.0 { continue; }
            let img_rect = egui::Rect::from_center_size(center_pt, size);
            if !img_rect.intersects(rect) { continue; }
            let selected_img = self.selected_quest_image == Some(img.index);
            // Only draw unrotated images for now; rotated images are listed in the assets panel.
            if img.rotation.abs() < 0.001 {
                let uri = format!("file://{}", resolved.display());
                egui::Image::new(uri)
                    .fit_to_exact_size(img_rect.size())
                    .paint_at(ui, img_rect);
            } else {
                painter.rect_stroke(img_rect, 2.0, egui::Stroke::new(1.0, egui::Color32::from_rgb(140, 120, 90)), egui::StrokeKind::Inside);
                painter.text(img_rect.min + egui::vec2(4.0,4.0), egui::Align2::LEFT_TOP, format!("rotated image: {}", img.path), egui::FontId::proportional(10.0), egui::Color32::from_gray(200));
            }
            if selected_img {
                painter.rect_stroke(img_rect, 0.0, egui::Stroke::new(2.0, egui::Color32::from_rgb(120, 200, 255)), egui::StrokeKind::Inside);
            }
        }

        // dependency lines
        let mut by_id: std::collections::HashMap<&str, (f64,f64)> = std::collections::HashMap::new();
        for q in quests { if !q.id.is_empty() { by_id.insert(q.id.as_str(), (q.x, q.y)); } }
        for q in quests {
            let a = to_screen(q.x, q.y);
            for dep in &q.dependencies {
                if let Some((dx,dy)) = by_id.get(dep.as_str()) {
                    let b = to_screen(*dx, *dy);
                    painter.line_segment([b, a], egui::Stroke::new(1.0, egui::Color32::from_rgb(90, 110, 140)));
                }
            }
        }

        // nodes (drawn over art)
        let mut clicked: Option<usize> = None;
        let mut clicked_image: Option<usize> = None;
        let pointer = resp.interact_pointer_pos();
        for q in quests {
            let pos = to_screen(q.x, q.y);
            if !rect.expand(10.0).contains(pos) { continue; }
            let selected = self.selected_quest == Some(q.index);
            let stroke = if selected { egui::Color32::WHITE } else { egui::Color32::from_gray(170) };
            let node_rect = egui::Rect::from_center_size(pos, egui::vec2(24.0, 24.0));
            let mut drew_icon = false;
            if !q.icon.is_empty() {
                if let Some(icon_path) = resolve_item_icon_path_cached(&mut self.icon_texture_cache, asset_roots, &q.icon) {
                    let uri = format!("file://{}", icon_path.display());
                    egui::Image::new(uri)
                        .fit_to_exact_size(node_rect.shrink(2.0).size())
                        .paint_at(ui, node_rect.shrink(2.0));
                    painter.rect_stroke(node_rect, 2.0, egui::Stroke::new(1.0, stroke), egui::StrokeKind::Inside);
                    drew_icon = true;
                } else if self.icon_jobs_queued.contains(&q.icon) {
                    // Still resolving from mod jars/assets: show question mark until the real icon loads.
                    painter.rect_filled(node_rect, 3.0, egui::Color32::from_rgb(60, 52, 72));
                    painter.rect_stroke(node_rect, 3.0, egui::Stroke::new(1.0, if selected { egui::Color32::WHITE } else { egui::Color32::from_rgb(170, 150, 200) }), egui::StrokeKind::Inside);
                    painter.text(node_rect.center(), egui::Align2::CENTER_CENTER, "?", egui::FontId::proportional(16.0), egui::Color32::from_rgb(210, 190, 240));
                    drew_icon = true;
                } else {
                    // Missing icon: purple question-mark box (FTBQuests-style fallback) only after lookup finished.
                    painter.rect_filled(node_rect, 3.0, egui::Color32::from_rgb(74, 32, 96));
                    painter.rect_stroke(node_rect, 3.0, egui::Stroke::new(1.0, if selected { egui::Color32::WHITE } else { egui::Color32::from_rgb(170, 90, 200) }), egui::StrokeKind::Inside);
                    painter.text(node_rect.center(), egui::Align2::CENTER_CENTER, "?", egui::FontId::proportional(16.0), egui::Color32::from_rgb(220, 160, 255));
                    drew_icon = true;
                }
            }
            if !drew_icon {
                // No icon id at all: show neutral placeholder.
                painter.rect_filled(node_rect, 3.0, egui::Color32::from_rgb(55, 60, 68));
                painter.rect_stroke(node_rect, 3.0, egui::Stroke::new(1.0, if selected { egui::Color32::WHITE } else { egui::Color32::from_gray(140) }), egui::StrokeKind::Inside);
                painter.text(node_rect.center(), egui::Align2::CENTER_CENTER, "•", egui::FontId::proportional(14.0), egui::Color32::from_gray(210));
            }
            if let Some(pp) = pointer {
                if resp.clicked() && node_rect.expand(2.0).contains(pp) {
                    clicked = Some(q.index);
                }
            }
            if selected {
                let name = if q.title.is_empty() { q.id.as_str() } else { q.title.as_str() };
                painter.text(pos + egui::vec2(14.0, -12.0), egui::Align2::LEFT_BOTTOM, name, egui::FontId::proportional(11.0), egui::Color32::from_gray(230));
            }
        }

        // image click selection (only if no quest node was clicked)
        if clicked.is_none() {
            if let Some(pp) = pointer {
                if resp.clicked() {
                    for img in map_images.iter().rev() {
                        let center_pt = to_screen(img.x, img.y);
                        let size = egui::vec2((img.w as f32) * state.zoom, (img.h as f32) * state.zoom);
                        let img_rect = egui::Rect::from_center_size(center_pt, size);
                        if img_rect.contains(pp) {
                            clicked_image = Some(img.index);
                            break;
                        }
                    }
                }
            }
        }

        ui.set_clip_rect(prev_clip);

        if let Some(idx) = clicked_image {
            self.selected_quest_image = Some(idx);
            self.selected_quest = None;
            self.selected_task = None;
            self.selected_reward = None;
            self.status = format!("Selected chapter image #{}", idx);
        } else if clicked.is_some() {
            self.selected_quest_image = None;
        }

        clicked
    }

    fn ui_mods(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.heading("Mods / Icon Sources");
            ui.label(format!("{} modlist entries | {} jar files scanned | {} indexed", self.mod_entries.len(), self.jar_mods.len(), self.mod_index.mods.len()));
            if ui.button("Reload modlist/jars").clicked() {
                if let Some(mp) = self.modpack.clone() {
                    self.mod_entries.clear();
                    self.jar_mods.clear();
                    if let Some(html) = &mp.modlist_html { if let Ok(v) = parse_modlist_html(html) { self.mod_entries = v; } }
                    if let Some(mods_dir) = &mp.mods_dir { if let Ok(v) = scan_mods_dir(mods_dir) { self.jar_mods = v; } }
                    self.mod_index = ModIndex::build(&self.mod_entries, &self.jar_mods, mp.kubejs.as_deref());
                    self.enrich_mod_index_from_cache(false);
                    self.status = "Reloaded mods/jars.".into();
                }
            }
            if ui.button("Scan jars now (cache)").clicked() {
                self.enrich_mod_index_from_cache(true);
                self.status = self.mod_scan_status.clone();
            }
            ui.checkbox(&mut self.show_jars, "Show jars table");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                egui::ComboBox::from_id_salt("mods_view").selected_text("⚙ View").show_ui(ui, |ui| {
                    ui.checkbox(&mut self.ui.mods_browser, "Mods table");
                    ui.checkbox(&mut self.ui.mods_jars, "Jar details table");
                    if ui.button("Show all").clicked() { self.ui = UiVisibility::default_on(); }
                });
            });
        });
        if !self.mod_scan_status.is_empty() {
            ui.small(&self.mod_scan_status);
        }
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.label("Filter:");
            ui.text_edit_singleline(&mut self.mod_filter);
            ui.separator();
            ui.label("Sort:");
            egui::ComboBox::from_id_salt("mods_sort").selected_text(self.mod_sort.label()).show_ui(ui, |ui| {
                for opt in [ModSort::Name, ModSort::Id, ModSort::Source, ModSort::Items, ModSort::Blocks, ModSort::Fluids, ModSort::Textures, ModSort::Version] {
                    ui.selectable_value(&mut self.mod_sort, opt, opt.label());
                }
            });
            let dir_label = if self.mod_sort_desc { "Desc" } else { "Asc" };
            if ui.button(dir_label).clicked() { self.mod_sort_desc = !self.mod_sort_desc; }
        });
        ui.separator();

        let filter = self.mod_filter.clone();
        let mut open_mod: Option<String> = None;
        let mut open_items: Option<String> = None;

        egui::ScrollArea::vertical().auto_shrink([false,false]).show(ui, |ui| {
            if !self.show_jars {
                if !self.ui.mods_browser {
                    ui.label("Mods table hidden (enable in ⚙ View).");
                } else {
                ui.label("Mod index (merged from modlist.html + jar metadata). Click a row's Details to inspect items/blocks/fluids/textures.");
                ui.add_space(4.0);
                egui::Grid::new("mods_grid").striped(true).min_col_width(60.0).show(ui, |ui| {
                    ui.strong("Name"); ui.strong("Mod ID / Slug"); ui.strong("Source"); ui.strong("Items"); ui.strong("Blocks"); ui.strong("Fluids"); ui.strong("Textures"); ui.strong("Version"); ui.strong("Actions"); ui.end_row();
                    for m in self.mod_index.mods_sorted(&filter, self.mod_sort, self.mod_sort_desc) {
                        ui.label(&m.name);
                        ui.monospace(&m.mod_id);
                        ui.label(format!("{:?}", m.source));
                        ui.label(m.item_count.to_string());
                        ui.label(m.block_count.to_string());
                        ui.label(m.fluid_count.to_string());
                        ui.label(m.texture_count.to_string());
                        ui.label(m.version.as_deref().unwrap_or("-"));
                        ui.horizontal(|ui| {
                            if ui.small_button("Details").clicked() { open_mod = Some(m.mod_id.clone()); }
                            if ui.small_button("Open items").clicked() { open_items = Some(m.mod_id.clone()); }
                            if let Some(url) = &m.url {
                                if ui.small_button("URL").clicked() { let _ = open::that(url); }
                            }
                        });
                        ui.end_row();
                    }
                });
                }
            } else {
                if !self.ui.mods_jars {
                    ui.label("Jar details hidden (enable in ⚙ View).");
                } else {
                ui.label("Scanned jar metadata (from mods/*.jar) — mod IDs help map items/icons to mods:");
                ui.add_space(4.0);
                egui::Grid::new("jars_grid").striped(true).min_col_width(60.0).show(ui, |ui| {
                    ui.strong("Mod ID"); ui.strong("Name"); ui.strong("Version"); ui.strong("Jar"); ui.strong("Icon"); ui.end_row();
                    for j in &self.jar_mods {
                        let name = j.name.as_deref().unwrap_or("-");
                        let mid = j.mod_id.as_deref().unwrap_or("-");
                        let hay = format!("{} {} {}", name, mid, j.jar_path.file_name().and_then(|s| s.to_str()).unwrap_or("")).to_lowercase();
                        if !filter.is_empty() && !hay.to_lowercase().contains(&filter.to_lowercase()) { continue; }
                        ui.monospace(mid);
                        ui.label(name);
                        ui.label(j.version.as_deref().unwrap_or("-"));
                        ui.label(j.jar_path.file_name().and_then(|s| s.to_str()).unwrap_or("-"));
                        ui.label(j.icon_path.as_deref().unwrap_or("-"));
                        ui.end_row();
                    }
                });
                }
            }
        });

        if let Some(mod_id) = open_items {
            self.selected_mod_id = Some(mod_id.clone());
            self.selected_mod_namespace = Some(mod_id.clone());
            self.item_filter.clear();
            self.tab = Tab::Items;
        }
        if let Some(mod_id) = open_mod {
            self.mod_detail_id = Some(mod_id.clone());
            self.selected_mod_id = Some(mod_id);
            self.mod_detail_tab = "items".into();
            self.mod_detail_filter.clear();
        }

        self.ui_mod_detail_window(ui);
    }

    fn ui_mod_detail_window(&mut self, ui: &mut egui::Ui) {
        let Some(mod_id) = self.mod_detail_id.clone() else { return; };
        let mut open = true;
        let mut jump_to_items = false;
        let mut close = false;
        let record = self.mod_index.mods.iter().find(|m| m.mod_id == mod_id).cloned();
        let Some(rec) = record else { self.mod_detail_id = None; return; };

        let ids = self.mod_index.items_for_mod(&mod_id);
        let filter = self.mod_detail_filter.to_lowercase();
        let mut items: Vec<String> = Vec::new();
        let mut blocks: Vec<String> = Vec::new();
        let mut fluids: Vec<String> = Vec::new();
        for id in &ids {
            let hay = id.to_lowercase();
            if !filter.is_empty() && !hay.contains(&filter) {
                continue;
            }
            let kind = crate::modpack::index::classify_asset_kind(id);
            // also treat texture paths under block/ as block-like in counts already; keep simple split
            let is_block = kind == "block" || self.mod_index.item_assets.get(id).map(|paths| paths.iter().any(|p| p.to_string_lossy().replace('\\', "/").contains("/textures/block/"))).unwrap_or(false);
            let is_fluid = kind == "fluid";
            if is_fluid { fluids.push(id.clone()); }
            else if is_block { blocks.push(id.clone()); }
            else { items.push(id.clone()); }
        }

        egui::Window::new(format!("Mod details: {}", rec.name))
            .open(&mut open)
            .resizable(true)
            .default_width(760.0)
            .default_height(520.0)
            .show(ui.ctx(), |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new(&rec.name).strong());
                    ui.monospace(&rec.mod_id);
                    ui.label(format!("source: {:?}", rec.source));
                    if let Some(v) = &rec.version { ui.label(format!("version: {}", v)); }
                });
                if let Some(url) = &rec.url {
                    ui.horizontal(|ui| {
                        ui.label("URL:");
                        if ui.link(url).clicked() { let _ = open::that(url); }
                    });
                }
                ui.small(format!("Indexed IDs: {} total ({} item, {} block, {} fluid, {} texture files)", ids.len(), rec.item_count, rec.block_count, rec.fluid_count, rec.texture_count));
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    ui.label("Filter:");
                    ui.text_edit_singleline(&mut self.mod_detail_filter);
                    ui.separator();
                    ui.selectable_value(&mut self.mod_detail_tab, "items".to_string(), format!("Items ({})", items.len()));
                    ui.selectable_value(&mut self.mod_detail_tab, "blocks".to_string(), format!("Blocks ({})", blocks.len()));
                    ui.selectable_value(&mut self.mod_detail_tab, "fluids".to_string(), format!("Fluids ({})", fluids.len()));
                    ui.selectable_value(&mut self.mod_detail_tab, "textures".to_string(), "Textures");
                    if ui.button("Open in Items tab").clicked() { jump_to_items = true; }
                    if ui.button("Force rescan this mod").clicked() { self.force_rescan_selected_mod(); }
                    if ui.button("Close").clicked() { close = true; }
                });
                if !self.mod_scan_status.is_empty() {
                    ui.small(&self.mod_scan_status);
                }
                ui.separator();

                match self.mod_detail_tab.as_str() {
                    "blocks" => Self::render_mod_id_list(ui, &blocks, "mod_detail_blocks"),
                    "fluids" => Self::render_mod_id_list(ui, &fluids, "mod_detail_fluids"),
                    "textures" => {
                        let mut tex_ids: Vec<String> = ids.iter().filter(|id| self.mod_index.item_assets.get(*id).map(|v| !v.is_empty()).unwrap_or(false)).cloned().collect();
                        if !filter.is_empty() { tex_ids.retain(|id| id.to_lowercase().contains(&filter)); }
                        egui::ScrollArea::vertical().id_salt("mod_detail_textures").auto_shrink([false,false]).show(ui, |ui| {
                            if tex_ids.is_empty() {
                                ui.label("No textures/assets indexed for this mod/namespace.");
                            } else {
                                for id in tex_ids {
                                    ui.collapsing(&id, |ui| {
                                        if let Some(paths) = self.mod_index.item_assets.get(&id) {
                                            for p in paths {
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.monospace(p.display().to_string());
                                                    if ui.small_button("Open location").clicked() { open_file_location(p); }
                                                });
                                            }
                                        }
                                    });
                                }
                            }
                        });
                    }
                    _ => Self::render_mod_id_list(ui, &items, "mod_detail_items"),
                }
            });

        if jump_to_items {
            self.selected_mod_id = Some(mod_id.clone());
            self.selected_mod_namespace = Some(mod_id.clone());
            self.item_filter.clear();
            self.tab = Tab::Items;
        }
        if close || !open {
            self.mod_detail_id = None;
        }
    }

    fn render_mod_id_list(ui: &mut egui::Ui, ids: &[String], salt: &str) {
        egui::ScrollArea::vertical().id_salt(salt).auto_shrink([false,false]).show(ui, |ui| {
            if ids.is_empty() {
                ui.label("No entries (or filtered out).");
                return;
            }
            for id in ids {
                ui.horizontal(|ui| {
                    ui.monospace(id);
                    if ui.small_button("Copy").clicked() { ui.ctx().copy_text(id.clone()); }
                });
            }
        });
    }

    fn ui_items(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.heading("Items / Groups");
            let total_items: usize = self.mod_index.items_by_mod.values().map(|s| s.len()).sum();
            ui.label(format!("{} mods/namespaces, {} item IDs discovered from kubejs assets/scripts", self.mod_index.mods.len(), total_items));
            ui.checkbox(&mut self.group_by_namespace, "Group by namespace");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                egui::ComboBox::from_id_salt("items_view").selected_text("⚙ View").show_ui(ui, |ui| {
                    ui.checkbox(&mut self.ui.items_browser, "Items browser");
                    if ui.button("Show all").clicked() { self.ui = UiVisibility::default_on(); }
                });
            });
        });
        ui.separator();

        let mut mod_ids: Vec<String> = self.mod_index.items_by_mod.keys().cloned().collect();
        mod_ids.sort();

        egui::SidePanel::left("items_groups").resizable(true).default_width(260.0).width_range(60.0..=1600.0).show_inside(ui, |ui| {
            ui.label("Mod / namespace groups");
            ui.separator();
            egui::ScrollArea::vertical().auto_shrink([false,false]).show(ui, |ui| {
                let mut all_selected = self.selected_mod_id.is_none();
                if ui.selectable_label(all_selected, format!("All ({})", mod_ids.len())).clicked() {
                    self.selected_mod_id = None;
                    self.selected_mod_namespace = None;
                }
                for ns in &mod_ids {
                    let count = self.mod_index.items_by_mod.get(ns).map(|s| s.len()).unwrap_or(0);
                    let label = if let Some(rec) = self.mod_index.by_mod_id.get(&ns.to_lowercase()).and_then(|i| self.mod_index.mods.get(*i)) {
                        format!("{}  [{}] ({})", rec.name, ns, count)
                    } else {
                        format!("{} ({})", ns, count)
                    };
                    let selected = self.selected_mod_id.as_deref() == Some(ns.as_str()) || self.selected_mod_namespace.as_deref() == Some(ns.as_str());
                    if ui.selectable_label(selected, label).clicked() {
                        self.selected_mod_id = Some(ns.clone());
                        self.selected_mod_namespace = Some(ns.clone());
                    }
                }
            });
        });

        egui::CentralPanel::default().show_inside(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("Filter items:");
                ui.text_edit_singleline(&mut self.item_filter);
                if let Some(sel) = &self.selected_mod_id {
                    ui.label(format!("Group: {}", sel));
                    if ui.button("Clear group").clicked() { self.selected_mod_id = None; self.selected_mod_namespace = None; }
                }
            });
            ui.separator();

            let filter = self.item_filter.to_lowercase();
            let show_mods: Vec<String> = if let Some(sel) = &self.selected_mod_namespace.as_ref().or(self.selected_mod_id.as_ref()) {
                vec![sel.to_string()]
            } else {
                mod_ids.clone()
            };

            egui::ScrollArea::vertical().auto_shrink([false,false]).show(ui, |ui| {
                for ns in &show_mods {
                    let mut items = self.mod_index.items_for_mod(ns);
                    if !filter.is_empty() {
                        items.retain(|id| {
                            let name = self.mod_index.item_names.get(id).cloned().unwrap_or_default().to_lowercase();
                            id.to_lowercase().contains(&filter) || name.contains(&filter)
                        });
                    }
                    if items.is_empty() { continue; }

                    if self.group_by_namespace {
                        let header = if let Some(rec) = self.mod_index.by_mod_id.get(&ns.to_lowercase()).and_then(|i| self.mod_index.mods.get(*i)) {
                            format!("{}  [{}]  ({} items)", rec.name, ns, items.len())
                        } else {
                            format!("{}  ({} items)", ns, items.len())
                        };
                        ui.collapsing(header, |ui| {
                            egui::Grid::new(format!("items_grid_{}", ns)).striped(true).min_col_width(80.0).show(ui, |ui| {
                                ui.strong("Item ID"); ui.strong("Name (lang)"); ui.strong("Asset"); ui.end_row();
                                for id in &items {
                                    ui.monospace(id);
                                    ui.label(self.mod_index.item_names.get(id).cloned().unwrap_or_else(|| "-".into()));
                                    if let Some(paths) = self.mod_index.item_assets.get(id) {
                                        if let Some(p) = paths.first() {
                                            ui.label(p.file_name().and_then(|s| s.to_str()).unwrap_or("texture"));
                                        } else { ui.label("-"); }
                                    } else { ui.label("-"); }
                                    ui.end_row();
                                }
                            });
                        });
                    } else {
                        for id in &items {
                            let name = self.mod_index.item_names.get(id).cloned().unwrap_or_default();
                            ui.label(format!("{}{}", id, if name.is_empty() { String::new() } else { format!("  —  {}", name) }));
                        }
                    }
                }
                if show_mods.is_empty() {
                    ui.label("No item data indexed. Items are discovered from kubejs scripts, lang files, and kubejs/assets textures/models.");
                }
            });

            ui.separator();
            ui.collapsing("How item grouping works", |ui| {
                ui.label("• Scans kubejs scripts for `namespace:item_id` references.");
                ui.label("• Reads `kubejs/assets/*/lang/en_us.json` for display names.");
                ui.label("• Scans `kubejs/assets/<ns>/textures/item|block/*.png` and models for asset-backed items.");
                ui.label("• Groups by namespace/mod id and links to mod metadata from modlist/jars when available.");
                ui.label("• ProbeJS dumps (when present) can be added next for full registry/type coverage.");
            });
        });
    }
}

const SERVER_TEMPLATE: &str = r#"// __NAME__ - server script
ServerEvents.recipes((event) => {
  // Add recipes here

  // Example:
  // event.shaped('minecraft:diamond', [
  //   'AAA',
  //   'A A',
  //   'AAA'
  // ], { A: 'minecraft:dirt' });
});
"#;

const STARTUP_TEMPLATE: &str = r#"// __NAME__ - startup script
StartupEvents.registry('item', (event) => {
  // Register custom items here
  // event.create('my_custom_item').displayName('My Custom Item');
});

StartupEvents.registry('block', (event) => {
  // Register custom blocks here
});
"#;

const CLIENT_TEMPLATE: &str = r#"// __NAME__ - client script
JEIEvents.hideItems((event) => {
  // event.hide('modid:item_id');
});

ItemEvents.tooltip((event) => {
  // event.add('modid:item_id', Text.gray('Tooltip text'));
});
"#;

const SNIPPET_RECIPE_EVENT: &str = r#"
ServerEvents.recipes((event) => {

});
"#;

const SNIPPET_SHAPED: &str = r#"
  event.shaped('modid:output', [
    'ABA',
    ' C ',
    'ABA'
  ], {
    A: 'modid:item_a',
    B: 'modid:item_b',
    C: 'modid:item_c'
  });
"#;

const SNIPPET_SHAPELESS: &str = r#"
  event.shapeless('modid:output', [
    'modid:input1',
    'modid:input2'
  ]);
"#;

const SNIPPET_SMELTING: &str = r#"
  event.smelting('modid:output', 'modid:input');
  // event.blasting('modid:output', 'modid:input');
"#;

const SNIPPET_REMOVE: &str = r#"
  // Remove by output
  event.remove({ output: 'modid:item' });
  // Remove by mod
  // event.remove({ mod: 'modid' });
"#;

const SNIPPET_STARTUP_ITEM: &str = r#"
StartupEvents.registry('item', (event) => {
  event.create('my_item').displayName('My Item');
});
"#;



fn resolve_item_icon_path(asset_roots: &[PathBuf], item: &str) -> Option<PathBuf> {
    // Best-effort for item ids like "mod:item" / "mod:item{...}" or texture paths.
    let s = item.trim();
    if s.is_empty() { return None; }
    // if it's already a texture/asset path (e.g. atm:textures/foo.png or foo.png) resolve as asset
    if s.contains('/') || s.ends_with(".png") {
        if let Some(p) = resolve_asset_path(asset_roots, s) { return Some(p); }
    }
    let base = s.split('{').next().unwrap_or(s).split('[').next().unwrap_or(s);
    let (ns, name) = if let Some((ns, rest)) = base.split_once(':') { (ns, rest) } else { ("minecraft", base) };
    let name = name.trim();
    if ns.is_empty() || name.is_empty() { return None; }
    // common locations
    let candidates = [
        (ns.to_string(), format!("textures/item/{}.png", name)),
        (ns.to_string(), format!("textures/block/{}.png", name)),
        (ns.to_string(), format!("textures/items/{}.png", name)),
        (ns.to_string(), format!("textures/blocks/{}.png", name)),
        (ns.to_string(), format!("textures/{}.png", name)),
    ];
    for root in asset_roots {
        for (cns, rel) in &candidates {
            let p = root.join(cns).join(rel);
            if p.exists() { return Some(p); }
            let p2 = root.join("assets").join(cns).join(rel);
            if p2.exists() { return Some(p2); }
        }
    }
    // last resort: shallow search in namespace textures dirs
    for root in asset_roots {
        for tex_dir in [
            root.join(ns).join("textures/item"),
            root.join(ns).join("textures/block"),
            root.join(ns).join("textures"),
            root.join("assets").join(ns).join("textures/item"),
            root.join("assets").join(ns).join("textures/block"),
        ] {
            let p = tex_dir.join(format!("{}.png", name));
            if p.exists() { return Some(p); }
        }
    }
    None
}

fn resolve_item_icon_path_cached(
    cache: &mut std::collections::HashMap<String, Option<PathBuf>>,
    asset_roots: &[PathBuf],
    item: &str,
) -> Option<PathBuf> {
    if let Some(v) = cache.get(item) {
        return v.clone();
    }
    // Fast path: asset roots, then on-disk extracted icon cache. No jar scanning here.
    let mut resolved = resolve_item_icon_path(asset_roots, item);
    if resolved.is_none() {
        resolved = resolve_item_icon_from_disk_cache(item);
    }
    if resolved.is_some() {
        cache.insert(item.to_string(), resolved.clone());
    }
    resolved
}

fn resolve_item_icon_from_disk_cache(item: &str) -> Option<PathBuf> {
    let s = item.trim();
    if s.is_empty() { return None; }
    let base = s.split('{').next().unwrap_or(s).split('[').next().unwrap_or(s);
    let (ns, name) = if let Some((ns, rest)) = base.split_once(':') { (ns, rest) } else { ("minecraft", base) };
    let name = name.trim();
    if ns.is_empty() || name.is_empty() { return None; }
    let cache_base = dirs_icon_cache_dir()?;
    let p = cache_base.join(ns).join(format!("{}.png", name));
    if p.exists() { return Some(p); }
    None
}

impl PackBenchApp {
    fn poll_icon_results(&mut self, ctx: &egui::Context) {
        let mut got_any = false;
        let mut done = false;
        if let Some(rx) = &self.icon_rx {
            while let Ok((key, val)) = rx.try_recv() {
                self.icon_texture_cache.insert(key.clone(), val);
                self.icon_jobs_queued.remove(&key);
                self.icon_loading_done += 1;
                got_any = true;
            }
            // if disconnected and nothing queued, we're done
            if self.icon_jobs_queued.is_empty() && self.icon_loading_total > 0 && self.icon_loading_done >= self.icon_loading_total {
                done = true;
            }
        }
        if got_any {
            ctx.request_repaint();
        }
        if self.icon_loading_total > 0 && (self.icon_loading_done < self.icon_loading_total) {
            // keep polling while background work is in flight
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
        if done {
            self.icon_rx = None;
        }
    }

    fn kickoff_icon_preload(&mut self) {
        let (tx, rx) = std::sync::mpsc::channel::<(String, Option<PathBuf>)>();
        self.icon_rx = Some(rx);
        self.icon_jobs_queued.clear();
        self.icon_loading_done = 0;
        self.icon_loading_total = 0;

        let asset_roots = self.modpack.as_ref().map(|m| m.asset_roots.clone()).unwrap_or_default();
        let mods_dir = self.modpack.as_ref().and_then(|m| m.mods_dir.clone());
        let jar_mods: Vec<(PathBuf, Option<String>)> = self.jar_mods.iter().map(|j| (j.jar_path.clone(), j.mod_id.clone())).collect();

        // collect icon ids from quests
        let mut icons: Vec<String> = Vec::new();
        for qf in &self.quest_files {
            if let Some(icon) = qf.root.get("icon") {
                let id = crate::quests::model::item_display_id(icon);
                if !id.is_empty() { icons.push(id); }
            }
            if let Some(quests) = qf.root.get("quests").and_then(|v| v.as_list()) {
                for q in quests {
                    let icon = crate::quests::model::quest_display_icon(q);
                    if !icon.is_empty() { icons.push(icon); }
                }
            }
        }
        icons.sort();
        icons.dedup();

        let mut pending: Vec<String> = Vec::new();
        for icon in icons {
            if self.icon_texture_cache.contains_key(&icon) || self.icon_jobs_queued.contains(&icon) { continue; }
            if let Some(p) = resolve_item_icon_path(&asset_roots, &icon) {
                self.icon_texture_cache.insert(icon, Some(p));
                continue;
            }
            if let Some(p) = resolve_item_icon_from_disk_cache(&icon) {
                self.icon_texture_cache.insert(icon, Some(p));
                continue;
            }
            // Queue for jar lookup even if mods_dir is missing; worker will also try fallbacks later if we add any.
            if mods_dir.is_some() {
                self.icon_jobs_queued.insert(icon.clone());
                pending.push(icon);
            } else {
                self.icon_texture_cache.insert(icon, None);
            }
        }

        self.icon_loading_total = pending.len();
        if pending.is_empty() {
            self.icon_rx = None;
            return;
        }

        let md = mods_dir.unwrap();
        let jar_mods = std::sync::Arc::new(jar_mods);
        let pending = std::sync::Arc::new(std::sync::Mutex::new(std::collections::VecDeque::from(pending)));
        let worker_count = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(2, 8);

        for _ in 0..worker_count {
            let tx = tx.clone();
            let md = md.clone();
            let jar_mods = jar_mods.clone();
            let pending = pending.clone();
            std::thread::spawn(move || loop {
                let next = {
                    let mut q = pending.lock().unwrap();
                    q.pop_front()
                };
                let Some(icon) = next else { break; };
                let resolved = resolve_item_icon_from_jars(&md, &jar_mods, &icon);
                if tx.send((icon, resolved)).is_err() {
                    break;
                }
            });
        }
    }
}


fn find_material_set_texture<R: std::io::Read + std::io::Seek>(archive: &mut zip::ZipArchive<R>, ns: &str, name: &str) -> Option<String> {
    // Handle common generated-material names like "<material>_ingot", "<material>_plate", etc.
    let suffixes = [
        "ingot_hot", "ingot_double", "ingot",
        "plate_double", "plate_dense", "plate",
        "dust_small", "dust_tiny", "dust",
        "nugget", "gem", "gear", "rod", "foil", "ring", "screw", "bolt", "spring", "wire", "rotor", "lens",
    ];
    let mut picked: Option<&str> = None;
    for s in suffixes {
        if name == s || name.ends_with(&format!("_{}", s)) {
            picked = Some(s);
            break;
        }
    }
    let suffix = picked?;

    // Prefer a few common material set directories; then fall back to any match.
    let preferred = [
        format!("assets/{}/textures/item/material_sets/metallic/{}.png", ns, suffix),
        format!("assets/{}/textures/item/material_sets/dull/{}.png", ns, suffix),
        format!("assets/{}/textures/item/material_sets/shiny/{}.png", ns, suffix),
        format!("assets/{}/textures/item/material_sets/bright/{}.png", ns, suffix),
    ];
    for rel in &preferred {
        if archive.by_name(rel).is_ok() { return Some(rel.clone()); }
    }

    // Fallback: scan names (cheap enough when only used as last resort).
    let needle = format!("/material_sets/");
    let tail = format!("/{}.png", suffix);
    for i in 0..archive.len() {
        let Ok(file) = archive.by_index(i) else { continue; };
        let name_in_zip = file.name().to_string();
        if name_in_zip.starts_with(&format!("assets/{}/textures/item/", ns))
            && name_in_zip.contains(&needle)
            && name_in_zip.ends_with(&tail)
        {
            return Some(name_in_zip);
        }
    }
    None
}

fn default_reward_table_item() -> snbt::SnbtValue {
    snbt::SnbtValue::Compound(vec![
        ("type".into(), snbt::SnbtValue::String("item".into())),
        ("item".into(), snbt::SnbtValue::String("minecraft:stone".into())),
        ("count".into(), snbt::SnbtValue::Long(1)),
        ("weight".into(), snbt::SnbtValue::Double(1.0)),
    ])
}

fn resolve_item_icon_from_jars(_mods_dir: &PathBuf, jar_mods: &[(PathBuf, Option<String>)], item: &str) -> Option<PathBuf> {
    let s = item.trim();
    let base = s.split('{').next().unwrap_or(s).split('[').next().unwrap_or(s);
    let (ns, name) = if let Some((ns, rest)) = base.split_once(':') { (ns, rest) } else { ("minecraft", base) };
    let name = name.trim();
    if ns.is_empty() || name.is_empty() { return None; }

    let mut rels: Vec<String> = Vec::new();
    if name.contains('/') || name.ends_with(".png") {
        // texture path icon (e.g. ae2:block/controller_lights or atm:textures/foo.png)
        let p = name.trim_start_matches('/');
        if p.ends_with(".png") {
            rels.push(format!("assets/{}/{}", ns, p));
        } else {
            rels.push(format!("assets/{}/{}.png", ns, p));
            rels.push(format!("assets/{}/textures/{}.png", ns, p));
            rels.push(format!("assets/{}/textures/item/{}.png", ns, p));
            rels.push(format!("assets/{}/textures/block/{}.png", ns, p));
            rels.push(format!("assets/{}/textures/gui/{}.png", ns, p));
        }
    } else {
        rels.push(format!("assets/{}/textures/item/{}.png", ns, name));
        rels.push(format!("assets/{}/textures/block/{}.png", ns, name));
        rels.push(format!("assets/{}/textures/items/{}.png", ns, name));
        rels.push(format!("assets/{}/textures/blocks/{}.png", ns, name));
    }

    let cache_base = match dirs_icon_cache_dir() { Some(p) => p, None => return None };
    let safe_name = name.replace(['/', '\\', ':'], "_");
    let out = cache_base.join(ns).join(format!("{}.png", safe_name));
    if out.exists() { return Some(out); }

    // Prefer jars whose mod_id matches namespace, then try all jars.
    let mut candidates: Vec<PathBuf> = Vec::new();
    let mut rest: Vec<PathBuf> = Vec::new();
    for (jar_path, mod_id) in jar_mods {
        let matches = mod_id.as_deref().map(|m| m.eq_ignore_ascii_case(ns)).unwrap_or(false)
            || jar_path.file_name().and_then(|x| x.to_str()).map(|n| n.to_lowercase().contains(&ns.to_lowercase())).unwrap_or(false);
        if matches { candidates.push(jar_path.clone()); } else { rest.push(jar_path.clone()); }
    }
    // if nothing matched by mod_id/filename, fall back to all
    if candidates.is_empty() { candidates = rest.clone(); rest.clear(); }
    candidates.extend(rest);

    for p in candidates {
        let ext = p.extension().and_then(|x| x.to_str()).unwrap_or("").to_lowercase();
        if ext != "jar" && ext != "zip" { continue; }
        let file = match std::fs::File::open(&p) { Ok(f) => f, Err(_) => continue };
        let mut archive = match zip::ZipArchive::new(file) { Ok(a) => a, Err(_) => continue };
        if let Some(found) = find_icon_in_archive(&mut archive, ns, name, &rels) {
            if let Ok(mut zf) = archive.by_name(&found) {
                let mut buf = Vec::new();
                use std::io::Read;
                if zf.read_to_end(&mut buf).is_ok() {
                    if let Some(parent) = out.parent() { let _ = std::fs::create_dir_all(parent); }
                    if std::fs::write(&out, &buf).is_ok() {
                        return Some(out);
                    }
                }
            }
        }
    }
    None
}

fn find_icon_in_archive<R: std::io::Read + std::io::Seek>(archive: &mut zip::ZipArchive<R>, ns: &str, name: &str, rels: &[String]) -> Option<String> {
    // 1) direct texture paths
    for rel in rels {
        if archive.by_name(rel).is_ok() { return Some(rel.clone()); }
    }

    // 2) model-referenced texture (item model -> textures.layer0, block model -> textures.*)
    for model_rel in [
        format!("assets/{}/models/item/{}.json", ns, name),
        format!("assets/{}/models/block/{}.json", ns, name),
    ] {
        if let Some(tex) = texture_from_model(archive, &model_rel, 0) {
            let rel = texture_ref_to_path(ns, &tex);
            if archive.by_name(&rel).is_ok() { return Some(rel); }
            let tex_path = tex.split(':').nth(1).unwrap_or(&tex).trim_start_matches('/');
            let rel2 = format!("assets/{}/textures/{}.png", ns, tex_path);
            if archive.by_name(&rel2).is_ok() { return Some(rel2); }
        }
    }

    // 3) material-set fallback (e.g. alltheores:osmium_ingot -> textures/item/material_sets/metallic/ingot.png)
    if let Some(rel) = find_material_set_texture(archive, ns, name) {
        return Some(rel);
    }

    // 4) fuzzy: any texture file whose basename matches the item name
    let needle_item = format!("/{}.png", name.to_lowercase());
    let mut fallback: Option<String> = None;
    for i in 0..archive.len() {
        let Ok(file) = archive.by_index(i) else { continue; };
        let n = file.name().to_string();
        let nl = n.to_lowercase();
        if !nl.starts_with(&format!("assets/{}/textures/", ns.to_lowercase())) { continue; }
        if !nl.ends_with(".png") { continue; }
        if nl.ends_with(&needle_item) {
            if nl.contains("/textures/item/") { return Some(n); }
            if nl.contains("/textures/block/") && fallback.is_none() { fallback = Some(n.clone()); }
            if fallback.is_none() { fallback = Some(n); }
        }
    }
    fallback
}

fn texture_from_model<R: std::io::Read + std::io::Seek>(archive: &mut zip::ZipArchive<R>, model_rel: &str, depth: usize) -> Option<String> {
    if depth > 4 { return None; }
    let mut buf = String::new();
    {
        let mut f = archive.by_name(model_rel).ok()?;
        use std::io::Read;
        f.read_to_string(&mut buf).ok()?;
    }
    let v: serde_json::Value = serde_json::from_str(&buf).ok()?;
    if let Some(textures) = v.get("textures").and_then(|t| t.as_object()) {
        for key in ["layer0", "front", "top", "side", "particle", "all", "texture", "end", "inside", "0", "1"] {
            if let Some(s) = textures.get(key).and_then(|x| x.as_str()) {
                if !s.starts_with('#') { return Some(s.to_string()); }
            }
        }
        for (_k, val) in textures {
            if let Some(s) = val.as_str() {
                if !s.starts_with('#') { return Some(s.to_string()); }
            }
        }
    }
    if let Some(parent) = v.get("parent").and_then(|p| p.as_str()) {
        let parent_rel = model_ref_to_path(parent);
        if let Some(rel) = parent_rel {
            if let Some(found) = texture_from_model(archive, &rel, depth + 1) {
                return Some(found);
            }
        }
    }
    None
}

fn model_ref_to_path(model_ref: &str) -> Option<String> {
    let r = model_ref.trim();
    if r.is_empty() || r.starts_with('#') { return None; }
    let (ns, path) = if let Some((ns, p)) = r.split_once(':') { (ns, p) } else { ("minecraft", r) };
    let path = path.trim_start_matches('/');
    let path = if path.starts_with("models/") { path.to_string() } else { format!("models/{}", path) };
    let path = if path.ends_with(".json") { path } else { format!("{}.json", path) };
    Some(format!("assets/{}/{}", ns, path))
}

fn texture_ref_to_path(default_ns: &str, tex_ref: &str) -> String {
    let r = tex_ref.trim();
    let (ns, path) = if let Some((ns, p)) = r.split_once(':') { (ns, p) } else { (default_ns, r) };
    let path = path.trim_start_matches('/');
    let path = if path.starts_with("textures/") { path.to_string() } else { format!("textures/{}", path) };
    let path = if path.ends_with(".png") { path } else { format!("{}.png", path) };
    format!("assets/{}/{}", ns, path)
}

fn dirs_icon_cache_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from))?;
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".config"));
    let new = base.join("packbench").join("icon_cache");
    let old = base.join("kubequest").join("icon_cache");
    if new.exists() { Some(new) } else if old.exists() { Some(old) } else { Some(new) }
}

fn resolve_asset_path(asset_roots: &[PathBuf], asset: &str) -> Option<PathBuf> {
    // FTB quest images use namespaced paths like "atm:textures/questpics/aether/aether_cloud1.png"
    // Icons may use paths like "ae2:block/controller_lights" (no .png).
    let (namespace, rel) = if let Some((ns, rest)) = asset.split_once(':') {
        (ns, rest)
    } else {
        ("minecraft", asset)
    };
    let rel = rel.trim_start_matches('/');
    let rel_png = if rel.ends_with(".png") { None } else { Some(format!("{}.png", rel)) };
    for root in asset_roots {
        // root may be .../kubejs/assets (contains namespace dirs) OR .../resourcepacks/MyPack/assets
        let direct = root.join(namespace).join(rel);
        if direct.exists() { return Some(direct); }
        if let Some(rp) = &rel_png {
            let p = root.join(namespace).join(rp);
            if p.exists() { return Some(p); }
        }
        let nested = root.join("assets").join(namespace).join(rel);
        if nested.exists() { return Some(nested); }
        if let Some(rp) = &rel_png {
            let p = root.join("assets").join(namespace).join(rp);
            if p.exists() { return Some(p); }
        }
        let as_is = root.join(asset);
        if as_is.exists() { return Some(as_is); }
    }
    None
}

fn make_hex_id() -> String {
    // FTBQuests uses hex-like ids; keep it simple/random-ish from time.
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    format!("{:016X}", (nanos as u64) ^ ((nanos >> 17) as u64))
}

fn set_or_remove_str(v: &mut snbt::SnbtValue, key: &str, val: &str) {
    if val.trim().is_empty() { v.remove(key); } else { v.set(key, snbt::SnbtValue::String(val.to_string())); }
}

fn find_first_existing(base: &Path, candidates: &[&str]) -> Option<PathBuf> {
    for c in candidates {
        let p = base.join(c);
        if p.exists() { return Some(p); }
    }
    None
}

fn read_text_file(path: &Path) -> String {
    std::fs::read(path).map(|b| String::from_utf8_lossy(&b).to_string()).unwrap_or_default()
}

fn upsert_toml_string(text: &str, key: &str, value: &str) -> String {
    let mut out = String::new();
    let mut found = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        let is_key = trimmed.starts_with(&format!("{} =", key)) || trimmed.starts_with(&format!("{}=", key));
        if is_key {
            out.push_str(&format!("{} = \"{}\"\n", key, value.replace('\\', "\\\\").replace('"', "\\\"")));
            found = true;
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    if !found {
        if !out.ends_with('\n') && !out.is_empty() { out.push('\n'); }
        out.push_str(&format!("{} = \"{}\"\n", key, value.replace('\\', "\\\\").replace('"', "\\\"")));
    }
    out
}

fn extract_toml_string_value(text: &str, key: &str) -> String {
    for line in text.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix(&format!("{} =", key)).or_else(|| t.strip_prefix(&format!("{}=", key))) {
            let rest = rest.trim();
            if let Some(v) = rest.strip_prefix('"').and_then(|x| x.strip_suffix('"')) {
                return v.to_string();
            }
            return rest.trim_matches('"').to_string();
        }
    }
    String::new()
}

impl PackBenchApp {
    fn refresh_pack_tools(&mut self, mp: &Modpack) {
        let cfg = mp.config.clone().unwrap_or_else(|| mp.minecraft.join("config"));

        // SDRP (Simple Discord Rich Presence)
        let sdrp = find_first_existing(&cfg, &[
            "sdrp-common.json5",
            "sdrp-common.json",
            "sdrp.json5",
            "sdrp.json",
            "sdrp-client.toml",
            "sdrp-common.toml",
        ]).unwrap_or_else(|| cfg.join("sdrp-common.json"));
        self.sdrp_path = sdrp.display().to_string();
        self.sdrp_text = if sdrp.exists() { read_text_file(&sdrp) } else { default_sdrp_config().to_string() };
        self.sdrp_dirty = false;

        // BisectHosting menu (bhmenu)
        let bhmenu = find_first_existing(&cfg, &[
            "bhmenu-client.toml",
            "bhmenu-common.toml",
            "bhmenu-client.properties",
            "bhmenu/client.toml",
            "bhmenu/bhmenu-client.toml",
        ]).unwrap_or_else(|| cfg.join("bhmenu-client.toml"));
        self.bhmenu_path = bhmenu.display().to_string();
        self.bhmenu_raw_text = if bhmenu.exists() { read_text_file(&bhmenu) } else { default_bhmenu_config().to_string() };
        let mut partner = extract_toml_string_value(&self.bhmenu_raw_text, "partner_id");
        if partner.is_empty() { partner = extract_toml_string_value(&self.bhmenu_raw_text, "partnerId"); }
        let mut pack = extract_toml_string_value(&self.bhmenu_raw_text, "pack_id");
        if pack.is_empty() { pack = extract_toml_string_value(&self.bhmenu_raw_text, "packId"); }
        self.bhmenu_partner_id = partner;
        self.bhmenu_pack_id = pack;
        self.bhmenu_dirty = false;

        // FancyMenu files
        self.fancymenu_files.clear();
        self.selected_fancymenu_file = None;
        self.fancymenu_file_text.clear();
        self.fancymenu_file_dirty = false;
        let fm = cfg.join("fancymenu");
        if fm.exists() {
            let mut files: Vec<PathBuf> = Vec::new();
            for entry in walkdir::WalkDir::new(&fm).min_depth(1).max_depth(3).into_iter().filter_map(|e| e.ok()) {
                let p = entry.path();
                if !p.is_file() { continue; }
                let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
                if matches!(ext.as_str(), "txt" | "json" | "properties" | "toml" | "db" | "md") {
                    files.push(p.to_path_buf());
                }
            }
            files.sort();
            self.fancymenu_files = files;
            // prefer title_screen_layout.txt
            if let Some((i, _)) = self.fancymenu_files.iter().enumerate().find(|(_,p)| p.to_string_lossy().to_lowercase().contains("title_screen_layout")) {
                self.select_fancymenu_file(i);
            }
        }
        self.pack_tool_status = "Pack tools loaded for current modpack.".into();
    }

    fn select_fancymenu_file(&mut self, idx: usize) {
        if let Some(p) = self.fancymenu_files.get(idx) {
            self.selected_fancymenu_file = Some(idx);
            self.fancymenu_file_text = read_text_file(p);
            self.fancymenu_file_dirty = false;
        }
    }

    fn save_fancymenu_file(&mut self) {
        let Some(idx) = self.selected_fancymenu_file else { self.pack_tool_status = "No FancyMenu file selected.".into(); return; };
        let Some(p) = self.fancymenu_files.get(idx).cloned() else { return; };
        match std::fs::write(&p, &self.fancymenu_file_text) {
            Ok(_) => { self.fancymenu_file_dirty = false; self.pack_tool_status = format!("Saved {}", p.display()); }
            Err(e) => { self.pack_tool_status = format!("Save failed: {e}"); }
        }
    }

    fn save_sdrp(&mut self) {
        let p = PathBuf::from(self.sdrp_path.trim());
        if self.sdrp_path.trim().is_empty() { self.pack_tool_status = "SDRP path is empty.".into(); return; }
        if let Some(parent) = p.parent() { let _ = std::fs::create_dir_all(parent); }
        match std::fs::write(&p, &self.sdrp_text) {
            Ok(_) => { self.sdrp_dirty = false; self.pack_tool_status = format!("Saved SDRP config: {}", p.display()); }
            Err(e) => { self.pack_tool_status = format!("Failed to save SDRP config: {e}"); }
        }
    }

    fn save_bhmenu(&mut self) {
        let p = PathBuf::from(self.bhmenu_path.trim());
        if self.bhmenu_path.trim().is_empty() { self.pack_tool_status = "BHMenu path is empty.".into(); return; }
        let mut text = self.bhmenu_raw_text.clone();
        if text.trim().is_empty() { text = default_bhmenu_config().to_string(); }
        // support both snake_case and camelCase key styles seen across versions
        let has_partner_snake = text.contains("partner_id");
        let has_partner_camel = text.contains("partnerId");
        let has_pack_snake = text.contains("pack_id");
        let has_pack_camel = text.contains("packId");
        if has_partner_camel || (!has_partner_snake && !has_partner_camel) {
            text = upsert_toml_string(&text, "partnerId", &self.bhmenu_partner_id);
        }
        if has_partner_snake {
            text = upsert_toml_string(&text, "partner_id", &self.bhmenu_partner_id);
        }
        if has_pack_camel || (!has_pack_snake && !has_pack_camel) {
            text = upsert_toml_string(&text, "pack_id", &self.bhmenu_pack_id);
        }
        if has_pack_snake {
            text = upsert_toml_string(&text, "pack_id", &self.bhmenu_pack_id);
        }
        if has_pack_camel {
            text = upsert_toml_string(&text, "packId", &self.bhmenu_pack_id);
        }
        // ensure both common keys exist when creating fresh file
        if !text.contains("partner_id") && !text.contains("partnerId") {
            text = upsert_toml_string(&text, "partner_id", &self.bhmenu_partner_id);
        }
        if !text.contains("pack_id") && !text.contains("packId") {
            text = upsert_toml_string(&text, "pack_id", &self.bhmenu_pack_id);
        }
        self.bhmenu_raw_text = text.clone();
        if let Some(parent) = p.parent() { let _ = std::fs::create_dir_all(parent); }
        match std::fs::write(&p, &text) {
            Ok(_) => { self.bhmenu_dirty = false; self.pack_tool_status = format!("Saved BisectHosting menu config: {}", p.display()); }
            Err(e) => { self.pack_tool_status = format!("Failed to save BHMenu config: {e}"); }
        }
    }

    fn ui_pack_tools(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.heading("Pack Tools");
            ui.label("FancyMenu, Simple Discord Rich Presence, BisectHosting");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                egui::ComboBox::from_id_salt("pack_tools_view").selected_text("⚙ View").show_ui(ui, |ui| {
                    ui.checkbox(&mut self.ui.pack_bisect, "BisectHosting");
                    ui.checkbox(&mut self.ui.pack_sdrp, "Simple Discord Rich Presence");
                    ui.checkbox(&mut self.ui.pack_fancymenu, "FancyMenu");
                    if ui.button("Show all").clicked() { self.ui = UiVisibility::default_on(); }
                });
            });
        });
        ui.small("Quick editors for FancyMenu, Simple Discord Rich Presence, and BisectHosting server integration.");
        if !self.pack_tool_status.is_empty() {
            ui.colored_label(egui::Color32::LIGHT_GREEN, &self.pack_tool_status);
        }
        ui.separator();

        if self.modpack.is_none() {
            ui.label("Load a modpack first (Dashboard tab).");
            return;
        }

        egui::ScrollArea::vertical().auto_shrink([false,false]).show(ui, |ui| {
            // BisectHosting
            if self.ui.pack_bisect {
            ui.group(|ui| {
                ui.label(egui::RichText::new("BisectHosting Server Integration (bhmenu)").strong());
                ui.small("Edits partner_id / pack_id in bhmenu-client.toml. Pack ID can be blank.");
                ui.horizontal(|ui| {
                    ui.label("Config path:");
                    ui.add(egui::TextEdit::singleline(&mut self.bhmenu_path).desired_width(520.0));
                    if ui.button("Reload").clicked() {
                        let p = PathBuf::from(self.bhmenu_path.trim());
                        if p.exists() {
                            self.bhmenu_raw_text = read_text_file(&p);
                            self.bhmenu_partner_id = extract_toml_string_value(&self.bhmenu_raw_text, "partner_id").or_else_empty();
                            self.bhmenu_pack_id = extract_toml_string_value(&self.bhmenu_raw_text, "pack_id").or_else_empty();
                            self.bhmenu_dirty = false;
                            self.pack_tool_status = format!("Reloaded {}", p.display());
                        } else {
                            self.pack_tool_status = format!("File not found (will be created on save): {}", p.display());
                        }
                    }
                    if ui.button("Save").clicked() { self.save_bhmenu(); }
                    if ui.button("Open file location").clicked() {
                        let p = PathBuf::from(self.bhmenu_path.trim());
                        open_file_location(&p);
                    }
                });
                egui::Grid::new("bhmenu_fields").num_columns(2).spacing([8.0,4.0]).show(ui, |ui| {
                    ui.label("Partner ID");
                    if ui.text_edit_singleline(&mut self.bhmenu_partner_id).changed() { self.bhmenu_dirty = true; }
                    ui.end_row();
                    ui.label("Pack ID (optional)");
                    if ui.text_edit_singleline(&mut self.bhmenu_pack_id).changed() { self.bhmenu_dirty = true; }
                    ui.end_row();
                });
                if self.bhmenu_dirty { ui.colored_label(egui::Color32::YELLOW, "Unsaved changes"); }
                ui.collapsing("Raw bhmenu config (advanced)", |ui| {
                    egui::ScrollArea::vertical().max_height(180.0).id_salt("bhmenu_raw").show(ui, |ui| {
                        let r = ui.add(egui::TextEdit::multiline(&mut self.bhmenu_raw_text).font(egui::TextStyle::Monospace).desired_width(f32::INFINITY).desired_rows(10));
                        if r.changed() { self.bhmenu_dirty = true; }
                    });
                    ui.small("Save will also upsert partner_id/pack_id from the fields above.");
                });
            });

            ui.add_space(8.0);
            }

            // Simple Discord Rich Presence
            if self.ui.pack_sdrp {
            ui.group(|ui| {
                ui.label(egui::RichText::new("Simple Discord Rich Presence (SDRP)").strong());
                ui.small("Edits the SDRP config (usually config/sdrp-common.json or .json5). Use the Discord Application ID from the Discord Developer Portal.");
                ui.horizontal(|ui| {
                    ui.label("Config path:");
                    ui.add(egui::TextEdit::singleline(&mut self.sdrp_path).desired_width(520.0));
                    if ui.button("Reload").clicked() {
                        let p = PathBuf::from(self.sdrp_path.trim());
                        if p.exists() { self.sdrp_text = read_text_file(&p); self.sdrp_dirty = false; self.pack_tool_status = format!("Reloaded {}", p.display()); }
                        else { self.pack_tool_status = format!("File not found (will be created on save): {}", p.display()); }
                    }
                    if ui.button("Save").clicked() { self.save_sdrp(); }
                    if ui.button("Load default template").clicked() { self.sdrp_text = default_sdrp_config().to_string(); self.sdrp_dirty = true; }
                    if ui.button("Open file location").clicked() {
                        let p = PathBuf::from(self.sdrp_path.trim());
                        open_file_location(&p);
                    }
                });
                if self.sdrp_dirty { ui.colored_label(egui::Color32::YELLOW, "Unsaved changes"); }
                egui::ScrollArea::vertical().max_height(260.0).id_salt("sdrp_text").show(ui, |ui| {
                    let r = ui.add(egui::TextEdit::multiline(&mut self.sdrp_text).font(egui::TextStyle::Monospace).desired_width(f32::INFINITY).desired_rows(14));
                    if r.changed() { self.sdrp_dirty = true; }
                });
                ui.small("Tip: set clientId/application ID and your menu/dimension messages/images per the mod's config schema.");
            });

            ui.add_space(8.0);
            }

            // FancyMenu
            if self.ui.pack_fancymenu {
            ui.group(|ui| {
                ui.label(egui::RichText::new("FancyMenu (custom main menu)").strong());
                ui.small("Quick access to config/fancymenu files (layouts, options, customizablemenus, custom GUIs, variables).");
                let fm_dir = self.modpack.as_ref().map(|m| m.minecraft.join("config/fancymenu")).unwrap_or_default();
                ui.horizontal(|ui| {
                    ui.label(format!("Folder: {}", fm_dir.display()));
                    if ui.button("Open folder").clicked() { let _ = open::that(&fm_dir); }
                    if ui.button("Open folder location").clicked() { open_file_location(&fm_dir); }
                    if ui.button("Refresh file list").clicked() {
                        if let Some(mp) = self.modpack.clone() { self.refresh_pack_tools(&mp); }
                    }
                });
                ui.separator();
                egui::SidePanel::left("fm_files").resizable(true).default_width(260.0).width_range(80.0..=900.0).show_inside(ui, |ui| {
                    ui.label("FancyMenu files");
                    egui::ScrollArea::vertical().max_height(260.0).id_salt("fm_files_scroll").show(ui, |ui| {
                        for i in 0..self.fancymenu_files.len() {
                            let p = self.fancymenu_files[i].clone();
                            let name = p.strip_prefix(&fm_dir).unwrap_or(&p).to_string_lossy().replace('\\', "/");
                            let selected = self.selected_fancymenu_file == Some(i);
                            if ui.selectable_label(selected, name).clicked() {
                                self.select_fancymenu_file(i);
                            }
                        }
                    });
                });
                egui::CentralPanel::default().show_inside(ui, |ui| {
                    let sel_name = self.selected_fancymenu_file.and_then(|i| self.fancymenu_files.get(i)).map(|p| p.display().to_string()).unwrap_or_else(|| "(no file selected)".to_string());
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(sel_name).small());
                        if self.fancymenu_file_dirty { ui.colored_label(egui::Color32::YELLOW, "modified"); }
                        if ui.button("Save file").clicked() { self.save_fancymenu_file(); }
                        if ui.button("Reload file").clicked() {
                            if let Some(i) = self.selected_fancymenu_file { self.select_fancymenu_file(i); self.pack_tool_status = "Reloaded FancyMenu file.".into(); }
                        }
                        if ui.button("Open file location").clicked() {
                            if let Some(i) = self.selected_fancymenu_file {
                                if let Some(p) = self.fancymenu_files.get(i) {
                                    open_file_location(p);
                                }
                            }
                        }
                    });
                    egui::ScrollArea::both().max_height(260.0).id_salt("fm_editor").show(ui, |ui| {
                        let r = ui.add(egui::TextEdit::multiline(&mut self.fancymenu_file_text).font(egui::TextStyle::Monospace).desired_width(f32::INFINITY).desired_rows(14).code_editor());
                        if r.changed() { self.fancymenu_file_dirty = true; }
                    });
                });
            });
            }
        });
    }

    fn refresh_db_view(&mut self) {
        let Some(db) = self.mod_scan_db.as_ref() else {
            self.db_status = "Cache DB unavailable.".into();
            self.db_rows.clear();
            self.db_stats = crate::modpack::db::DbStats::default();
            return;
        };
        match db.stats() {
            Ok(s) => self.db_stats = s,
            Err(e) => { self.db_status = format!("DB stats error: {e:#}"); return; }
        }
        match db.list_recent_scans(500) {
            Ok(rows) => { self.db_rows = rows; self.db_status = format!("Loaded {} cached jar scan(s).", self.db_rows.len()); }
            Err(e) => { self.db_status = format!("DB list error: {e:#}"); }
        }
    }

    fn ui_database(&mut self, ui: &mut egui::Ui) {
        if self.db_rows.is_empty() && self.db_stats.jar_scans == 0 && self.db_status.is_empty() {
            self.refresh_db_view();
        }
        ui.horizontal_wrapped(|ui| {
            ui.heading("Mod Scan Database");
            if ui.button("Refresh").clicked() { self.refresh_db_view(); }
            if ui.button("Purge all cache").clicked() {
                if let Some(db) = self.mod_scan_db.as_ref() {
                    match db.clear_all() {
                        Ok(_) => { self.db_status = "Purged all cached jar scans.".into(); self.refresh_db_view(); }
                        Err(e) => self.db_status = format!("Purge failed: {e:#}"),
                    }
                } else {
                    self.db_status = "Cache DB unavailable.".into();
                }
            }
            if ui.button("Open DB location").clicked() {
                if let Some(db) = self.mod_scan_db.as_ref() { open_file_location(&db.path); }
            }
        });
        ui.separator();

        let db_path = self.mod_scan_db.as_ref().map(|d| d.path.display().to_string()).unwrap_or_else(|| "(unavailable)".to_string());
        let icon_cache = crate::modpack::db::global_icon_cache_dir().map(|p| p.display().to_string()).unwrap_or_else(|| "(unavailable)".to_string());
        ui.label(format!("DB: {}", db_path));
        ui.label(format!("Icon cache: {}", icon_cache));
        ui.small(format!("Rows — jar_scans: {}, jar_items: {}, jar_item_names: {}, jar_assets: {} | DB size: {} bytes",
            self.db_stats.jar_scans, self.db_stats.item_rows, self.db_stats.name_rows, self.db_stats.asset_rows, self.db_stats.db_size_bytes));
        ui.add_space(6.0);
        ui.group(|ui| {
            ui.label(egui::RichText::new("Database location (SQLite file path)").strong());
            ui.small("Set a custom SQLite database file path (local file or a synced/mounted path). Leave empty to use the default PackBench data location. External SQL servers are not supported yet.");
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.app_state.mod_db_path).desired_width(520.0).hint_text("Empty = default local SQLite DB"));
                if ui.button("Apply / Reopen").clicked() {
                    let p = self.app_state.mod_db_path.trim().to_string();
                    let res = if p.is_empty() { ModCacheDb::open_default() } else { ModCacheDb::open_path(std::path::PathBuf::from(&p)) };
                    match res {
                        Ok(db) => {
                            self.mod_scan_db = Some(db);
                            let _ = self.app_state.save();
                            self.db_rows.clear();
                            self.db_stats = crate::modpack::db::DbStats::default();
                            self.refresh_db_view();
                            self.db_status = "Database opened.".into();
                        }
                        Err(e) => { self.db_status = format!("Failed to open DB: {e:#}"); }
                    }
                }
                if ui.button("Use default").clicked() {
                    self.app_state.mod_db_path.clear();
                    match ModCacheDb::open_default() {
                        Ok(db) => { self.mod_scan_db = Some(db); let _ = self.app_state.save(); self.db_rows.clear(); self.db_stats = crate::modpack::db::DbStats::default(); self.refresh_db_view(); self.db_status = "Using default database.".into(); }
                        Err(e) => self.db_status = format!("Failed to open default DB: {e:#}"),
                    }
                }
            });
        });
        if !self.db_status.is_empty() { ui.colored_label(egui::Color32::LIGHT_BLUE, &self.db_status); }
        ui.separator();

        ui.horizontal(|ui| {
            ui.label("Filter:");
            ui.text_edit_singleline(&mut self.db_filter);
            if ui.button("Clear").clicked() { self.db_filter.clear(); }
        });
        ui.separator();

        let filter = self.db_filter.to_lowercase();
        let mut delete_fp: Option<String> = None;
        egui::ScrollArea::vertical().auto_shrink([false,false]).show(ui, |ui| {
            egui::Grid::new("db_rows_grid").striped(true).min_col_width(60.0).show(ui, |ui| {
                ui.strong("Mod"); ui.strong("Version"); ui.strong("Items"); ui.strong("Assets"); ui.strong("Scanned at (unix)"); ui.strong("Jar"); ui.strong("Action"); ui.end_row();
                for row in &self.db_rows {
                    let hay = format!("{} {} {} {}", row.mod_id, row.name, row.version, row.jar_path).to_lowercase();
                    if !filter.is_empty() && !hay.contains(&filter) { continue; }
                    ui.label(if row.name.is_empty() { &row.mod_id } else { &row.name });
                    ui.label(&row.version);
                    ui.label(row.item_count.to_string());
                    ui.label(row.asset_count.to_string());
                    ui.label(row.scanned_at.to_string());
                    ui.label(std::path::Path::new(&row.jar_path).file_name().and_then(|s| s.to_str()).unwrap_or(&row.jar_path));
                    if ui.small_button("Delete row").clicked() { delete_fp = Some(row.fingerprint.clone()); }
                    ui.end_row();
                }
            });
        });

        if let Some(fp) = delete_fp {
            if let Some(db) = self.mod_scan_db.as_ref() {
                match db.delete_scan(&fp) {
                    Ok(_) => { self.db_status = "Deleted cached scan row.".into(); self.refresh_db_view(); }
                    Err(e) => self.db_status = format!("Delete failed: {e:#}"),
                }
            }
        }
    }
}

trait OrElseEmpty {
    fn or_else_empty(self) -> String;
}
impl OrElseEmpty for String {
    fn or_else_empty(self) -> String { self }
}

fn default_bhmenu_config() -> &'static str {
    r#"# BisectHosting Server Integration Mod config
# partner_id = your BisectHosting partner id
# pack_id = modpack id (can be blank)
partner_id = ""
pack_id = ""
"#
}

fn default_sdrp_config() -> &'static str {
    r#"{
  "clientId": 0,
  "enabled": true,
  "screenEvent": true,
  "clientJoinEvent": true,
  "logState": false,
  "buttons": []
}
"#
}

