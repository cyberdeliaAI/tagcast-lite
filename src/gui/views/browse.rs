//! Genres, Tags and Years.

use super::*;

/// A genre, tag or year: its name on one line, the counts below, and for
/// years a bar for how many albums it holds next to the busiest year.
fn group_card(ui: &mut Ui, rect: Rect, group: &GroupSummary, share: Option<f32>) -> bool {
    let colors = theme::colors(ui.ctx());
    let id = ui.make_persistent_id(("browse-group", &group.name));
    let response = ui.interact(rect, id, Sense::click());
    let counts = format!(
        "{} · {}",
        count(group.albums, "album", "albums"),
        count(group.tracks, "track", "tracks")
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Button,
            ui.is_enabled(),
            format!("{} · {counts}", group.name),
        )
    });
    let active = response.hovered() || response.has_focus();
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(12),
        if active {
            colors.surface_hi
        } else {
            colors.surface
        },
        Stroke::new(1.0, colors.line),
        egui::StrokeKind::Inside,
    );
    let inner = rect.shrink2(vec2(14.0, 12.0));
    let name = clipped(
        painter,
        inner.min,
        &group.name,
        strong(Size::LEAD),
        colors.text,
        inner.width(),
    );
    // A narrow card keeps the album count whole rather than cutting the
    // track count; both stay in the tooltip.
    let fits = painter
        .layout_no_wrap(counts.clone(), regular(Size::SMALL), colors.muted)
        .size()
        .x
        <= inner.width();
    let shown = if fits {
        counts.clone()
    } else {
        count(group.albums, "album", "albums")
    };
    clipped(
        painter,
        pos2(inner.left(), name.bottom() + 4.0),
        &shown,
        regular(Size::SMALL),
        colors.muted,
        inner.width(),
    );
    if let Some(share) = share {
        let track = Rect::from_min_max(
            pos2(inner.left(), inner.bottom() - 3.0),
            pos2(inner.right(), inner.bottom()),
        );
        painter.rect_filled(track, CornerRadius::same(2), colors.line);
        let filled = Rect::from_min_max(
            track.min,
            pos2(
                track.left() + track.width() * share.clamp(0.02, 1.0),
                track.bottom(),
            ),
        );
        painter.rect_filled(filled, CornerRadius::same(2), colors.accent_text);
    }
    theme::focus_ring(ui, &response, rect, CornerRadius::same(12));
    response
        .on_hover_text(format!("{}\n{counts}", group.name))
        .on_hover_cursor(CursorIcon::PointingHand)
        .clicked()
}

impl App {
    pub(in crate::gui) fn browse_page(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let can_mix = self.mixes_available();
        let browse = &mut self.account.browse;
        let previous = browse.kind;
        let header = header_slot(ui);
        ui.horizontal(|ui| {
            for kind in [BrowseKind::Genres, BrowseKind::Tags, BrowseKind::Years] {
                if theme::chip(ui, kind.label(), browse.kind == kind).clicked() {
                    browse.kind = kind;
                }
            }
        });
        let mut reset = browse.kind != previous;
        let years = browse.kind == BrowseKind::Years;
        if reset {
            browse.query.clear();
            browse.sort = if years {
                BrowseSort::Name
            } else {
                BrowseSort::Tracks
            };
            browse.reversed = false;
        }
        let label = browse.kind.label();
        ui.add_space(8.0);
        let singular = match browse.kind {
            BrowseKind::Genres => "genre",
            BrowseKind::Tags => "tag",
            BrowseKind::Years => "year",
        };
        let plural = label.to_ascii_lowercase();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            let search_width = ui.available_width().clamp(120.0, 360.0);
            reset |= theme::search_field(
                ui,
                &mut browse.query,
                &format!("Search {plural}"),
                "browse-search",
                search_width,
            )
            .changed();
            ui.add_space(6.0);
            // The same buttons and direction as album sorting.
            for (sort, label, help) in [
                (
                    BrowseSort::Tracks,
                    "Tracks",
                    "Sort by the number of tracks.",
                ),
                (
                    BrowseSort::Albums,
                    "Albums",
                    "Sort by the number of albums.",
                ),
                if years {
                    (BrowseSort::Name, "Year", "Sort by year.")
                } else {
                    (BrowseSort::Name, "Name", "Sort by name.")
                },
            ] {
                let active = browse.sort == sort;
                if theme::chip(ui, label, active).on_hover_text(help).clicked() && !active {
                    browse.sort = sort;
                    browse.reversed = false;
                    reset = true;
                }
            }
            ui.add_space(6.0);
            let descending = browse.sort.descending(years, browse.reversed);
            let (icon, label) = match (browse.sort, years, descending) {
                (BrowseSort::Name, false, false) => (Icon::ArrowUp, "A to Z"),
                (BrowseSort::Name, false, true) => (Icon::ArrowDown, "Z to A"),
                (BrowseSort::Name, true, false) => (Icon::ArrowUp, "Oldest first"),
                (BrowseSort::Name, true, true) => (Icon::ArrowDown, "Newest first"),
                (_, _, true) => (Icon::ArrowDown, "Most first"),
                (_, _, false) => (Icon::ArrowUp, "Fewest first"),
            };
            if theme::pill(ui, Some(icon), label, false)
                .on_hover_text("Reverse the order")
                .clicked()
            {
                browse.reversed = !browse.reversed;
                reset = true;
            }
        });
        if reset {
            browse.rows = None;
        }
        let groups = self.catalog.as_mut().unwrap().groups(browse.kind);
        let rows = browse.rows.get_or_insert_with(|| {
            let descending = browse.sort.descending(years, browse.reversed);
            GroupSummary::order(groups, &browse.query, browse.sort, descending)
        });
        let found = count(rows.len(), singular, &plural);
        page_header_in(ui, header, "Browse", &found, |ui| {
            if can_mix && theme::pill(ui, None, "New mix", false).clicked() {
                actions.push(Action::Go(Page::NewMix));
            }
        });
        ui.add_space(14.0);
        if rows.is_empty() {
            centered_message(ui, false, &format!("No {plural} found"), "");
            return;
        }

        // Years sorted by year fall into decades, with a jump index.
        let decades = years && browse.sort == BrowseSort::Name;
        let width = ui.available_width() - 4.0 - if decades { grid::JUMP } else { 0.0 };
        // Wide enough for most names and both counts on one line each.
        let metrics = grid::Metrics::fill(width, 210.0, 10_000.0, 14.0, 0.0);
        let metrics = grid::Metrics {
            row_height: if years { 72.0 } else { 64.0 },
            ..metrics
        };
        let most = rows
            .iter()
            .map(|&index| groups[index].albums)
            .max()
            .unwrap_or(1)
            .max(1);
        let signature = grid::Signature {
            items: rows.len(),
            first: rows.first().copied().unwrap_or(usize::MAX),
            last: rows.last().copied().unwrap_or(usize::MAX),
            source: rows.as_ptr() as usize,
            kind: browse.kind as u8 * 8 + browse.sort as u8 + 4 * browse.reversed as u8,
            columns: metrics.columns,
            row_height: metrics.row_height,
        };
        let kind = browse.kind;
        grid::sectioned(
            ui,
            "browse-groups",
            reset,
            metrics,
            signature,
            |item| decades.then(|| grid::SectionKey::Decade(groups[rows[item]].year() / 10 * 10)),
            |ui, rect, item| {
                let group = &groups[rows[item]];
                let share = years.then(|| group.albums as f32 / most as f32);
                if group_card(ui, rect, group, share) {
                    let group = match kind {
                        BrowseKind::Genres => BrowseGroup::Genre(group.name.clone()),
                        BrowseKind::Tags => BrowseGroup::Tag(group.name.clone()),
                        BrowseKind::Years => BrowseGroup::Year(group.year()),
                    };
                    actions.push(Action::Go(Page::BrowseAlbums(group)));
                }
            },
        );
    }
}
