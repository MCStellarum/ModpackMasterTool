use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// RGBA color used by the node-graph/recipe editor theme.
/// Kept UI-framework agnostic (no egui dependency).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub fn to_hex(&self) -> String {
        if self.a == 255 {
            format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
        } else {
            format!("#{:02X}{:02X}{:02X}{:02X}", self.r, self.g, self.b, self.a)
        }
    }
}

/// Changeable visual theme for recipe nodes/slots.
/// Uses a 2-layer box look: outer border light/dark + inner panel/slot surfaces.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecipeUiTheme {
    pub panel_bg: Rgba,
    pub panel_border_light: Rgba,
    pub panel_border_dark: Rgba,
    pub slot_bg: Rgba,
    pub slot_border_light: Rgba,
    pub slot_border_dark: Rgba,
    pub slot_hover: Rgba,
    pub slot_selected: Rgba,
    pub output_border: Rgba,
    pub accent: Rgba,
    pub arrow: Rgba,
    pub text: Rgba,
    pub muted_text: Rgba,
    pub danger: Rgba,
    pub ok: Rgba,
}

impl RecipeUiTheme {
    pub fn dark_default() -> Self {
        Self {
            panel_bg: Rgba::rgb(46, 46, 46),
            panel_border_light: Rgba::rgb(96, 96, 96),
            panel_border_dark: Rgba::rgb(18, 18, 18),
            slot_bg: Rgba::rgb(28, 28, 28),
            slot_border_light: Rgba::rgb(78, 78, 78),
            slot_border_dark: Rgba::rgb(10, 10, 10),
            slot_hover: Rgba::rgb(64, 72, 88),
            slot_selected: Rgba::rgb(88, 120, 170),
            output_border: Rgba::rgb(180, 140, 70),
            accent: Rgba::rgb(120, 170, 255),
            arrow: Rgba::rgb(210, 210, 210),
            text: Rgba::rgb(235, 235, 235),
            muted_text: Rgba::rgb(170, 170, 170),
            danger: Rgba::rgb(220, 90, 90),
            ok: Rgba::rgb(120, 200, 120),
        }
    }

    pub fn light_default() -> Self {
        Self {
            panel_bg: Rgba::rgb(236, 236, 232),
            panel_border_light: Rgba::rgb(255, 255, 255),
            panel_border_dark: Rgba::rgb(120, 120, 120),
            slot_bg: Rgba::rgb(214, 214, 210),
            slot_border_light: Rgba::rgb(250, 250, 248),
            slot_border_dark: Rgba::rgb(110, 110, 110),
            slot_hover: Rgba::rgb(200, 214, 236),
            slot_selected: Rgba::rgb(150, 185, 230),
            output_border: Rgba::rgb(170, 120, 40),
            accent: Rgba::rgb(60, 110, 200),
            arrow: Rgba::rgb(70, 70, 70),
            text: Rgba::rgb(30, 30, 30),
            muted_text: Rgba::rgb(90, 90, 90),
            danger: Rgba::rgb(190, 60, 60),
            ok: Rgba::rgb(60, 140, 70),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlotKind {
    Item,
    Tag,
    Any,
}

pub type RecipeSlotRole = SlotKind;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotDef {
    pub id: String,
    pub label: String,
    pub kind: SlotKind,
    /// Accepted value hints, e.g. ["item", "tag"] or ["item"].
    pub accepts: Vec<String>,
    /// Whether the count/amount is user-editable for this slot.
    pub count_optional: bool,
    /// Optional grid row for grid-based layouts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<u8>,
    /// Optional grid column for grid-based layouts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub col: Option<u8>,
    /// True for output/result slots.
    #[serde(default)]
    pub output: bool,
}

impl SlotDef {
    pub fn new(id: impl Into<String>, label: impl Into<String>, kind: SlotKind, output: bool) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            kind,
            accepts: default_accepts(kind),
            count_optional: false,
            row: None,
            col: None,
            output,
        }
    }

    pub fn at(mut self, row: u8, col: u8) -> Self {
        self.row = Some(row);
        self.col = Some(col);
        self
    }

    pub fn accepts(mut self, accepts: &[&str]) -> Self {
        self.accepts = accepts.iter().map(|s| s.to_string()).collect();
        self
    }

    pub fn count_optional(mut self, yes: bool) -> Self {
        self.count_optional = yes;
        self
    }
}

fn default_accepts(kind: SlotKind) -> Vec<String> {
    match kind {
        SlotKind::Item => vec!["item".to_string()],
        SlotKind::Tag => vec!["tag".to_string()],
        SlotKind::Any => vec!["item".to_string(), "tag".to_string()],
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldKind {
    Number,
    Text,
    Bool,
    Choice,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldDef {
    pub id: String,
    pub label: String,
    pub kind: FieldKind,
    /// Default value as string (parse according to kind).
    pub default: String,
    /// Choices for FieldKind::Choice.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
}

impl FieldDef {
    pub fn number(id: impl Into<String>, label: impl Into<String>, default: impl Into<String>) -> Self {
        Self { id: id.into(), label: label.into(), kind: FieldKind::Number, default: default.into(), choices: vec![] }
    }
    pub fn text(id: impl Into<String>, label: impl Into<String>, default: impl Into<String>) -> Self {
        Self { id: id.into(), label: label.into(), kind: FieldKind::Text, default: default.into(), choices: vec![] }
    }
    pub fn bool(id: impl Into<String>, label: impl Into<String>, default: bool) -> Self {
        Self { id: id.into(), label: label.into(), kind: FieldKind::Bool, default: if default { "true".into() } else { "false".into() }, choices: vec![] }
    }
    pub fn choice(id: impl Into<String>, label: impl Into<String>, default: impl Into<String>, choices: &[&str]) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            kind: FieldKind::Choice,
            default: default.into(),
            choices: choices.iter().map(|s| s.to_string()).collect(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GuiLayoutKind {
    /// Standard 3x3 crafting grid + output.
    CraftingShaped,
    /// Shapeless inputs list + output.
    CraftingShapeless,
    /// Furnace-like: input + fuel/heat concept optional + output.
    Cooking,
    /// Single input -> single output.
    Stonecutting,
    /// Smithing: template + base + addition -> result.
    Smithing,
    /// Generic rows/slots (operations, custom).
    GenericRows,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecipeTypeDef {
    pub id: String,
    /// Namespace/owner, e.g. "kubejs".
    pub namespace: String,
    pub label: String,
    pub layout: GuiLayoutKind,
    pub slots: Vec<SlotDef>,
    pub fields: Vec<FieldDef>,
    /// KubeJS event method name, e.g. "shaped", "smelting", "remove".
    pub js_method: String,
    pub supports_output_count: bool,
    /// True for recipe-removal/replacement operations rather than normal crafting recipes.
    #[serde(default)]
    pub is_operation: bool,
}

impl RecipeTypeDef {
    pub fn slot(&self, id: &str) -> Option<&SlotDef> {
        self.slots.iter().find(|s| s.id == id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecipeInstance {
    pub type_id: String,
    pub slot_values: BTreeMap<String, String>,
    pub field_values: BTreeMap<String, String>,
    /// Extra raw JS/JSON payload for custom or unknown cases.
    pub raw_extra: String,
    pub enabled: bool,
}

impl Default for RecipeInstance {
    fn default() -> Self {
        Self {
            type_id: String::new(),
            slot_values: BTreeMap::new(),
            field_values: BTreeMap::new(),
            raw_extra: String::new(),
            enabled: true,
        }
    }
}

impl RecipeInstance {
    pub fn new(type_id: impl Into<String>) -> Self {
        Self { type_id: type_id.into(), ..Self::default() }
    }

    pub fn with_slot(mut self, id: impl Into<String>, value: impl Into<String>) -> Self {
        self.slot_values.insert(id.into(), value.into());
        self
    }

    pub fn with_field(mut self, id: impl Into<String>, value: impl Into<String>) -> Self {
        self.field_values.insert(id.into(), value.into());
        self
    }

    pub fn get_slot(&self, id: &str) -> &str {
        self.slot_values.get(id).map(|s| s.as_str()).unwrap_or("")
    }

    pub fn get_field(&self, id: &str) -> &str {
        self.field_values.get(id).map(|s| s.as_str()).unwrap_or("")
    }

    /// Emit a KubeJS JS line/block for this instance using the given type definition.
    /// Returns an empty string for disabled instances.
    pub fn to_js(&self, def: &RecipeTypeDef) -> String {
        if !self.enabled {
            return String::new();
        }
        emit_js(def, self)
    }
}
// ---------------------------------------------------------------------------
// Built-in KubeJS 1.20 recipe definitions
// ---------------------------------------------------------------------------

pub fn builtin_recipe_types() -> Vec<RecipeTypeDef> {
    vec![
        def_shaped(),
        def_shapeless(),
        def_smelting("kubejs:smelting", "Smelting", "smelting"),
        def_smelting("kubejs:blasting", "Blasting", "blasting"),
        def_smelting("kubejs:smoking", "Smoking", "smoking"),
        def_smelting("kubejs:campfire_cooking", "Campfire cooking", "campfireCooking"),
        def_stonecutting(),
        def_smithing_transform(),
        def_custom(),
        def_remove_output(),
        def_remove_input(),
        def_remove_mod(),
        def_replace_input(),
        def_replace_output(),
    ]
}

pub fn find_builtin(type_id: &str) -> Option<RecipeTypeDef> {
    builtin_recipe_types().into_iter().find(|d| d.id == type_id)
}

fn def_shaped() -> RecipeTypeDef {
    let mut slots = Vec::new();
    for row in 0..3u8 {
        for col in 0..3u8 {
            let idx = row * 3 + col + 1;
            slots.push(SlotDef::new(format!("g{}", idx), format!("Slot {}", idx), SlotKind::Any, false).at(row, col));
        }
    }
    slots.push(SlotDef::new("output", "Output", SlotKind::Item, true).at(1, 4).count_optional(true));
    RecipeTypeDef {
        id: "kubejs:shaped".to_string(),
        namespace: "kubejs".to_string(),
        label: "Shaped crafting".to_string(),
        layout: GuiLayoutKind::CraftingShaped,
        slots,
        fields: vec![
            FieldDef::text("id", "Recipe ID (optional)", ""),
        ],
        js_method: "shaped".to_string(),
        supports_output_count: true,
        is_operation: false,
    }
}

fn def_shapeless() -> RecipeTypeDef {
    let mut slots = Vec::new();
    for i in 1..=9u8 {
        slots.push(SlotDef::new(format!("in{}", i), format!("Input {}", i), SlotKind::Any, false));
    }
    slots.push(SlotDef::new("output", "Output", SlotKind::Item, true).count_optional(true));
    RecipeTypeDef {
        id: "kubejs:shapeless".to_string(),
        namespace: "kubejs".to_string(),
        label: "Shapeless crafting".to_string(),
        layout: GuiLayoutKind::CraftingShapeless,
        slots,
        fields: vec![FieldDef::text("id", "Recipe ID (optional)", "")],
        js_method: "shapeless".to_string(),
        supports_output_count: true,
        is_operation: false,
    }
}

fn def_smelting(id: &str, label: &str, method: &str) -> RecipeTypeDef {
    RecipeTypeDef {
        id: id.to_string(),
        namespace: "kubejs".to_string(),
        label: label.to_string(),
        layout: GuiLayoutKind::Cooking,
        slots: vec![
            SlotDef::new("input", "Input", SlotKind::Any, false).at(0, 0),
            SlotDef::new("output", "Output", SlotKind::Item, true).at(0, 2).count_optional(true),
        ],
        fields: vec![
            FieldDef::number("xp", "XP", "0.1"),
            FieldDef::number("time", "Time (ticks)", "200"),
            FieldDef::text("id", "Recipe ID (optional)", ""),
        ],
        js_method: method.to_string(),
        supports_output_count: false,
        is_operation: false,
    }
}

fn def_stonecutting() -> RecipeTypeDef {
    RecipeTypeDef {
        id: "kubejs:stonecutting".to_string(),
        namespace: "kubejs".to_string(),
        label: "Stonecutting".to_string(),
        layout: GuiLayoutKind::Stonecutting,
        slots: vec![
            SlotDef::new("input", "Input", SlotKind::Any, false).at(0, 0),
            SlotDef::new("output", "Output", SlotKind::Item, true).at(0, 2).count_optional(true),
        ],
        fields: vec![FieldDef::text("id", "Recipe ID (optional)", "")],
        js_method: "stonecutting".to_string(),
        supports_output_count: true,
        is_operation: false,
    }
}

fn def_smithing_transform() -> RecipeTypeDef {
    RecipeTypeDef {
        id: "kubejs:smithing_transform".to_string(),
        namespace: "kubejs".to_string(),
        label: "Smithing transform (1.20)".to_string(),
        layout: GuiLayoutKind::Smithing,
        slots: vec![
            SlotDef::new("template", "Template", SlotKind::Any, false).at(0, 0),
            SlotDef::new("base", "Base", SlotKind::Any, false).at(0, 1),
            SlotDef::new("addition", "Addition", SlotKind::Any, false).at(0, 2),
            SlotDef::new("output", "Result", SlotKind::Item, true).at(0, 4),
        ],
        fields: vec![FieldDef::text("id", "Recipe ID (optional)", "")],
        js_method: "smithing".to_string(),
        supports_output_count: false,
        is_operation: false,
    }
}

fn def_custom() -> RecipeTypeDef {
    RecipeTypeDef {
        id: "kubejs:custom".to_string(),
        namespace: "kubejs".to_string(),
        label: "Custom JSON / JS".to_string(),
        layout: GuiLayoutKind::GenericRows,
        slots: vec![],
        fields: vec![
            FieldDef::text("method", "Event method", "custom"),
            FieldDef::text("payload", "Payload (JS/JSON)", "{}"),
        ],
        js_method: "custom".to_string(),
        supports_output_count: false,
        is_operation: false,
    }
}

fn def_remove_output() -> RecipeTypeDef {
    op_def("kubejs:remove_output", "Remove by output", "remove", "output", "Output filter (item/tag/id)")
}
fn def_remove_input() -> RecipeTypeDef {
    op_def("kubejs:remove_input", "Remove by input", "remove", "input", "Input filter (item/tag)")
}
fn def_remove_mod() -> RecipeTypeDef {
    op_def("kubejs:remove_mod", "Remove by mod", "remove", "mod", "Mod id")
}
fn def_replace_input() -> RecipeTypeDef {
    RecipeTypeDef {
        id: "kubejs:replace_input".to_string(),
        namespace: "kubejs".to_string(),
        label: "Replace input".to_string(),
        layout: GuiLayoutKind::GenericRows,
        slots: vec![
            SlotDef::new("filter", "Filter (optional)", SlotKind::Any, false),
            SlotDef::new("from", "From", SlotKind::Any, false),
            SlotDef::new("to", "To", SlotKind::Any, false),
        ],
        fields: vec![
            FieldDef::text("filter_kind", "Filter kind", "output"),
            FieldDef::text("filter_value", "Filter value (optional)", ""),
        ],
        js_method: "replaceInput".to_string(),
        supports_output_count: false,
        is_operation: true,
    }
}
fn def_replace_output() -> RecipeTypeDef {
    RecipeTypeDef {
        id: "kubejs:replace_output".to_string(),
        namespace: "kubejs".to_string(),
        label: "Replace output".to_string(),
        layout: GuiLayoutKind::GenericRows,
        slots: vec![
            SlotDef::new("filter", "Filter (optional)", SlotKind::Any, false),
            SlotDef::new("from", "From", SlotKind::Any, false),
            SlotDef::new("to", "To", SlotKind::Any, false),
        ],
        fields: vec![
            FieldDef::text("filter_kind", "Filter kind", "input"),
            FieldDef::text("filter_value", "Filter value (optional)", ""),
        ],
        js_method: "replaceOutput".to_string(),
        supports_output_count: false,
        is_operation: true,
    }
}

fn op_def(id: &str, label: &str, method: &str, field_id: &str, field_label: &str) -> RecipeTypeDef {
    RecipeTypeDef {
        id: id.to_string(),
        namespace: "kubejs".to_string(),
        label: label.to_string(),
        layout: GuiLayoutKind::GenericRows,
        slots: vec![],
        fields: vec![FieldDef::text(field_id, field_label, "")],
        js_method: method.to_string(),
        supports_output_count: false,
        is_operation: true,
    }
}
// ---------------------------------------------------------------------------
// JS emission (KubeJS 1.20 style)
// ---------------------------------------------------------------------------

fn js_str(value: &str) -> String {
    // Minimal JS string escaping for single-quoted strings.
    let mut out = String::with_capacity(value.len() + 2);
    out.push('\'');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(ch),
        }
    }
    out.push('\'');
    out
}

fn clean(value: &str) -> String {
    value.trim().to_string()
}

fn is_blank(value: &str) -> bool {
    value.trim().is_empty()
}

fn format_ingredient(value: &str) -> String {
    let v = clean(value);
    if v.is_empty() {
        return String::new();
    }
    // Allow raw JS object/array literals to pass through (advanced use).
    if (v.starts_with('{') && v.ends_with('}')) || (v.starts_with('[') && v.ends_with(']')) {
        return v;
    }
    // Normalize tag prefix: "#minecraft:logs" stays as-is; "tag:minecraft:logs" -> "#minecraft:logs"
    if let Some(rest) = v.strip_prefix("tag:") {
        return js_str(&format!("#{}", rest));
    }
    // If user typed "#foo:bar" keep as tag string.
    js_str(&v)
}

fn format_output(value: &str, count: Option<i64>) -> String {
    let v = clean(value);
    if v.is_empty() {
        return js_str("minecraft:air");
    }
    if (v.starts_with('{') && v.ends_with('}')) || (v.starts_with('[') && v.ends_with(']')) {
        return v;
    }
    let n = count.unwrap_or(1).max(1);
    if n > 1 {
        // KubeJS accepts Item.of('id', count) or 'Nx id' in some forms; Item.of is explicit.
        format!("Item.of({}, {})", js_str(&v), n)
    } else {
        js_str(&v)
    }
}

fn parse_count(value: &str) -> Option<i64> {
    let v = value.trim();
    if v.is_empty() {
        return None;
    }
    v.parse::<i64>().ok()
}

fn emit_js(def: &RecipeTypeDef, inst: &RecipeInstance) -> String {
    match def.id.as_str() {
        "kubejs:shaped" => emit_shaped(inst),
        "kubejs:shapeless" => emit_shapeless(inst),
        "kubejs:smelting" | "kubejs:blasting" | "kubejs:smoking" | "kubejs:campfire_cooking" => {
            emit_cooking(def, inst)
        }
        "kubejs:stonecutting" => emit_stonecutting(inst),
        "kubejs:smithing_transform" => emit_smithing_transform(inst),
        "kubejs:custom" => emit_custom(inst),
        "kubejs:remove_output" => emit_remove("output", inst.get_field("output")),
        "kubejs:remove_input" => emit_remove("input", inst.get_field("input")),
        "kubejs:remove_mod" => emit_remove("mod", inst.get_field("mod")),
        "kubejs:replace_input" => emit_replace("replaceInput", inst),
        "kubejs:replace_output" => emit_replace("replaceOutput", inst),
        _ => emit_generic(def, inst),
    }
}

fn emit_shaped(inst: &RecipeInstance) -> String {
    let output = format_output(inst.get_slot("output"), parse_count(inst.get_field("count")));
    // Build 3x3 grid and key map.
    let mut key_map: BTreeMap<String, String> = BTreeMap::new();
    let mut sym_by_ing: BTreeMap<String, char> = BTreeMap::new();
    let mut next_sym: u8 = b'A';
    let mut rows: Vec<String> = Vec::new();
    for r in 0..3u8 {
        let mut row = String::new();
        for c in 0..3u8 {
            let idx = r * 3 + c + 1;
            let val = inst.get_slot(&format!("g{}", idx));
            if is_blank(val) {
                row.push(' ');
                continue;
            }
            let ing = clean(val);
            let sym = if let Some(&s) = sym_by_ing.get(&ing) {
                s
            } else {
                let s = next_sym as char;
                next_sym = next_sym.saturating_add(1);
                sym_by_ing.insert(ing.clone(), s);
                key_map.insert(s.to_string(), format_ingredient(&ing));
                s
            };
            row.push(sym);
        }
        rows.push(row);
    }
    // Trim trailing empty rows/cols is optional; keep 3x3 for clarity.
    let pattern = format!("[{}, {}, {}]", js_str(&rows[0]), js_str(&rows[1]), js_str(&rows[2]));
    let mut key_parts: Vec<String> = Vec::new();
    for (k, v) in &key_map {
        key_parts.push(format!("{}: {}", k, v));
    }
    let key = format!("{{{}}}", key_parts.join(", "));
    let mut line = format!("  event.shaped({}, {}, {})", output, pattern, key);
    if let Some(id) = non_empty(inst.get_field("id")) {
        line.push_str(&format!(".id({})", js_str(&id)));
    }
    line
}

fn emit_shapeless(inst: &RecipeInstance) -> String {
    let output = format_output(inst.get_slot("output"), parse_count(inst.get_field("count")));
    let mut ings: Vec<String> = Vec::new();
    for i in 1..=9u8 {
        let v = inst.get_slot(&format!("in{}", i));
        if !is_blank(v) {
            ings.push(format_ingredient(v));
        }
    }
    let mut line = format!("  event.shapeless({}, [{}])", output, ings.join(", "));
    if let Some(id) = non_empty(inst.get_field("id")) {
        line.push_str(&format!(".id({})", js_str(&id)));
    }
    line
}

fn emit_cooking(def: &RecipeTypeDef, inst: &RecipeInstance) -> String {
    let output = format_output(inst.get_slot("output"), parse_count(inst.get_field("count")));
    let input = format_ingredient(inst.get_slot("input"));
    let input = if input.is_empty() { js_str("minecraft:air") } else { input };
    let mut line = format!("  event.{}({}, {})", def.js_method, output, input);
    if let Some(xp) = non_empty(inst.get_field("xp")) {
        line.push_str(&format!(".xp({})", xp));
    }
    if let Some(time) = non_empty(inst.get_field("time")) {
        // KubeJS cooking uses cookingTime() in 1.20; keep both-safe by emitting cookingTime.
        line.push_str(&format!(".cookingTime({})", time));
    }
    if let Some(id) = non_empty(inst.get_field("id")) {
        line.push_str(&format!(".id({})", js_str(&id)));
    }
    line
}

fn emit_stonecutting(inst: &RecipeInstance) -> String {
    let output = format_output(inst.get_slot("output"), parse_count(inst.get_field("count")));
    let input = format_ingredient(inst.get_slot("input"));
    let input = if input.is_empty() { js_str("minecraft:air") } else { input };
    let mut line = format!("  event.stonecutting({}, {})", output, input);
    if let Some(id) = non_empty(inst.get_field("id")) {
        line.push_str(&format!(".id({})", js_str(&id)));
    }
    line
}

fn emit_smithing_transform(inst: &RecipeInstance) -> String {
    // KubeJS 1.20: event.smithing(result, template, base, addition)
    let result = format_output(inst.get_slot("output"), None);
    let template = format_ingredient(inst.get_slot("template"));
    let base = format_ingredient(inst.get_slot("base"));
    let addition = format_ingredient(inst.get_slot("addition"));
    let mut line = format!(
        "  event.smithing({}, {}, {}, {})",
        result,
        if template.is_empty() { js_str("minecraft:air") } else { template },
        if base.is_empty() { js_str("minecraft:air") } else { base },
        if addition.is_empty() { js_str("minecraft:air") } else { addition },
    );
    if let Some(id) = non_empty(inst.get_field("id")) {
        line.push_str(&format!(".id({})", js_str(&id)));
    }
    line
}

fn emit_custom(inst: &RecipeInstance) -> String {
    let method = clean(inst.get_field("method"));
    let method = if method.is_empty() { "custom".to_string() } else { method };
    let payload = inst.get_field("payload").trim();
    let payload = if payload.is_empty() { "{}" } else { payload };
    // If payload already looks like a full event call, pass through.
    if payload.starts_with("event.") {
        let mut p = payload.to_string();
        if !p.trim_end().ends_with(';') {
            p.push(';');
        }
        return format!("  {}", p.trim());
    }
    format!("  event.{}({})", method, payload)
}

fn emit_remove(kind: &str, value: &str) -> String {
    let v = clean(value);
    if v.is_empty() {
        return "  // event.remove({})".to_string();
    }
    // Support id/output/input/mod; if value looks like a namespaced id and kind==output, use {output:...}
    let obj = format!("{{ {}: {} }}", kind, js_str(&v));
    format!("  event.remove({})", obj)
}

fn emit_replace(method: &str, inst: &RecipeInstance) -> String {
    let filter_kind = clean(inst.get_field("filter_kind"));
    let filter_value = clean(inst.get_field("filter_value"));
    let from = inst.get_slot("from");
    let to = inst.get_slot("to");
    let from_s = if is_blank(from) { js_str("minecraft:air") } else { format_ingredient(from) };
    let to_s = if is_blank(to) { js_str("minecraft:air") } else { format_ingredient(to) };
    if !filter_kind.is_empty() && !filter_value.is_empty() {
        let filter = format!("{{ {}: {} }}", filter_kind, js_str(&filter_value));
        format!("  event.{}({}, {}, {})", method, filter, from_s, to_s)
    } else {
        format!("  event.{}({}, {})", method, from_s, to_s)
    }
}

fn emit_generic(def: &RecipeTypeDef, inst: &RecipeInstance) -> String {
    // Fallback: emit method with slot values in definition order.
    let mut args: Vec<String> = Vec::new();
    for slot in &def.slots {
        let v = inst.get_slot(&slot.id);
        if !is_blank(v) {
            args.push(format_ingredient(v));
        }
    }
    if args.is_empty() && !inst.raw_extra.trim().is_empty() {
        return format!("  event.{}({})", def.js_method, inst.raw_extra.trim());
    }
    format!("  event.{}({})", def.js_method, args.join(", "))
}

fn non_empty(value: &str) -> Option<String> {
    let v = value.trim();
    if v.is_empty() { None } else { Some(v.to_string()) }
}

/// Wrap JS recipe lines in a modern KubeJS 1.20 ServerEvents.recipes handler.
pub fn wrap_server_event_recipes(lines: &[String]) -> String {
    let mut out = String::new();
    out.push_str("ServerEvents.recipes(event => {\n");
    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        out.push_str(line);
        if !line.trim_end().ends_with(';') && !line.trim_end().ends_with('}') {
            out.push(';');
        }
        out.push('\n');
    }
    out.push_str("});\n");
    out
}

/// Generate a full script from instances using builtin definitions.
pub fn generate_script(instances: &[RecipeInstance]) -> String {
    let defs = builtin_recipe_types();
    let mut lines: Vec<String> = Vec::new();
    for inst in instances {
        if !inst.enabled {
            continue;
        }
        let def = defs.iter().find(|d| d.id == inst.type_id);
        if let Some(def) = def {
            let line = inst.to_js(def);
            if !line.trim().is_empty() {
                lines.push(line);
            }
        } else if !inst.raw_extra.trim().is_empty() {
            // Unknown type: emit raw line as custom.
            let mut raw = inst.raw_extra.trim().to_string();
            if !raw.starts_with("event.") {
                raw = format!("event.custom({})", raw);
            }
            lines.push(format!("  {}", raw));
        }
    }
    wrap_server_event_recipes(&lines)
}
// ---------------------------------------------------------------------------
// Parsing (tolerant, line-oriented; good for common KubeJS recipe scripts)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseResult {
    pub instances: Vec<RecipeInstance>,
    pub warnings: Vec<String>,
}

/// Parse a full script. Recognizes known `event.<method>(...)` calls; unknown
/// recipe-like calls fall back to a custom instance preserving the raw call.
pub fn parse_script(source: &str) -> ParseResult {
    let mut instances = Vec::new();
    let mut warnings = Vec::new();
    for stmt in split_statements(source) {
        let trimmed = stmt.trim();
        if trimmed.is_empty() {
            continue;
        }
        // Only care about event.* calls.
        if !trimmed.contains("event.") {
            continue;
        }
        // Skip the wrapper itself.
        if trimmed.starts_with("ServerEvents.recipes") || trimmed.starts_with("ServerEvents.recipe") {
            // Try to parse inner body if it's a one-liner with braces.
            if let Some(body) = extract_braced_body(trimmed) {
                let inner = parse_script(&body);
                instances.extend(inner.instances);
                warnings.extend(inner.warnings);
            }
            continue;
        }
        match parse_js_call(trimmed) {
            Some(inst) => instances.push(inst),
            None => {
                // Not a recognized recipe call; ignore silently unless it looks like event.*
                if trimmed.starts_with("event.") {
                    // fallback custom
                    instances.push(parse_unknown_event_call(trimmed));
                }
            }
        }
    }
    ParseResult { instances, warnings }
}

/// Parse a single JS call statement into a RecipeInstance.
/// Accepts forms like `event.shaped(...)`, `event.recipes.minecraft.smelting(...)` is NOT handled (returned as custom by parse_script).
pub fn parse_js_call(stmt: &str) -> Option<RecipeInstance> {
    let s = stmt.trim().trim_end_matches(';').trim();
    let s = s.strip_prefix("event.").unwrap_or(s);
    // method name is identifier up to '('
    let paren = s.find('(')?;
    let method = s[..paren].trim();
    if method.is_empty() || method.contains(' ') || method.contains('.') {
        // e.g. recipes.create.mixing - not a simple builtin; let caller treat as unknown
        return None;
    }
    let args_str = extract_paren_args(s)?;
    let args = split_top_level_args(&args_str);

    match method {
        "shaped" => parse_shaped(&args),
        "shapeless" => parse_shapeless(&args),
        "smelting" | "blasting" | "smoking" | "campfireCooking" | "campfire_cooking" => {
            parse_cooking(method, &args)
        }
        "stonecutting" => parse_stonecutting(&args),
        "smithing" | "smithingTransform" | "smithing_transform" => parse_smithing(&args),
        "remove" => parse_remove(&args),
        "replaceInput" => parse_replace("kubejs:replace_input", &args),
        "replaceOutput" => parse_replace("kubejs:replace_output", &args),
        "custom" => parse_custom(&args),
        _ => None,
    }
}

fn parse_unknown_event_call(stmt: &str) -> RecipeInstance {
    let mut inst = RecipeInstance::new("kubejs:custom");
    let s = stmt.trim().trim_end_matches(';').trim();
    let inner = s.strip_prefix("event.").unwrap_or(s);
    // try to split method(payload)
    if let Some(paren) = inner.find('(') {
        let method = inner[..paren].trim();
        let payload = extract_paren_args(inner).unwrap_or_else(|| inner[paren + 1..].to_string());
        inst.field_values.insert("method".to_string(), method.to_string());
        inst.field_values.insert("payload".to_string(), payload.trim().to_string());
        inst.raw_extra = s.to_string();
    } else {
        inst.field_values.insert("method".to_string(), "custom".to_string());
        inst.field_values.insert("payload".to_string(), inner.to_string());
        inst.raw_extra = s.to_string();
    }
    inst
}

fn parse_shaped(args: &[String]) -> Option<RecipeInstance> {
    // shaped(output, pattern, key) or shaped(output, pattern, key).id(...)
    if args.len() < 3 {
        return None;
    }
    let mut inst = RecipeInstance::new("kubejs:shaped");
    let (out, out_count) = parse_output_arg(&args[0]);
    inst.slot_values.insert("output".to_string(), out);
    if let Some(c) = out_count {
        inst.field_values.insert("count".to_string(), c.to_string());
    }
    let pattern = parse_string_array(&args[1]);
    let key = parse_object_map(&args[2]);
    for (r, row) in pattern.iter().take(3).enumerate() {
        let chars: Vec<char> = row.chars().collect();
        for c in 0..3usize {
            let ch = chars.get(c).copied().unwrap_or(' ');
            let idx = r * 3 + c + 1;
            if ch == ' ' {
                continue;
            }
            let sym = ch.to_string();
            if let Some(ing) = key.get(&sym) {
                inst.slot_values.insert(format!("g{}", idx), ing.clone());
            } else {
                inst.slot_values.insert(format!("g{}", idx), sym);
            }
        }
    }
    Some(inst)
}

fn parse_shapeless(args: &[String]) -> Option<RecipeInstance> {
    if args.len() < 2 {
        return None;
    }
    let mut inst = RecipeInstance::new("kubejs:shapeless");
    let (out, out_count) = parse_output_arg(&args[0]);
    inst.slot_values.insert("output".to_string(), out);
    if let Some(c) = out_count {
        inst.field_values.insert("count".to_string(), c.to_string());
    }
    let ings = parse_mixed_array(&args[1]);
    for (i, ing) in ings.iter().take(9).enumerate() {
        inst.slot_values.insert(format!("in{}", i + 1), ing.clone());
    }
    Some(inst)
}

fn parse_cooking(method: &str, args: &[String]) -> Option<RecipeInstance> {
    if args.is_empty() {
        return None;
    }
    let type_id = match method {
        "smelting" => "kubejs:smelting",
        "blasting" => "kubejs:blasting",
        "smoking" => "kubejs:smoking",
        "campfireCooking" | "campfire_cooking" => "kubejs:campfire_cooking",
        _ => "kubejs:smelting",
    };
    let mut inst = RecipeInstance::new(type_id);
    let (out, _) = parse_output_arg(&args[0]);
    inst.slot_values.insert("output".to_string(), out);
    if args.len() > 1 {
        inst.slot_values.insert("input".to_string(), parse_ingredient_arg(&args[1]));
    }
    // Optional xp/time as positional args (rare) or chained; positional: (out, in, xp, time)
    if args.len() > 2 {
        let v = unquote(&args[2]);
        if !v.is_empty() { inst.field_values.insert("xp".to_string(), v); }
    }
    if args.len() > 3 {
        let v = unquote(&args[3]);
        if !v.is_empty() { inst.field_values.insert("time".to_string(), v); }
    }
    Some(inst)
}

fn parse_stonecutting(args: &[String]) -> Option<RecipeInstance> {
    if args.is_empty() { return None; }
    let mut inst = RecipeInstance::new("kubejs:stonecutting");
    let (out, count) = parse_output_arg(&args[0]);
    inst.slot_values.insert("output".to_string(), out);
    if let Some(c) = count { inst.field_values.insert("count".to_string(), c.to_string()); }
    if args.len() > 1 {
        inst.slot_values.insert("input".to_string(), parse_ingredient_arg(&args[1]));
    }
    Some(inst)
}

fn parse_smithing(args: &[String]) -> Option<RecipeInstance> {
    // 1.20: smithing(result, template, base, addition) OR older smithing(result, base, addition)
    if args.len() < 3 { return None; }
    let mut inst = RecipeInstance::new("kubejs:smithing_transform");
    let (out, _) = parse_output_arg(&args[0]);
    inst.slot_values.insert("output".to_string(), out);
    if args.len() >= 4 {
        inst.slot_values.insert("template".to_string(), parse_ingredient_arg(&args[1]));
        inst.slot_values.insert("base".to_string(), parse_ingredient_arg(&args[2]));
        inst.slot_values.insert("addition".to_string(), parse_ingredient_arg(&args[3]));
    } else {
        // older 3-arg form: result, base, addition (no template)
        inst.slot_values.insert("base".to_string(), parse_ingredient_arg(&args[1]));
        inst.slot_values.insert("addition".to_string(), parse_ingredient_arg(&args[2]));
    }
    Some(inst)
}

fn parse_remove(args: &[String]) -> Option<RecipeInstance> {
    if args.is_empty() { return None; }
    let raw = args[0].trim();
    // object form: { output: 'x' } / { input: 'x' } / { mod: 'x' } / { id: 'x' }
    if raw.starts_with('{') {
        let map = parse_object_map(raw);
        for key in ["output", "input", "mod", "id", "type"] {
            if let Some(v) = map.get(key) {
                let type_id = match key {
                    "output" => "kubejs:remove_output",
                    "input" => "kubejs:remove_input",
                    "mod" => "kubejs:remove_mod",
                    _ => "kubejs:remove_output",
                };
                let mut inst = RecipeInstance::new(type_id);
                inst.field_values.insert(key.to_string(), v.clone());
                // also store in common field names
                if key == "id" || key == "type" {
                    inst.field_values.insert("output".to_string(), v.clone());
                }
                return Some(inst);
            }
        }
        // unknown filter object
        let mut inst = RecipeInstance::new("kubejs:custom");
        inst.field_values.insert("method".to_string(), "remove".to_string());
        inst.field_values.insert("payload".to_string(), raw.to_string());
        return Some(inst);
    }
    // string form: remove('mod:id') -> treat as output/id filter
    let mut inst = RecipeInstance::new("kubejs:remove_output");
    inst.field_values.insert("output".to_string(), unquote(raw));
    Some(inst)
}

fn parse_replace(type_id: &str, args: &[String]) -> Option<RecipeInstance> {
    // replaceInput(filter?, from, to) or replaceInput(from, to)
    let mut inst = RecipeInstance::new(type_id);
    if args.len() >= 3 {
        let filter_raw = args[0].trim();
        if filter_raw.starts_with('{') {
            let map = parse_object_map(filter_raw);
            if let Some((k, v)) = map.iter().next() {
                inst.field_values.insert("filter_kind".to_string(), k.clone());
                inst.field_values.insert("filter_value".to_string(), v.clone());
            }
        } else {
            // maybe a plain filter string
            inst.field_values.insert("filter_value".to_string(), unquote(filter_raw));
        }
        inst.slot_values.insert("from".to_string(), parse_ingredient_arg(&args[1]));
        inst.slot_values.insert("to".to_string(), parse_ingredient_arg(&args[2]));
    } else if args.len() == 2 {
        inst.slot_values.insert("from".to_string(), parse_ingredient_arg(&args[0]));
        inst.slot_values.insert("to".to_string(), parse_ingredient_arg(&args[1]));
    } else {
        return None;
    }
    Some(inst)
}

fn parse_custom(args: &[String]) -> Option<RecipeInstance> {
    let mut inst = RecipeInstance::new("kubejs:custom");
    let payload = args.first().cloned().unwrap_or_else(|| "{}".to_string());
    inst.field_values.insert("method".to_string(), "custom".to_string());
    inst.field_values.insert("payload".to_string(), payload);
    Some(inst)
}
// ---------------------------------------------------------------------------
// Low-level parsing helpers
// ---------------------------------------------------------------------------

fn split_statements(source: &str) -> Vec<String> {
    // Split on semicolons/newlines while respecting quotes and parens/braces/brackets.
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut depth_paren: i32 = 0;
    let mut depth_brace: i32 = 0;
    let mut depth_brack: i32 = 0;
    let mut in_str: Option<char> = None;
    let mut escape = false;
    let chars: Vec<char> = source.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        if let Some(q) = in_str {
            cur.push(ch);
            if escape {
                escape = false;
            } else if ch == '\\' {
                escape = true;
            } else if ch == q {
                in_str = None;
            }
            i += 1;
            continue;
        }
        match ch {
            '\'' | '"' | '`' => {
                in_str = Some(ch);
                cur.push(ch);
            }
            '(' => { depth_paren += 1; cur.push(ch); }
            ')' => { depth_paren -= 1; cur.push(ch); }
            '{' => { depth_brace += 1; cur.push(ch); }
            '}' => { depth_brace -= 1; cur.push(ch); }
            '[' => { depth_brack += 1; cur.push(ch); }
            ']' => { depth_brack -= 1; cur.push(ch); }
            ';' if depth_paren == 0 && depth_brace == 0 && depth_brack == 0 => {
                let t = cur.trim().to_string();
                if !t.is_empty() { out.push(t); }
                cur.clear();
            }
            '\n' if depth_paren == 0 && depth_brace == 0 && depth_brack == 0 => {
                // Treat newline as statement boundary only when it looks like a complete statement.
                let t = cur.trim().to_string();
                if !t.is_empty() {
                    // keep accumulating if line is just a wrapper opener
                    if t.ends_with('{') || t.ends_with('(') || t.ends_with(',') {
                        cur.push(ch);
                    } else {
                        out.push(t);
                        cur.clear();
                    }
                }
            }
            _ => cur.push(ch),
        }
        i += 1;
    }
    let t = cur.trim().to_string();
    if !t.is_empty() { out.push(t); }
    out
}

fn extract_paren_args(call: &str) -> Option<String> {
    let start = call.find('(')?;
    let mut depth: i32 = 0;
    let mut in_str: Option<char> = None;
    let mut escape = false;
    let chars: Vec<char> = call.chars().collect();
    let mut end: Option<usize> = None;
    for (i, &ch) in chars.iter().enumerate().skip(start) {
        if let Some(q) = in_str {
            if escape { escape = false; }
            else if ch == '\\' { escape = true; }
            else if ch == q { in_str = None; }
            continue;
        }
        match ch {
            '\'' | '"' | '`' => in_str = Some(ch),
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 { end = Some(i); break; }
            }
            _ => {}
        }
    }
    let end = end?;
    Some(chars[start + 1..end].iter().collect())
}

fn extract_braced_body(s: &str) -> Option<String> {
    let start = s.find('{')?;
    let mut depth: i32 = 0;
    let mut in_str: Option<char> = None;
    let mut escape = false;
    let chars: Vec<char> = s.chars().collect();
    let mut end: Option<usize> = None;
    for (i, &ch) in chars.iter().enumerate().skip(start) {
        if let Some(q) = in_str {
            if escape { escape = false; }
            else if ch == '\\' { escape = true; }
            else if ch == q { in_str = None; }
            continue;
        }
        match ch {
            '\'' | '"' | '`' => in_str = Some(ch),
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 { end = Some(i); break; }
            }
            _ => {}
        }
    }
    let end = end?;
    Some(chars[start + 1..end].iter().collect())
}

fn split_top_level_args(args: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut depth_paren: i32 = 0;
    let mut depth_brace: i32 = 0;
    let mut depth_brack: i32 = 0;
    let mut in_str: Option<char> = None;
    let mut escape = false;
    for ch in args.chars() {
        if let Some(q) = in_str {
            cur.push(ch);
            if escape { escape = false; }
            else if ch == '\\' { escape = true; }
            else if ch == q { in_str = None; }
            continue;
        }
        match ch {
            '\'' | '"' | '`' => { in_str = Some(ch); cur.push(ch); }
            '(' => { depth_paren += 1; cur.push(ch); }
            ')' => { depth_paren -= 1; cur.push(ch); }
            '{' => { depth_brace += 1; cur.push(ch); }
            '}' => { depth_brace -= 1; cur.push(ch); }
            '[' => { depth_brack += 1; cur.push(ch); }
            ']' => { depth_brack -= 1; cur.push(ch); }
            ',' if depth_paren == 0 && depth_brace == 0 && depth_brack == 0 => {
                out.push(cur.trim().to_string());
                cur.clear();
            }
            _ => cur.push(ch),
        }
    }
    let t = cur.trim().to_string();
    if !t.is_empty() { out.push(t); }
    out
}

fn unquote(s: &str) -> String {
    let t = s.trim();
    if t.len() >= 2 {
        let bytes = t.as_bytes();
        let first = bytes[0] as char;
        let last = bytes[t.len() - 1] as char;
        if (first == '\'' && last == '\'') || (first == '"' && last == '"') || (first == '`' && last == '`') {
            let inner = &t[1..t.len() - 1];
            // unescape basic sequences
            let mut out = String::new();
            let mut chars = inner.chars();
            while let Some(ch) = chars.next() {
                if ch == '\\' {
                    match chars.next() {
                        Some('n') => out.push('\n'),
                        Some('r') => out.push('\r'),
                        Some('t') => out.push('\t'),
                        Some('\\') => out.push('\\'),
                        Some('\'') => out.push('\''),
                        Some('"') => out.push('"'),
                        Some(other) => { out.push('\\'); out.push(other); }
                        None => out.push('\\'),
                    }
                } else {
                    out.push(ch);
                }
            }
            return out;
        }
    }
    t.to_string()
}

fn parse_ingredient_arg(arg: &str) -> String {
    let t = arg.trim();
    // Item.of('id', count) or Item.of('id')
    if t.starts_with("Item.of(") {
        if let Some(inner) = extract_paren_args(t) {
            let parts = split_top_level_args(&inner);
            if let Some(first) = parts.first() {
                return unquote(first);
            }
        }
    }
    // Ingredient.of(...) / Fluid.of(...) etc - keep inner string if simple
    if let Some(dot) = t.find(".of(") {
        let prefix = &t[..dot];
        if matches!(prefix, "Ingredient" | "Fluid" | "Item") {
            if let Some(inner) = extract_paren_args(t) {
                let parts = split_top_level_args(&inner);
                if let Some(first) = parts.first() {
                    let v = unquote(first);
                    if !v.is_empty() { return v; }
                }
            }
        }
    }
    // tag literal '#mod:tag'
    let v = unquote(t);
    v
}

fn parse_output_arg(arg: &str) -> (String, Option<i64>) {
    let t = arg.trim();
    // Item.of('id', count)
    if t.starts_with("Item.of(") {
        if let Some(inner) = extract_paren_args(t) {
            let parts = split_top_level_args(&inner);
            let id = parts.first().map(|s| unquote(s)).unwrap_or_default();
            let count = parts.get(1).and_then(|s| s.trim().parse::<i64>().ok());
            return (id, count);
        }
    }
    // "3x minecraft:stone" or '3x minecraft:stone'
    let v = unquote(t);
    if let Some((n, rest)) = split_count_prefix(&v) {
        return (rest, Some(n));
    }
    (v, None)
}

fn split_count_prefix(s: &str) -> Option<(i64, String)> {
    let t = s.trim();
    // "3x minecraft:stone"
    let mut parts = t.splitn(2, char::is_whitespace);
    let first = parts.next()?;
    let rest = parts.next()?.trim();
    let num_str = first.strip_suffix('x').or_else(|| first.strip_suffix('X'))?;
    let n = num_str.parse::<i64>().ok()?;
    if rest.is_empty() { return None; }
    Some((n, rest.to_string()))
}

fn parse_string_array(arg: &str) -> Vec<String> {
    let t = arg.trim();
    if !t.starts_with('[') {
        return vec![unquote(t)];
    }
    let inner = &t[1..t.len().saturating_sub(1)];
    split_top_level_args(inner).into_iter().map(|s| unquote(&s)).collect()
}

fn parse_mixed_array(arg: &str) -> Vec<String> {
    let t = arg.trim();
    if !t.starts_with('[') {
        let v = parse_ingredient_arg(t);
        return if v.is_empty() { vec![] } else { vec![v] };
    }
    let inner = &t[1..t.len().saturating_sub(1)];
    split_top_level_args(inner)
        .into_iter()
        .map(|s| parse_ingredient_arg(&s))
        .filter(|s| !s.is_empty())
        .collect()
}

fn parse_object_map(arg: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let t = arg.trim();
    if !t.starts_with('{') {
        return out;
    }
    let inner = &t[1..t.len().saturating_sub(1)];
    for entry in split_top_level_args(inner) {
        if let Some((k, v)) = split_object_entry(&entry) {
            out.insert(k, parse_ingredient_arg(&v));
        }
    }
    out
}

fn split_object_entry(entry: &str) -> Option<(String, String)> {
    let t = entry.trim();
    // find top-level ':' 
    let mut depth_paren: i32 = 0;
    let mut depth_brace: i32 = 0;
    let mut depth_brack: i32 = 0;
    let mut in_str: Option<char> = None;
    let mut escape = false;
    for (i, ch) in t.char_indices() {
        if let Some(q) = in_str {
            if escape { escape = false; }
            else if ch == '\\' { escape = true; }
            else if ch == q { in_str = None; }
            continue;
        }
        match ch {
            '\'' | '"' | '`' => in_str = Some(ch),
            '(' => depth_paren += 1,
            ')' => depth_paren -= 1,
            '{' => depth_brace += 1,
            '}' => depth_brace -= 1,
            '[' => depth_brack += 1,
            ']' => depth_brack -= 1,
            ':' if depth_paren == 0 && depth_brace == 0 && depth_brack == 0 => {
                let key = unquote(t[..i].trim());
                let val = t[i + 1..].trim().to_string();
                return Some((key, val));
            }
            _ => {}
        }
    }
    None
}
// ---------------------------------------------------------------------------
// Tests (simple, no external fixtures)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_defs_exist() {
        let defs = builtin_recipe_types();
        assert!(defs.iter().any(|d| d.id == "kubejs:shaped"));
        assert!(defs.iter().any(|d| d.id == "kubejs:smelting"));
        assert!(defs.iter().any(|d| d.id == "kubejs:smithing_transform"));
        assert!(defs.iter().any(|d| d.id == "kubejs:remove_output"));
        assert!(defs.iter().any(|d| d.id == "kubejs:custom"));
    }

    #[test]
    fn emit_shaped_js() {
        let def = find_builtin("kubejs:shaped").unwrap();
        let inst = RecipeInstance::new("kubejs:shaped")
            .with_slot("g1", "minecraft:stick")
            .with_slot("g5", "minecraft:stick")
            .with_slot("output", "minecraft:stick");
        let js = inst.to_js(&def);
        assert!(js.contains("event.shaped("));
        assert!(js.contains("minecraft:stick"));
    }

    #[test]
    fn emit_smithing_transform_js() {
        let def = find_builtin("kubejs:smithing_transform").unwrap();
        let inst = RecipeInstance::new("kubejs:smithing_transform")
            .with_slot("template", "minecraft:netherite_upgrade_smithing_template")
            .with_slot("base", "minecraft:diamond_sword")
            .with_slot("addition", "minecraft:netherite_ingot")
            .with_slot("output", "minecraft:netherite_sword");
        let js = inst.to_js(&def);
        assert!(js.contains("event.smithing("));
        assert!(js.contains("netherite_upgrade_smithing_template"));
    }

    #[test]
    fn parse_shaped_roundish() {
        let src = "event.shaped('minecraft:stick', [' A ', ' A ', '   '], {A: 'minecraft:planks'})";
        let inst = parse_js_call(src).expect("parse");
        assert_eq!(inst.type_id, "kubejs:shaped");
        assert_eq!(inst.get_slot("output"), "minecraft:stick");
        assert_eq!(inst.get_slot("g2"), "minecraft:planks");
    }

    #[test]
    fn parse_remove_output() {
        let src = "event.remove({ output: 'minecraft:diamond_sword' })";
        let inst = parse_js_call(src).expect("parse");
        assert_eq!(inst.type_id, "kubejs:remove_output");
        assert_eq!(inst.get_field("output"), "minecraft:diamond_sword");
    }

    #[test]
    fn generate_script_wraps_server_event() {
        let inst = RecipeInstance::new("kubejs:stonecutting")
            .with_slot("input", "minecraft:stone")
            .with_slot("output", "minecraft:stone_bricks");
        let script = generate_script(&[inst]);
        assert!(script.contains("ServerEvents.recipes"));
        assert!(script.contains("event.stonecutting("));
    }

    #[test]
    fn parse_script_falls_back_to_custom() {
        let src = "ServerEvents.recipes(event => { event.custom({type:'create:mixing',ingredients:[]}) })";
        let res = parse_script(src);
        assert_eq!(res.instances.len(), 1);
        assert_eq!(res.instances[0].type_id, "kubejs:custom");
    }

    #[test]
    fn theme_defaults() {
        let d = RecipeUiTheme::dark_default();
        let l = RecipeUiTheme::light_default();
        assert_ne!(d.panel_bg, l.panel_bg);
        assert_eq!(d.panel_bg.to_hex(), "#2E2E2E");
    }
}
