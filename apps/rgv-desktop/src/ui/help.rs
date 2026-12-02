//! The Help menu's windows: the user guide, as shipped with this build, and About.
//!
//! The guide is the repository's Markdown, read once into blocks (headings, paragraphs,
//! lists, code, tables) and drawn as a document: text flows to the window's width, emphasis
//! and code are set as such, and a list of the sections down the side jumps to each.
//!
//! Which window is open is kept in the egui context, so the menu (which has only the context)
//! can open one without any other state.

use std::sync::OnceLock;

use egui::text::{LayoutJob, TextFormat};

/// The user guide shipped with this build.
const USER_GUIDE: &str = include_str!("../../../../docs/USER_GUIDE.md");

/// The widest a line of the guide runs: wider, and the eye loses its place.
const TEXT_COLUMN_WIDTH: f32 = 640.0;
const CONTENTS_WIDTH: f32 = 210.0;
const BODY_SIZE: f32 = 14.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HelpWindow {
    UserGuide,
    About,
}

fn slot() -> egui::Id {
    egui::Id::new("rgv-help-window")
}

pub(crate) fn open(context: &egui::Context, window: HelpWindow) {
    context.data_mut(|data| data.insert_temp(slot(), window));
    context.request_repaint();
}

/// `RGV 0.1.5`, as About says it.
pub(crate) fn version_line() -> String {
    format!("RGV {}", env!("CARGO_PKG_VERSION"))
}

/// A run of text within a paragraph, and how it is set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Span {
    Plain(String),
    Strong(String),
    Code(String),
}

/// One block of the guide.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Block {
    /// A heading, with its level (1 for the title) and its place among the headings.
    Heading {
        level: usize,
        text: String,
        index: usize,
    },
    Paragraph(Vec<Span>),
    /// A list item: how deeply it is nested, its marker (`•` or `3.`), and its text.
    Item {
        depth: usize,
        marker: String,
        spans: Vec<Span>,
    },
    Code(String),
    /// A table: its column headings, and each row's cells.
    Table {
        headings: Vec<Vec<Span>>,
        rows: Vec<Vec<Vec<Span>>>,
    },
}

/// The spans of a line of Markdown: `**strong**`, `` `code` `` and `[text](target)`, of which
/// a link keeps its text. Characters the interface's font has no glyph for are replaced.
pub(crate) fn inline_spans(text: &str) -> Vec<Span> {
    let text = text.replace('\u{2192}', "›").replace('\u{a0}', " ");
    let mut spans = Vec::new();
    let mut plain = String::new();
    let mut rest = text.as_str();
    let flush = |plain: &mut String, spans: &mut Vec<Span>| {
        if !plain.is_empty() {
            spans.push(Span::Plain(std::mem::take(plain)));
        }
    };
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix('`')
            && let Some(end) = after.find('`')
        {
            flush(&mut plain, &mut spans);
            spans.push(Span::Code(after[..end].to_owned()));
            rest = &after[end + 1..];
        } else if let Some(after) = rest.strip_prefix("**")
            && let Some(end) = after.find("**")
        {
            flush(&mut plain, &mut spans);
            // Emphasis may hold code; it is set as the emphasis.
            spans.push(Span::Strong(after[..end].replace('`', "")));
            rest = &after[end + 2..];
        } else if let Some(after) = rest.strip_prefix('[')
            && let Some(close) = after.find("](")
            && let Some(end) = after[close + 2..].find(')')
        {
            plain.push_str(&after[..close].replace('`', ""));
            rest = &after[close + 2 + end + 1..];
        } else {
            let mut characters = rest.chars();
            if let Some(character) = characters.next() {
                plain.push(character);
            }
            rest = characters.as_str();
        }
    }
    flush(&mut plain, &mut spans);
    spans
}

/// The marker and text of a line that begins a list item, with its indentation.
fn list_item(line: &str) -> Option<(usize, String, &str)> {
    let trimmed = line.trim_start();
    let indent = line.len() - trimmed.len();
    if let Some(text) = trimmed
        .strip_prefix("- ")
        .or_else(|| trimmed.strip_prefix("* "))
    {
        return Some((indent, "•".to_owned(), text));
    }
    let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
    let text = trimmed.get(digits..)?.strip_prefix(". ")?;
    (digits > 0 && digits <= 3).then(|| (indent, format!("{}.", &trimmed[..digits]), text))
}

fn table_cells(line: &str) -> Vec<Vec<Span>> {
    line.trim()
        .trim_matches('|')
        .split('|')
        .map(|cell| inline_spans(cell.trim()))
        .collect()
}

/// Reads Markdown into the blocks the guide is drawn from. Lines of a paragraph or a list
/// item are joined, so the text flows to the window instead of to the source's line length.
pub(crate) fn parse_guide(markdown: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut headings = 0;
    // Text gathered for the paragraph or list item being read.
    let mut gathered = String::new();
    let mut item: Option<(usize, String)> = None;
    let mut lines = markdown.lines().peekable();
    let finish =
        |gathered: &mut String, item: &mut Option<(usize, String)>, blocks: &mut Vec<Block>| {
            let text = std::mem::take(gathered);
            let item = item.take();
            if text.trim().is_empty() {
                return;
            }
            let spans = inline_spans(text.trim());
            blocks.push(match item {
                Some((depth, marker)) => Block::Item {
                    depth,
                    marker,
                    spans,
                },
                None => Block::Paragraph(spans),
            });
        };
    while let Some(line) = lines.next() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            finish(&mut gathered, &mut item, &mut blocks);
            let mut code = Vec::new();
            for code_line in lines.by_ref() {
                if code_line.trim().starts_with("```") {
                    break;
                }
                code.push(code_line);
            }
            blocks.push(Block::Code(code.join("\n")));
        } else if trimmed.starts_with('#') {
            finish(&mut gathered, &mut item, &mut blocks);
            let level = trimmed.bytes().take_while(|byte| *byte == b'#').count();
            let text = trimmed[level..].trim().replace('`', "");
            blocks.push(Block::Heading {
                level,
                text,
                index: headings,
            });
            headings += 1;
        } else if trimmed.starts_with('|') {
            finish(&mut gathered, &mut item, &mut blocks);
            let headings = table_cells(trimmed);
            let mut rows = Vec::new();
            while let Some(next) = lines.peek().map(|next| next.trim()) {
                if !next.starts_with('|') {
                    break;
                }
                // The rule under the headings is not a row.
                if !next
                    .chars()
                    .all(|character| matches!(character, '|' | '-' | ':' | ' '))
                {
                    rows.push(table_cells(next));
                }
                lines.next();
            }
            blocks.push(Block::Table { headings, rows });
        } else if trimmed.is_empty() {
            finish(&mut gathered, &mut item, &mut blocks);
        } else if let Some((indent, marker, text)) = list_item(line) {
            finish(&mut gathered, &mut item, &mut blocks);
            item = Some((indent / 2, marker));
            gathered.push_str(text);
        } else {
            if !gathered.is_empty() {
                gathered.push(' ');
            }
            gathered.push_str(trimmed);
        }
    }
    finish(&mut gathered, &mut item, &mut blocks);
    blocks
}

fn guide() -> &'static [Block] {
    static GUIDE: OnceLock<Vec<Block>> = OnceLock::new();
    GUIDE.get_or_init(|| parse_guide(USER_GUIDE))
}

/// Spans as one piece of wrapped text.
fn spans_job(ui: &egui::Ui, spans: &[Span], size: f32, width: f32) -> LayoutJob {
    let visuals = ui.visuals();
    let mut job = LayoutJob::default();
    job.wrap.max_width = width;
    for span in spans {
        let (text, format) = match span {
            Span::Plain(text) => (
                text,
                TextFormat {
                    font_id: egui::FontId::proportional(size),
                    color: visuals.text_color(),
                    line_height: Some(size * 1.5),
                    ..TextFormat::default()
                },
            ),
            Span::Strong(text) => (
                text,
                TextFormat {
                    font_id: egui::FontId::proportional(size),
                    color: visuals.strong_text_color(),
                    line_height: Some(size * 1.5),
                    ..TextFormat::default()
                },
            ),
            Span::Code(text) => (
                text,
                TextFormat {
                    font_id: egui::FontId::monospace(size - 1.5),
                    color: visuals.strong_text_color(),
                    background: visuals.faint_bg_color,
                    line_height: Some(size * 1.5),
                    ..TextFormat::default()
                },
            ),
        };
        job.append(text, 0.0, format);
    }
    job
}

/// Shows text wrapped at the width its job was given, whatever room the layout around it
/// believes it has: a paragraph's line length is the column's, not the window's.
fn wrapped_text(ui: &mut egui::Ui, job: LayoutJob) -> egui::Response {
    let galley = ui.painter().layout_job(job);
    ui.label(galley)
}

fn heading_size(level: usize) -> f32 {
    match level {
        1 => 24.0,
        2 => 19.0,
        3 => 15.5,
        _ => BODY_SIZE,
    }
}

/// Draws one block, `width` wide. `jump_to` is the heading the contents list asked for.
fn show_block(ui: &mut egui::Ui, block: &Block, width: f32, jump_to: Option<usize>) {
    match block {
        Block::Heading { level, text, index } => {
            ui.add_space(match level {
                1 => 0.0,
                2 => 22.0,
                3 => 16.0,
                _ => 10.0,
            });
            if *level == 2 {
                ui.separator();
                ui.add_space(8.0);
            }
            let mut job = LayoutJob::single_section(
                text.clone(),
                TextFormat {
                    font_id: egui::FontId::proportional(heading_size(*level)),
                    color: ui.visuals().strong_text_color(),
                    ..TextFormat::default()
                },
            );
            job.wrap.max_width = width;
            let response = wrapped_text(ui, job);
            if jump_to == Some(*index) {
                response.scroll_to_me(Some(egui::Align::TOP));
            }
            ui.add_space(if *level <= 2 { 6.0 } else { 3.0 });
        }
        Block::Paragraph(spans) => {
            wrapped_text(ui, spans_job(ui, spans, BODY_SIZE, width));
            ui.add_space(8.0);
        }
        Block::Item {
            depth,
            marker,
            spans,
        } => {
            let indent = 6.0 + *depth as f32 * 18.0;
            ui.horizontal_top(|ui| {
                ui.add_space(indent);
                ui.add_sized(
                    [18.0, BODY_SIZE * 1.5],
                    egui::Label::new(egui::RichText::new(marker).size(BODY_SIZE).weak()),
                );
                wrapped_text(ui, spans_job(ui, spans, BODY_SIZE, width - indent - 30.0));
            });
            ui.add_space(3.0);
        }
        Block::Code(code) => {
            egui::Frame::new()
                .fill(ui.visuals().extreme_bg_color)
                .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
                .corner_radius(4.0)
                .inner_margin(egui::Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.set_width(width - 20.0);
                    let mut job = LayoutJob::single_section(
                        code.clone(),
                        TextFormat {
                            font_id: egui::FontId::monospace(BODY_SIZE - 1.5),
                            color: ui.visuals().text_color(),
                            ..TextFormat::default()
                        },
                    );
                    job.wrap.max_width = width - 20.0;
                    wrapped_text(ui, job);
                });
            ui.add_space(10.0);
        }
        // A table's cells are sentences: each row is set as a card, a cell to a line under
        // its column's heading, which reads better than narrow columns of wrapped text.
        Block::Table { headings, rows } => {
            for row in rows {
                egui::Frame::new()
                    .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
                    .corner_radius(4.0)
                    .inner_margin(egui::Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        ui.set_width(width - 20.0);
                        for (heading, cell) in headings.iter().zip(row) {
                            let mut spans = heading
                                .iter()
                                .map(|span| match span {
                                    Span::Plain(text) | Span::Strong(text) | Span::Code(text) => {
                                        Span::Strong(format!("{text}  "))
                                    }
                                })
                                .collect::<Vec<_>>();
                            spans.extend(cell.iter().cloned());
                            wrapped_text(ui, spans_job(ui, &spans, BODY_SIZE - 0.5, width - 24.0));
                        }
                    });
                ui.add_space(6.0);
            }
            ui.add_space(6.0);
        }
    }
}

/// One line of the contents list. Returns whether it was clicked.
fn contents_entry(ui: &mut egui::Ui, level: usize, text: &str) -> bool {
    let label = if level == 2 {
        egui::RichText::new(text).size(13.0).strong()
    } else {
        egui::RichText::new(text).size(12.5)
    };
    ui.horizontal(|ui| {
        ui.add_space(if level == 2 { 0.0 } else { 10.0 });
        ui.add(
            egui::Label::new(label)
                .truncate()
                .sense(egui::Sense::click()),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
    })
    .inner
}

fn show_user_guide(ui: &mut egui::Ui) {
    let jump_slot = egui::Id::new("rgv-help-guide-jump");
    let jump_to = ui
        .ctx()
        .data_mut(|data| data.remove_temp::<usize>(jump_slot));
    let blocks = guide();
    // Two columns in rectangles of their own: the sections down the side, the text beside
    // them. The window's size is the user's; the columns take what it gives.
    let area = ui.available_rect_before_wrap();
    let area = egui::Rect::from_min_size(
        area.min,
        egui::vec2(
            area.width().min(CONTENTS_WIDTH + TEXT_COLUMN_WIDTH + 80.0),
            area.height(),
        ),
    );
    ui.allocate_rect(area, egui::Sense::hover());
    let (contents, text) = area.split_left_right_at_x(area.left() + CONTENTS_WIDTH);
    ui.painter().vline(
        contents.right(),
        contents.y_range(),
        ui.visuals().widgets.noninteractive.bg_stroke,
    );
    let mut side = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(contents.shrink2(egui::vec2(8.0, 0.0)))
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    side.add_space(6.0);
    side.label(egui::RichText::new("Contents").small().weak());
    side.add_space(4.0);
    egui::ScrollArea::vertical()
        .id_salt("rgv-help-contents")
        .auto_shrink(false)
        .show(&mut side, |ui| {
            for block in blocks {
                let Block::Heading { level, text, index } = block else {
                    continue;
                };
                if (2..=3).contains(level) && contents_entry(ui, *level, text) {
                    ui.ctx()
                        .data_mut(|data| data.insert_temp(jump_slot, *index));
                    ui.ctx().request_repaint();
                }
            }
        });
    let mut page = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(text)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    egui::ScrollArea::vertical()
        .id_salt("rgv-help-guide")
        .auto_shrink(false)
        .show(&mut page, |ui| {
            let width = (ui.available_width() - 48.0).clamp(240.0, TEXT_COLUMN_WIDTH);
            egui::Frame::new()
                .inner_margin(egui::Margin {
                    left: 24,
                    right: 16,
                    top: 10,
                    bottom: 28,
                })
                .show(ui, |ui| {
                    ui.set_width(width);
                    for block in blocks {
                        show_block(ui, block, width, jump_to);
                    }
                });
        });
}

/// Shows the Help window that is open, if one is.
pub(crate) fn show(context: &egui::Context) {
    let Some(window) = context.data(|data| data.get_temp::<HelpWindow>(slot())) else {
        return;
    };
    let mut open = true;
    match window {
        HelpWindow::UserGuide => {
            // As wide as the two columns need, and never larger than the application.
            let screen = context.content_rect().size();
            let width = (CONTENTS_WIDTH + TEXT_COLUMN_WIDTH + 80.0).min(screen.x - 40.0);
            let height = 640.0_f32.min(screen.y - 80.0);
            egui::Window::new("RGV user guide")
                .id(egui::Id::new("rgv-user-guide-window"))
                .open(&mut open)
                .collapsible(false)
                .default_size([width, height])
                .max_size([width, screen.y - 60.0])
                .min_size([560.0_f32.min(width), 320.0_f32.min(height)])
                .show(context, show_user_guide);
        }
        HelpWindow::About => {
            egui::Window::new("About RGV")
                .open(&mut open)
                .resizable(false)
                .collapsible(false)
                .show(context, |ui| {
                    ui.heading(version_line());
                    ui.label("Rust Genome Viewer");
                    ui.add_space(6.0);
                    ui.label(format!(
                        "Built for {} {}",
                        std::env::consts::OS,
                        std::env::consts::ARCH
                    ));
                    ui.weak("The user guide in the Help menu is the one shipped with this build.");
                });
        }
    }
    if !open {
        context.data_mut(|data| data.remove::<HelpWindow>(slot()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn about_names_the_version_and_the_guide_is_shipped() {
        assert!(version_line().starts_with("RGV "));
        assert!(version_line().len() > 4);
        assert!(USER_GUIDE.lines().count() > 10);
    }

    #[test]
    fn markdown_marks_become_spans_and_never_reach_the_reader() {
        assert_eq!(
            inline_spans(
                "Open **Genomes \u{2192} Hosted** with `--genome hg38`, see [the notes](MCP.md)."
            ),
            vec![
                Span::Plain("Open ".to_owned()),
                Span::Strong("Genomes › Hosted".to_owned()),
                Span::Plain(" with ".to_owned()),
                Span::Code("--genome hg38".to_owned()),
                Span::Plain(", see the notes.".to_owned()),
            ]
        );
        // A lone mark is text.
        assert_eq!(
            inline_spans("2 * 3 and a ` alone"),
            vec![Span::Plain("2 * 3 and a ` alone".to_owned())]
        );
    }

    #[test]
    fn the_source_s_line_breaks_do_not_break_the_text() {
        let blocks = parse_guide(
            "# Title\n\nOne sentence\nover two lines.\n\n- first item\n  carried on\n- second\n\n\
             1. numbered\n\n```sh\nrgv a.bam\n```\n\n| What | Do |\n|---|---|\n| `x` | y |\n",
        );
        assert_eq!(
            blocks,
            vec![
                Block::Heading {
                    level: 1,
                    text: "Title".to_owned(),
                    index: 0
                },
                Block::Paragraph(vec![Span::Plain("One sentence over two lines.".to_owned())]),
                Block::Item {
                    depth: 0,
                    marker: "•".to_owned(),
                    spans: vec![Span::Plain("first item carried on".to_owned())]
                },
                Block::Item {
                    depth: 0,
                    marker: "•".to_owned(),
                    spans: vec![Span::Plain("second".to_owned())]
                },
                Block::Item {
                    depth: 0,
                    marker: "1.".to_owned(),
                    spans: vec![Span::Plain("numbered".to_owned())]
                },
                Block::Code("rgv a.bam".to_owned()),
                Block::Table {
                    headings: vec![
                        vec![Span::Plain("What".to_owned())],
                        vec![Span::Plain("Do".to_owned())]
                    ],
                    rows: vec![vec![
                        vec![Span::Code("x".to_owned())],
                        vec![Span::Plain("y".to_owned())]
                    ]]
                },
            ]
        );
    }

    #[test]
    fn the_shipped_guide_reads_into_blocks_without_stray_marks() {
        let blocks = guide();
        assert!(blocks.len() > 100);
        for block in blocks {
            let spans: Vec<&Span> = match block {
                Block::Paragraph(spans) | Block::Item { spans, .. } => spans.iter().collect(),
                _ => continue,
            };
            for span in spans {
                if let Span::Plain(text) | Span::Strong(text) = span {
                    assert!(!text.contains("**"), "{text}");
                    assert!(!text.contains('\u{2192}'), "{text}");
                }
            }
        }
    }
}
