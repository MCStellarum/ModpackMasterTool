#![allow(rustdoc::invalid_rust_codeblocks)]
#![allow(dead_code)]
//! Text Editor Widget for [egui](https://github.com/emilk/egui) with numbered lines and simple syntax highlighting based on keywords sets.
//!
//! ## Usage with egui
//!
//! ```rust
//! use egui_code_editor::{CodeEditor, ColorTheme, Syntax};
//!
//! CodeEditor::default()
//!   .id_source("code editor")
//!   .with_rows(12)
//!   .with_fontsize(14.0)
//!   .with_theme(ColorTheme::GRUVBOX)
//!   .with_syntax(Syntax::rust())
//!   .with_numlines(true)
//!   .show(ui, &mut self.code);
//! ```
//!
//! ## Usage as lexer without egui
//!
//! **Cargo.toml**
//!
//! ```toml
//! [dependencies]
//! egui_code_editor = { version = "0.2" , default-features = false }
//! colorful = "0.2.2"
//! ```
//!
//! **main.rs**
//!
//! ```rust
//! use colorful::{Color, Colorful};
//! use egui_code_editor::{Syntax, Token, TokenType};
//!
//! fn color(token: TokenType) -> Color {
//!     match token {
//!         TokenType::Comment(_) => Color::Grey37,
//!         TokenType::Function => Color::Yellow3b,
//!         TokenType::Keyword => Color::IndianRed1c,
//!         TokenType::Literal => Color::NavajoWhite1,
//!         TokenType::Numeric(_) => Color::MediumPurple,
//!         TokenType::Punctuation(_) => Color::Orange3,
//!         TokenType::Special => Color::Cyan,
//!         TokenType::Str(_) => Color::Green,
//!         TokenType::Type => Color::GreenYellow,
//!         TokenType::Whitespace(_) => Color::White,
//!         TokenType::Unknown => Color::Pink1,
//!     }
//! }
//!
//! fn main() {
//!     let text = r#"// Code Editor
//! CodeEditor::default()
//!     .id_source("code editor")
//!     .with_rows(12)
//!     .with_fontsize(14.0)
//!     .with_theme(self.theme)
//!     .with_syntax(self.syntax.to_owned())
//!     .with_numlines(true)
//!     .vscroll(true)
//!     .show(ui, &mut self.code);
//!     "#;
//!
//!     let syntax = Syntax::rust();
//!     for token in Token::default().tokens(&syntax, text) {
//!         print!("{}", token.buffer().color(color(token.ty())));
//!     }
//! }
//! ```

pub mod highlighting;
pub mod syntax;
pub mod themes;

use egui::text::LayoutJob;
use egui::widgets::text_edit::TextEditOutput;
use highlighting::highlight;
pub use highlighting::Token;
use std::hash::{Hash, Hasher};
pub use syntax::{Syntax, TokenType};
pub use themes::ColorTheme;
pub use themes::DEFAULT_THEMES;

pub trait Editor: Hash {
    fn append(&self, job: &mut LayoutJob, token: &Token);
    fn syntax(&self) -> &Syntax;
}

#[derive(Clone, Debug, PartialEq)]
/// CodeEditor struct which stores settings for highlighting.
pub struct CodeEditor {
    id: String,
    theme: ColorTheme,
    syntax: Syntax,
    numlines: bool,
    numlines_shift: isize,
    numlines_only_natural: bool,
    fontsize: f32,
    rows: usize,
    vscroll: bool,
    stick_to_bottom: bool,
    desired_width: f32,
    desired_height: f32,
    zebra_stripes: bool,
    error_lines: std::collections::BTreeSet<usize>,
}

impl Hash for CodeEditor {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.theme.hash(state);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        (self.fontsize as u32).hash(state);
        self.syntax.hash(state);
    }
}

impl Default for CodeEditor {
    fn default() -> CodeEditor {
        CodeEditor {
            id: String::from("Code Editor"),
            theme: ColorTheme::GRUVBOX,
            syntax: Syntax::rust(),
            numlines: true,
            numlines_shift: 0,
            numlines_only_natural: false,
            fontsize: 10.0,
            rows: 10,
            vscroll: true,
            stick_to_bottom: false,
            desired_width: f32::INFINITY,
            desired_height: 0.0,
            zebra_stripes: false,
            error_lines: std::collections::BTreeSet::new(),
        }
    }
}

impl CodeEditor {
    pub fn id_source(self, id_source: impl Into<String>) -> Self {
        CodeEditor {
            id: id_source.into(),
            ..self
        }
    }

    /// Minimum number of rows to show.
    ///
    /// **Default: 10**
    pub fn with_rows(self, rows: usize) -> Self {
        CodeEditor { rows, ..self }
    }

    /// Use custom Color Theme
    ///
    /// **Default: Gruvbox**
    pub fn with_theme(self, theme: ColorTheme) -> Self {
        CodeEditor { theme, ..self }
    }

    /// Use custom font size
    ///
    /// **Default: 10.0**
    pub fn with_fontsize(self, fontsize: f32) -> Self {
        CodeEditor { fontsize, ..self }
    }

        /// Use UI font size
    pub fn with_ui_fontsize(self, ui: &mut egui::Ui) -> Self {
        CodeEditor {
            fontsize: egui::TextStyle::Monospace.resolve(ui.style()).size,
            ..self
        }
    }

    /// Show or hide lines numbering
    ///
    /// **Default: true**
    pub fn with_numlines(self, numlines: bool) -> Self {
        CodeEditor { numlines, ..self }
    }

    /// Shift lines numbering by this value
    ///
    /// **Default: 0**
    pub fn with_numlines_shift(self, numlines_shift: isize) -> Self {
        CodeEditor {
            numlines_shift,
            ..self
        }
    }

    /// Show lines numbering only above zero, useful for enabling numbering since nth row
    ///
    /// **Default: false**
    pub fn with_numlines_only_natural(self, numlines_only_natural: bool) -> Self {
        CodeEditor {
            numlines_only_natural,
            ..self
        }
    }

    pub fn zebra_stripes(self, enabled: bool) -> Self {
        CodeEditor {
            zebra_stripes: enabled,
            ..self
        }
    }

    pub fn error_lines(self, lines: impl IntoIterator<Item = usize>) -> Self {
        CodeEditor {
            error_lines: lines.into_iter().collect(),
            ..self
        }
    }

    /// Use custom syntax for highlighting
    ///
    /// **Default: Rust**
    pub fn with_syntax(self, syntax: Syntax) -> Self {
        CodeEditor { syntax, ..self }
    }

    /// Turn on/off scrolling on the vertical axis.
    ///
    /// **Default: true**
    pub fn vscroll(self, vscroll: bool) -> Self {
        CodeEditor { vscroll, ..self }
    }
    /// Should the containing area shrink if the content is small?
    ///
    /// **Default: false**
    pub fn auto_shrink(self, shrink: bool) -> Self {
        CodeEditor {
            desired_width: if shrink { 0.0 } else { self.desired_width },
            ..self
        }
    }

    /// Sets the desired width of the code editor
    ///
    /// **Default: `f32::INFINITY`**
    pub fn desired_width(self, width: f32) -> Self {
        CodeEditor {
            desired_width: width,
            ..self
        }
    }

    /// Sets the desired height of the code editor (min height)
    ///
    /// **Default: 0.0 (no minimum)**
    pub fn desired_height(self, height: f32) -> Self {
        CodeEditor {
            desired_height: height,
            ..self
        }
    }

    /// Stick to bottom
    /// The scroll handle will stick to the bottom position even while the content size
    /// changes dynamically. This can be useful to simulate terminal UIs or log/info scrollers.
    /// The scroll handle remains stuck until user manually changes position. Once "unstuck"
    /// it will remain focused on whatever content viewport the user left it on. If the scroll
    /// handle is dragged to the bottom it will again become stuck and remain there until manually
    /// pulled from the end position.
    ///
    /// **Default: false**
    pub fn stick_to_bottom(self, stick_to_bottom: bool) -> Self {
        CodeEditor {
            stick_to_bottom,
            ..self
        }
    }

        pub fn format(&self, ty: TokenType) -> egui::text::TextFormat {
        let font_id = egui::FontId::monospace(self.fontsize);
        let color = self.theme.type_color(ty);
        egui::text::TextFormat::simple(font_id, color)
    }

        fn numlines_show(&self, ui: &mut egui::Ui, text: &str) {
        let total = if text.ends_with('\n') || text.is_empty() {
            text.lines().count() + 1
        } else {
            text.lines().count()
        }
        .max(self.rows) as isize;
        let max_indent = total
            .to_string()
            .len()
            .max(!self.numlines_only_natural as usize * self.numlines_shift.to_string().len());
        let mut counter = (1..=total)
            .map(|i| {
                let num = i + self.numlines_shift;
                if num <= 0 && self.numlines_only_natural {
                    String::new()
                } else {
                    let label = num.to_string();
                    format!(
                        "{}{label}",
                        " ".repeat(max_indent.saturating_sub(label.len()))
                    )
                }
            })
            .collect::<Vec<String>>()
            .join("\n");

        #[allow(clippy::cast_precision_loss)]
        let width = max_indent as f32
            * self.fontsize
            * 0.5
            * !(total + self.numlines_shift <= 0 && self.numlines_only_natural) as u8 as f32;

        let mut layouter = |ui: &egui::Ui, string: &str, _wrap_width: f32| {
            let layout_job = egui::text::LayoutJob::single_section(
                string.to_string(),
                egui::TextFormat::simple(
                    egui::FontId::monospace(self.fontsize),
                    self.theme.type_color(TokenType::Comment(true)),
                ),
            );
            ui.fonts(|f| f.layout_job(layout_job))
        };

        let mut line_edit = egui::TextEdit::multiline(&mut counter)
            .id_source(format!("{}_numlines", self.id))
            .font(egui::TextStyle::Monospace)
            .interactive(false)
            .frame(false)
            .desired_rows(self.rows.max(total as usize))
            .desired_width(width)
            .layouter(&mut layouter);
        if self.desired_height > 0.0 {
            line_edit = line_edit.min_size(egui::vec2(width, self.desired_height));
        }
        ui.add(line_edit);
    }

        /// Show Code Editor
    pub fn show(&mut self, ui: &mut egui::Ui, text: &mut dyn egui::TextBuffer) -> TextEditOutput {
        let mut text_edit_output: Option<TextEditOutput> = None;
        let mut code_editor = |ui: &mut egui::Ui| {
            ui.horizontal_top(|h| {
                self.theme.modify_style(h, self.fontsize);

                // Shared vertical scroll for gutter + code so they stay aligned.
                egui::ScrollArea::vertical()
                    .id_salt(format!("{}_inner_scroll_v", self.id))
                    .auto_shrink([false, false])
                    .max_height(if self.desired_height > 0.0 { self.desired_height } else { f32::INFINITY })
                    .show(h, |ui| {
                        ui.horizontal_top(|ui| {
                            let total_lines = if text.as_str().ends_with('\n') || text.as_str().is_empty() {
                                text.as_str().lines().count() + 1
                            } else {
                                text.as_str().lines().count()
                            }
                            .max(1);

                            if self.numlines {
                                let max_indent = (total_lines as isize + self.numlines_shift)
                                    .abs()
                                    .to_string()
                                    .len()
                                    .max(total_lines.to_string().len())
                                    .max(!self.numlines_only_natural as usize * self.numlines_shift.to_string().len());
                                let mut counter = (1..=total_lines as isize)
                                    .map(|i| {
                                        let num = i + self.numlines_shift;
                                        if num <= 0 && self.numlines_only_natural {
                                            String::new()
                                        } else {
                                            let label = num.to_string();
                                            // Center within gutter width
                                            let width_chars = max_indent.max(2);
                                            let pad_total = width_chars.saturating_sub(label.len());
                                            let pad_left = (pad_total + 1) / 2;
                                            let pad_right = pad_total.saturating_sub(pad_left);
                                            format!("{}{}{}", " ".repeat(pad_left), label, " ".repeat(pad_right))
                                        }
                                    })
                                    .collect::<Vec<String>>()
                                    .join("\n");

                                let mut line_layouter = |ui: &egui::Ui, string: &str, _wrap_width: f32| {
                                    let layout_job = egui::text::LayoutJob::single_section(
                                        string.to_string(),
                                        egui::TextFormat::simple(
                                            egui::FontId::monospace(self.fontsize),
                                            self.theme.type_color(TokenType::Comment(true)),
                                        ),
                                    );
                                    ui.fonts(|f| f.layout_job(layout_job))
                                };

                                #[allow(clippy::cast_precision_loss)]
                                let line_width = (max_indent as f32 * self.fontsize * 0.62 + 12.0).max(28.0);
                                let mut line_edit = egui::TextEdit::multiline(&mut counter)
                                    .id_source(format!("{}_numlines", self.id))
                                    .font(egui::TextStyle::Monospace)
                                    .interactive(false)
                                    .frame(false)
                                    .desired_rows(total_lines.max(self.rows))
                                    .desired_width(line_width)
                                    .layouter(&mut line_layouter);
                                if self.desired_height > 0.0 {
                                    line_edit = line_edit.min_size(egui::vec2(line_width, self.desired_height));
                                }
                                ui.add(line_edit);
                            }

                            // Horizontal scroll only for code (vertical is shared above).
                            egui::ScrollArea::horizontal()
                                .id_salt(format!("{}_inner_scroll_h", self.id))
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    let mut layouter = |ui: &egui::Ui, string: &str, _wrap_width: f32| {
                                        let layout_job = highlight(ui.ctx(), self, string);
                                        ui.fonts(|f| f.layout_job(layout_job))
                                    };
                                    let mut editor = egui::TextEdit::multiline(text)
                                        .id_source(&self.id)
                                        .lock_focus(true)
                                        .desired_rows(self.rows.max(total_lines))
                                        .frame(true)
                                        .desired_width(self.desired_width)
                                        .layouter(&mut layouter);
                                    if self.desired_height > 0.0 {
                                        editor = editor.min_size(egui::vec2(0.0, self.desired_height));
                                    }
                                    let output = editor.show(ui);
                                    let galley_pos = output.galley_pos;
                                    let galley = &output.galley;
                                    if self.zebra_stripes || !self.error_lines.is_empty() {
                                        let painter = ui.painter();
                                        let stripe_color = egui::Color32::from_rgba_unmultiplied(255, 255, 255, 4);
                                        let err_color = egui::Color32::from_rgba_unmultiplied(255, 80, 80, 28);
                                        let mut line_no = 0usize;
                                        for (row_idx, row) in galley.rows.iter().enumerate() {
                                            let draw_line = row_idx == 0 || galley.rows.get(row_idx.saturating_sub(1)).map(|r| r.ends_with_newline).unwrap_or(false);
                                            if draw_line {
                                                let one_based = line_no + 1;
                                                let y = galley_pos.y + row.rect.min.y;
                                                let h = row.rect.height().max(self.fontsize + 4.0);
                                                let rect = egui::Rect::from_min_max(
                                                    egui::pos2(output.response.rect.min.x, y),
                                                    egui::pos2(output.response.rect.max.x, y + h),
                                                );
                                                if self.zebra_stripes && line_no % 2 == 1 && !self.error_lines.contains(&one_based) {
                                                    painter.rect_filled(rect, 0.0, stripe_color);
                                                }
                                                if self.error_lines.contains(&one_based) {
                                                    painter.rect_filled(rect, 0.0, err_color);
                                                    painter.rect_stroke(rect, 0.0, egui::Stroke::new(1.0, egui::Color32::from_rgba_unmultiplied(255, 90, 90, 90)), egui::StrokeKind::Inside);
                                                }
                                                line_no += 1;
                                            }
                                        }
                                    }
                                    text_edit_output = Some(output);
                                });
                        });
                    });
            });
        };
        if self.vscroll {
            // Vertical scrolling is handled by the shared inner ScrollArea so gutter+code stay in sync.
            code_editor(ui);
        } else {
            code_editor(ui);
        }

        text_edit_output.expect("TextEditOutput should exist at this point")
    }
}

impl Editor for CodeEditor {
    fn append(&self, job: &mut LayoutJob, token: &Token) {
        job.append(token.buffer(), 0.0, self.format(token.ty()));
    }

    fn syntax(&self) -> &Syntax {
        &self.syntax
    }
}
