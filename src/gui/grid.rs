//! Grids of equal tiles in sections with headings, and the jump index beside them.
//!
//! Rows are placed by position rather than drawn one after another, so a grid of
//! tens of thousands of albums only lays out what is on screen, headings included.

use std::sync::Arc;

use eframe::egui::{
    self, Align2, CornerRadius, CursorIcon, Id, Rect, Sense, Stroke, Ui, pos2, vec2,
};

use super::theme::{self, Size, strong};

/// How large album covers and artist pictures are drawn. Columns fill the width.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum CoverSize {
    Small,
    #[default]
    Medium,
    Large,
}

impl CoverSize {
    pub const ALL: [Self; 3] = [Self::Small, Self::Medium, Self::Large];

    /// The narrowest an album cover may get before a column goes.
    pub fn min_width(self) -> f32 {
        match self {
            Self::Small => 104.0,
            Self::Medium => 132.0,
            Self::Large => 176.0,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Small => "S",
            Self::Medium => "M",
            Self::Large => "L",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Small => "Small covers",
            Self::Medium => "Medium covers",
            Self::Large => "Large covers",
        }
    }
}

/// What puts an item under a heading.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SectionKey {
    /// A release year; 0 when it is unknown.
    Year(u32),
    /// The decade a year falls in, like 1970.
    Decade(u32),
    /// The first letter of the sort name, or `#` for anything else.
    Letter(char),
    /// A named section without a jump index entry.
    Named(&'static str),
}

impl SectionKey {
    /// The section for a sort name: its first letter, or `#`.
    pub fn letter(sort_name: &str) -> Self {
        match sort_name.chars().next() {
            Some(c) if c.is_ascii_alphabetic() => Self::Letter(c.to_ascii_uppercase()),
            _ => Self::Letter('#'),
        }
    }

    pub fn heading(self) -> String {
        match self {
            Self::Year(0) | Self::Decade(0) => "Unknown year".to_owned(),
            Self::Year(year) => year.to_string(),
            Self::Decade(decade) => format!("{decade}s"),
            Self::Letter(letter) => letter.to_string(),
            Self::Named(title) => title.to_owned(),
        }
    }

    /// The short jump index label and its full name, when applicable.
    fn jump(self) -> Option<(String, String)> {
        Some(match self {
            Self::Year(0) | Self::Decade(0) => ("?".to_owned(), "Unknown year".to_owned()),
            Self::Year(year) | Self::Decade(year) => {
                let decade = year / 10 * 10;
                (format!("’{:02}", decade % 100), format!("{decade}s"))
            }
            Self::Letter(letter) => (letter.to_string(), letter.to_string()),
            Self::Named(_) => return None,
        })
    }
}

#[derive(Clone, Copy)]
pub struct Metrics {
    pub columns: usize,
    pub tile: f32,
    pub gap: f32,
    /// A tile row without the gap below it.
    pub row_height: f32,
}

impl Metrics {
    /// Fills `width` with columns at least `min_tile` wide, up to `max_tile`.
    pub fn fill(width: f32, min_tile: f32, max_tile: f32, gap: f32, text: f32) -> Self {
        let columns = (((width + gap) / (min_tile + gap)).floor() as usize).max(1);
        let tile = ((width - gap * (columns as f32 - 1.0)) / columns as f32).clamp(1.0, max_tile);
        Self {
            columns,
            tile,
            gap,
            row_height: tile + text,
        }
    }
}

const HEADING: f32 = 54.0;

#[derive(Clone, Debug, PartialEq)]
enum Row {
    Heading(String),
    Tiles { start: usize, len: usize },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Jump {
    pub label: String,
    pub tip: String,
    /// Where its first heading starts.
    pub top: f32,
}

/// Where every row of a grid goes.
#[derive(Clone, Debug)]
pub struct Layout {
    rows: Vec<Row>,
    /// The top of each row, plus the total height at the end.
    tops: Vec<f32>,
    pub jumps: Vec<Jump>,
    signature: Signature,
}

/// What a layout was built from, to tell when it is out of date.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Signature {
    pub items: usize,
    pub first: usize,
    pub last: usize,
    pub source: usize,
    pub kind: u8,
    pub columns: usize,
    pub row_height: f32,
}

impl Layout {
    /// Lays out `count` items. `key` gives each item's section; `None` for all
    /// of them draws one grid without headings.
    pub fn build(
        count: usize,
        metrics: Metrics,
        signature: Signature,
        mut key: impl FnMut(usize) -> Option<SectionKey>,
    ) -> Self {
        let mut sections: Vec<(Option<SectionKey>, usize, usize)> = Vec::new();
        for item in 0..count {
            let section = key(item);
            match sections.last_mut() {
                Some((last, _, end)) if *last == section => *end = item + 1,
                _ => sections.push((section, item, item + 1)),
            }
        }
        let columns = metrics.columns.max(1);
        let mut rows = Vec::new();
        let mut tops = Vec::new();
        let mut jumps: Vec<Jump> = Vec::new();
        let mut y = 0.0;
        for (section, start, end) in sections {
            if let Some(section) = section {
                if let Some((label, tip)) = section.jump()
                    && jumps.last().is_none_or(|jump| jump.label != label)
                {
                    jumps.push(Jump { label, tip, top: y });
                }
                rows.push(Row::Heading(section.heading()));
                tops.push(y);
                y += HEADING;
            }
            let mut at = start;
            while at < end {
                let len = columns.min(end - at);
                rows.push(Row::Tiles { start: at, len });
                tops.push(y);
                y += metrics.row_height + metrics.gap;
                at += len;
            }
        }
        tops.push(y);
        Self {
            rows,
            tops,
            jumps,
            signature,
        }
    }

    pub fn height(&self) -> f32 {
        *self.tops.last().unwrap_or(&0.0)
    }

    /// The rows that touch the band from `top` to `bottom`.
    fn visible(&self, top: f32, bottom: f32) -> std::ops::Range<usize> {
        let first = self.tops[1..].partition_point(|&end| end <= top);
        let last = self.tops[..self.rows.len()].partition_point(|&start| start < bottom);
        first..last.max(first)
    }

    /// The jump entry whose part of the grid is at the top of the view.
    pub fn active_jump(&self, offset: f32) -> Option<usize> {
        self.jumps
            .iter()
            .rposition(|jump| jump.top <= offset + HEADING / 2.0)
    }
}

/// Returns the cached layout for `signature`, building it when needed.
pub fn layout(
    ui: &Ui,
    id: Id,
    signature: Signature,
    build: impl FnOnce() -> Layout,
) -> Arc<Layout> {
    if let Some(layout) = ui.data(|data| data.get_temp::<Arc<Layout>>(id))
        && layout.signature == signature
    {
        return layout;
    }
    let layout = Arc::new(build());
    ui.data_mut(|data| data.insert_temp(id, layout.clone()));
    layout
}

/// Draws the grid. `tile` paints item `index` into its rect. Returns the scroll offset.
pub fn show(
    ui: &mut Ui,
    scroll_id: &str,
    reset: bool,
    jump_to: Option<f32>,
    layout: &Layout,
    metrics: Metrics,
    mut tile: impl FnMut(&mut Ui, Rect, usize),
) -> f32 {
    let colors = theme::colors(ui.ctx());
    let mut scroll = egui::ScrollArea::vertical()
        .id_salt(scroll_id)
        .auto_shrink([false, false]);
    // A new order starts at the top; setting the offset outright also stops
    // any scrolling still under way.
    if let Some(top) = jump_to.or(reset.then_some(0.0)) {
        scroll = scroll.vertical_scroll_offset(top);
    }
    let output = scroll.show_viewport(ui, |ui, viewport| {
        let height = layout.height() + 12.0;
        ui.set_height(height);
        let width = ui.available_width();
        let origin = ui.min_rect().min;
        for index in layout.visible(viewport.min.y, viewport.max.y) {
            let top = origin.y + layout.tops[index];
            match &layout.rows[index] {
                Row::Heading(text) => {
                    let rect = Rect::from_min_size(pos2(origin.x, top), vec2(width, HEADING));
                    let galley = ui.painter().layout_no_wrap(
                        text.clone(),
                        strong(Size::HEADING),
                        colors.text,
                    );
                    let y = rect.top() + 14.0;
                    let right = rect.left() + galley.size().x;
                    let line = y + galley.size().y / 2.0;
                    ui.painter()
                        .galley(pos2(rect.left(), y), galley, colors.text);
                    if right + 16.0 < rect.right() {
                        ui.painter().hline(
                            (right + 16.0)..=rect.right(),
                            line,
                            Stroke::new(1.0, colors.line),
                        );
                    }
                }
                Row::Tiles { start, len } => {
                    for column in 0..*len {
                        let x = origin.x + column as f32 * (metrics.tile + metrics.gap);
                        let rect = Rect::from_min_size(
                            pos2(x, top),
                            vec2(metrics.tile, metrics.row_height),
                        );
                        tile(ui, rect, start + column);
                    }
                }
            }
        }
        // Keep the whole height claimed, so the scroll area knows its size.
        ui.allocate_rect(
            Rect::from_min_size(origin, vec2(width, height)),
            Sense::hover(),
        );
    });
    output.state.clamped_offset().y
}

/// The room the jump index takes beside a grid.
pub const JUMP: f32 = 34.0;

/// A grid with headings and, when there are enough sections, a jump index on
/// its right. Takes the rest of `ui`. `metrics` should leave `JUMP` free when
/// its sections have jump entries.
pub fn sectioned(
    ui: &mut Ui,
    salt: &str,
    reset: bool,
    metrics: Metrics,
    signature: Signature,
    key: impl FnMut(usize) -> Option<SectionKey>,
    tile: impl FnMut(&mut Ui, Rect, usize),
) {
    let full = ui.available_rect_before_wrap();
    let id = ui.scope_id().with((salt, "layout"));
    let layout = layout(ui, id, signature, || {
        Layout::build(signature.items, metrics, signature, key)
    });
    let jump_id = id.with("jump");
    let jump_to = ui.data_mut(|data| data.remove_temp::<f32>(jump_id));
    let jumps = layout.jumps.len() > 1;
    let grid_rect = Rect::from_min_max(
        full.min,
        pos2(full.right() - if jumps { JUMP } else { 0.0 }, full.bottom()),
    );
    let offset = ui
        // A fixed id keeps the scroll position with this grid from frame to frame.
        .scope_builder(
            egui::UiBuilder::new()
                .id_salt((salt, "area"))
                .max_rect(grid_rect),
            |ui| show(ui, salt, reset, jump_to, &layout, metrics, tile),
        )
        .inner;
    if jumps {
        let index = Rect::from_min_max(pos2(grid_rect.right() + 4.0, full.top()), full.max);
        if let Some(top) = jump_index(ui, index, &layout, offset) {
            ui.data_mut(|data| data.insert_temp(jump_id, top));
            ui.ctx().request_repaint();
        }
    }
    ui.allocate_rect(full, Sense::hover());
}

/// The column of decades or letters beside a grid. Returns where to jump.
pub fn jump_index(ui: &mut Ui, rect: Rect, layout: &Layout, offset: f32) -> Option<f32> {
    let colors = theme::colors(ui.ctx());
    let count = layout.jumps.len();
    if count < 2 {
        return None;
    }
    let step = (rect.height() / count as f32).min(22.0);
    let top = rect.center().y - step * count as f32 / 2.0;
    let active = layout.active_jump(offset);
    let font = strong(Size::MICRO);
    let mut target = None;
    for (index, jump) in layout.jumps.iter().enumerate() {
        let cell = Rect::from_min_size(
            pos2(rect.left(), top + index as f32 * step),
            vec2(rect.width(), step),
        );
        let response = ui.interact(cell, ui.scope_id().with(("jump", index)), Sense::click());
        let enabled = ui.is_enabled();
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, enabled, format!("Jump to {}", jump.tip))
        });
        let current = active == Some(index);
        if current || response.hovered() {
            let fill = if current {
                colors.surface_hi
            } else {
                colors.surface
            };
            ui.painter()
                .rect_filled(cell.shrink2(vec2(2.0, 1.0)), CornerRadius::same(6), fill);
        }
        let color = if current {
            colors.accent_text
        } else {
            colors.muted
        };
        ui.painter().text(
            cell.center(),
            Align2::CENTER_CENTER,
            &jump.label,
            font.clone(),
            color,
        );
        theme::focus_ring_inside(ui, &response, cell, CornerRadius::same(6));
        if response
            .on_hover_text(&jump.tip)
            .on_hover_cursor(CursorIcon::PointingHand)
            .clicked()
        {
            target = Some(jump.top);
        }
    }
    target
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signature() -> Signature {
        Signature {
            items: 0,
            first: 0,
            last: 0,
            source: 0,
            kind: 0,
            columns: 0,
            row_height: 0.0,
        }
    }

    fn metrics() -> Metrics {
        Metrics {
            columns: 3,
            tile: 100.0,
            gap: 10.0,
            row_height: 140.0,
        }
    }

    #[test]
    fn sections_start_new_rows_and_jumps_merge_by_decade() {
        let years = [1938, 1948, 1948, 1949, 1949, 1949, 1949, 1971];
        let layout = Layout::build(years.len(), metrics(), signature(), |i| {
            Some(SectionKey::Year(years[i]))
        });
        let headings: Vec<_> = layout
            .rows
            .iter()
            .filter_map(|row| match row {
                Row::Heading(text) => Some(text.as_str()),
                Row::Tiles { .. } => None,
            })
            .collect();
        assert_eq!(headings, ["1938", "1948", "1949", "1971"]);
        // 1949 has four albums, so it takes two rows of three.
        assert!(layout.rows.contains(&Row::Tiles { start: 3, len: 3 }));
        assert!(layout.rows.contains(&Row::Tiles { start: 6, len: 1 }));
        let jumps: Vec<_> = layout.jumps.iter().map(|j| j.label.as_str()).collect();
        assert_eq!(jumps, ["’30", "’40", "’70"]);
        assert_eq!(layout.jumps[1].top, HEADING + 150.0);
        assert_eq!(layout.active_jump(layout.jumps[1].top + 5.0), Some(1));
    }

    #[test]
    fn only_rows_in_view_are_drawn() {
        let layout = Layout::build(30_000, metrics(), signature(), |_| None);
        assert_eq!(layout.rows.len(), 10_000);
        let range = layout.visible(150.0 * 500.0 + 10.0, 150.0 * 503.0);
        assert_eq!(range, 500..503);
        assert_eq!(layout.visible(0.0, 1.0), 0..1);
    }

    #[test]
    fn a_reset_returns_to_the_top_after_a_jump() {
        let ctx = egui::Context::default();
        let layout = Layout::build(30_000, metrics(), signature(), |_| None);
        let frame = |reset: bool, jump: Option<f32>| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0))),
                ..Default::default()
            };
            let mut offset = 0.0;
            let mut output = ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    offset = show(ui, "grid", reset, jump, &layout, metrics(), |_, _, _| ());
                });
            });
            output.textures_delta.clear();
            offset
        };
        frame(false, None);
        frame(false, Some(50_000.0));
        assert!(frame(false, None) > 40_000.0, "the jump holds");
        frame(true, None);
        assert_eq!(frame(false, None), 0.0, "a new order starts at the top");
    }

    #[test]
    fn letters_fold_everything_else_under_hash() {
        assert_eq!(SectionKey::letter("beatles"), SectionKey::Letter('B'));
        assert_eq!(SectionKey::letter("10cc"), SectionKey::Letter('#'));
        assert_eq!(SectionKey::letter(""), SectionKey::Letter('#'));
    }
}
