//! Tabs and album recommendations on an artist profile.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Tab {
    #[default]
    Albums,
    Songs,
    About,
    Similar,
}

/// Selected tabs have an underline. The counts come from the current artist role.
pub(super) fn tabs(ui: &mut Ui, current: Tab, albums: usize, tracks: usize) -> Tab {
    let colors = theme::colors(ui.ctx());
    let mut next = current;
    let width = ui.available_width();
    let options = [
        (Tab::Albums, "Albums", Some(albums)),
        (Tab::Songs, "Songs", Some(tracks)),
        (Tab::About, "About", None),
        (Tab::Similar, "Similar", None),
    ];
    let edge = ui.cursor().left();
    let line = ui.painter().add(egui::Shape::Noop);
    let response = ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(3.0, 0.0);
        for (tab, text, count) in options {
            let selected = current == tab;
            let name = ui.painter().layout_no_wrap(
                text.into(),
                strong(Size::BODY),
                if selected { colors.text } else { colors.muted },
            );
            let badge = count.map(|n| {
                ui.painter().layout_no_wrap(
                    catalog::group_digits(n),
                    strong(Size::MICRO),
                    colors.muted,
                )
            });
            let badge_width = badge.as_ref().map_or(0.0, |b| b.size().x + 14.0);
            let pad = if width < 360.0 { 7.0 } else { 12.0 };
            let (rect, hit) = ui.allocate_exact_size(
                vec2(name.size().x + badge_width + 2.0 * pad, 34.0),
                Sense::click(),
            );
            hit.widget_info(|| {
                egui::WidgetInfo::selected(
                    egui::Role::Tab,
                    ui.is_enabled(),
                    selected,
                    count.map_or_else(
                        || text.to_owned(),
                        |n| format!("{text} {}", catalog::group_digits(n)),
                    ),
                )
            });
            theme::follow_focus(&hit);
            if hit.clicked() {
                next = tab;
            }
            if hit.hovered() {
                ui.painter()
                    .rect_filled(rect.shrink(2.0), 6, colors.surface);
            }
            let start = rect.left() + pad;
            let after_name = start + name.size().x;
            ui.painter().galley(
                pos2(start, rect.center().y - name.size().y * 0.5),
                name,
                colors.text,
            );
            if let Some(badge) = badge {
                let capsule = Rect::from_center_size(
                    pos2(
                        after_name + 5.0 + (badge.size().x + 9.0) * 0.5,
                        rect.center().y,
                    ),
                    vec2(badge.size().x + 9.0, badge.size().y + 3.0),
                );
                ui.painter().rect_filled(capsule, 10, colors.surface_hi);
                ui.painter()
                    .galley(capsule.center() - badge.size() * 0.5, badge, colors.muted);
            }
            if selected {
                ui.painter().hline(
                    rect.left() + 4.0..=rect.right() - 4.0,
                    rect.bottom() - 1.0,
                    Stroke::new(2.0, colors.accent_text),
                );
            }
            theme::focus_ring(ui, &hit, rect.shrink(1.0), CornerRadius::same(6));
            hit.on_hover_cursor(CursorIcon::PointingHand);
        }
    });
    let y = response.response.rect.bottom();
    ui.painter().set(
        line,
        egui::Shape::line_segment(
            [pos2(edge, y), pos2(edge + width, y)],
            Stroke::new(1.0, colors.line),
        ),
    );
    next
}

/// Recommendation cards use the same playback and navigation actions as the album grid.
pub(in crate::gui) fn suggestions(
    ui: &mut Ui,
    catalog: &Catalog,
    art: &mut Artwork,
    rows: &[(usize, String)],
    actions: &mut Vec<Action>,
) {
    let mut events = Vec::new();
    let columns = if ui.available_width() >= 710.0 { 2 } else { 1 };
    for chunk in rows.chunks(columns) {
        ui.columns(columns, |cells| {
            for ((slot, reason), cell) in chunk.iter().zip(cells) {
                let album = &catalog.albums[*slot];
                cell.push_id(album.id, |ui| {
                    let colors = theme::colors(ui.ctx());
                    egui::Frame::new()
                        .inner_margin(10)
                        .corner_radius(8)
                        .stroke(Stroke::new(1.0, colors.line))
                        .show(ui, |ui| {
                            let available = ui.available_width();
                            ui.set_width(available);
                            let stack = available < 238.0;
                            ui.horizontal_top(|ui| {
                                let (cover, open) =
                                    ui.allocate_exact_size(Vec2::splat(44.0), Sense::click());
                                open.widget_info(|| {
                                    egui::WidgetInfo::labeled(
                                        egui::Role::Button,
                                        true,
                                        format!("Open {}", album.name),
                                    )
                                });
                                if ui.is_rect_visible(cover) {
                                    let texture = art
                                        .get(album.artwork, ArtSize::Small, &catalog.library)
                                        .map(|t| t.0);
                                    theme::cover(ui.painter(), cover, texture, 5, &album.name);
                                    theme::focus_ring(ui, &open, cover, CornerRadius::same(5));
                                }
                                if open.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                    events.push(TileEvent::Open(*slot));
                                }
                                let gap = ui.spacing().item_spacing.x;
                                let controls = if stack { 0.0 } else { 56.0 + 2.0 * gap };
                                let text_width =
                                    (available - cover.width() - gap - controls).max(48.0);
                                ui.allocate_ui_with_layout(
                                    vec2(text_width, 0.0),
                                    Layout::top_down(Align::Min),
                                    |ui| {
                                        ui.set_width(text_width);
                                        if ui
                                            .link(
                                                RichText::new(&album.name)
                                                    .font(strong(Size::BODY))
                                                    .color(colors.text),
                                            )
                                            .clicked()
                                        {
                                            events.push(TileEvent::Open(*slot));
                                        }
                                        if ui
                                            .link(
                                                RichText::new(&album.artist)
                                                    .font(regular(Size::BODY))
                                                    .color(colors.accent_text),
                                            )
                                            .clicked()
                                        {
                                            events.push(TileEvent::Artist(*slot));
                                        }
                                        ui.label(
                                            RichText::new(reason)
                                                .font(regular(Size::SMALL))
                                                .color(colors.muted),
                                        );
                                    },
                                );
                                if !stack {
                                    card_actions(ui, *slot, album, &mut events, actions);
                                }
                            });
                            if stack {
                                ui.horizontal(|ui| {
                                    card_actions(ui, *slot, album, &mut events, actions)
                                });
                            }
                        });
                });
            }
        });
        ui.add_space(5.0);
    }
    tile_actions(catalog, events, actions);
}

fn card_actions(
    ui: &mut Ui,
    slot: usize,
    album: &catalog::Album,
    events: &mut Vec<TileEvent>,
    actions: &mut Vec<Action>,
) {
    let ink = theme::colors(ui.ctx()).accent_text;
    if theme::icon_button(ui, Icon::Play, 28.0, ink, &format!("Play {}", album.name)).clicked() {
        events.push(TileEvent::Play(slot, false));
    }
    let queue = theme::icon_button(ui, Icon::Queue, 28.0, ink, &format!("Queue {}", album.name));
    egui::Popup::menu(&queue).show(|ui| queue_commands(ui, &album.tracks, actions));
}
