//! The sidebar and the toolbar above the page.

use super::*;

/// The band at the top of the window with the sidebar, back and Now playing
/// buttons. On macOS it shares the title bar with the window buttons.
pub(in crate::gui) const TOOLBAR: f32 = if cfg!(target_os = "macos") {
    40.0
} else {
    44.0
};

/// Extra breathing room around the search field when it moves to the toolbar.
const TOOLBAR_SEARCH_INSET: f32 = 4.0;

pub(in crate::gui) const TOOLBAR_WITH_SEARCH: f32 = TOOLBAR + 2.0 * TOOLBAR_SEARCH_INSET;

/// The vertical centre of the toolbar buttons, from the top of the window.
const TOOLBAR_LINE: f32 = if cfg!(target_os = "macos") {
    20.0
} else {
    22.0
};

/// Where the first toolbar button starts, after the sidebar's edge and
/// clear of its resize handle.
pub(in crate::gui) const TOOLBAR_START: f32 = 6.0;

/// Room the macOS window buttons take at the left of the toolbar when the
/// sidebar is hidden.
pub(in crate::gui) const WINDOW_BUTTONS: f32 = 78.0;

/// A square toolbar button. `pressed` shows that what it opens is open.
fn toolbar_button(
    ui: &mut Ui,
    center: egui::Pos2,
    icon: Icon,
    name: &str,
    tip: &str,
    enabled: bool,
    pressed: bool,
) -> egui::Response {
    let colors = theme::colors(ui.ctx());
    let rect = Rect::from_center_size(center, Vec2::splat(28.0));
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui.interact(rect, Id::unique(("toolbar", name)), sense);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, pressed, name));
    let hovered = enabled && response.hovered();
    let fill = if pressed {
        colors.surface_hi
    } else if hovered {
        colors.surface
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
    // Clearly fainter than a button that does something.
    let ink = if !enabled {
        colors.faint.gamma_multiply(0.4)
    } else if pressed {
        colors.accent_text
    } else if hovered {
        colors.text
    } else {
        colors.muted
    };
    paint_icon(
        ui.painter(),
        Rect::from_center_size(center, Vec2::splat(17.0)),
        icon,
        ink,
    );
    theme::focus_ring(ui, &response, rect, CornerRadius::same(8));
    let response = response.on_hover_text(tip);
    if enabled {
        response.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        response
    }
}

fn library_search_input(ui: &mut Ui, text: &mut String, searching: bool, focus: bool) -> bool {
    let colors = theme::colors(ui.ctx());
    // An accent outline while the results are on screen.
    let outline = if searching {
        Stroke::new(1.5, colors.accent_text)
    } else {
        Stroke::new(1.0, Color32::TRANSPARENT)
    };
    let search_frame = egui::Frame::new()
        .fill(colors.surface)
        .stroke(outline)
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(8, 3));
    search_frame
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                paint_icon(ui.painter(), rect, Icon::Search, colors.muted);
                let id = Id::unique("library-search");
                if focus {
                    ui.memory_mut(|memory| memory.request_focus(id));
                }
                let focused = ui.memory(|memory| memory.has_focus(id));
                let hint = text.is_empty() && !focused;
                let shortcut = hint.then(|| {
                    let keys = if cfg!(target_os = "macos") {
                        "⌘K"
                    } else {
                        "Ctrl K"
                    };
                    ui.painter()
                        .layout_no_wrap(keys.to_owned(), regular(Size::MICRO), colors.faint)
                });
                // Decided before typing changes the text: a Clear button that
                // appeared in the same frame as the first letter would push the
                // row past the sidebar, and the sidebar keeps that larger width.
                let clear = !text.is_empty();
                let right = match &shortcut {
                    _ if clear => 30.0,
                    Some(galley) => galley.size().x + 10.0 + ui.spacing().item_spacing.x,
                    None => 0.0,
                };
                let edit = egui::TextEdit::singleline(text)
                    .id(id)
                    .hint_text(RichText::new("Search").color(colors.faint))
                    .frame(egui::Frame::NONE)
                    .margin(egui::Margin::symmetric(2, 6))
                    .align(Align2::LEFT_CENTER)
                    .desired_width(ui.available_width() - right);
                let response = ui.add(edit);
                if let Some(galley) = shortcut {
                    let size = galley.size() + vec2(10.0, 4.0);
                    let (cap, _) = ui.allocate_exact_size(size, Sense::hover());
                    ui.painter().rect_stroke(
                        cap,
                        CornerRadius::same(4),
                        Stroke::new(1.0, colors.line),
                        egui::StrokeKind::Inside,
                    );
                    ui.painter()
                        .galley(cap.center() - galley.size() / 2.0, galley, colors.faint);
                }
                if clear
                    && theme::icon_button(ui, Icon::Close, 20.0, colors.muted, "Clear search")
                        .clicked()
                {
                    text.clear();
                    true
                } else {
                    response.changed()
                }
            })
            .inner
        })
        .inner
}

/// "Hide sidebar (⌥⌘S)" and the like.
fn sidebar_tip(hidden: bool) -> &'static str {
    match (hidden, cfg!(target_os = "macos")) {
        (true, true) => "Show sidebar (⌥⌘S)",
        (false, true) => "Hide sidebar (⌥⌘S)",
        (true, false) => "Show sidebar (Ctrl+Alt+S)",
        (false, false) => "Hide sidebar (Ctrl+Alt+S)",
    }
}

fn scroll_navigation(ui: &mut Ui, room: f32, draw: impl FnOnce(&mut Ui)) {
    let navigation = egui::ScrollArea::vertical()
        .id_salt("library-navigation")
        .auto_shrink([false, false])
        .max_height(room)
        .min_scrolled_height(room)
        .show(ui, |ui| {
            draw(ui);
            let items = ui.min_rect();
            if items.height() > room {
                ui.add_space(16.0);
            }
            items.bottom()
        });
    let visible = navigation.inner_rect;
    let more = navigation.inner - visible.bottom();
    if more > 1.0 && visible.height() > 20.0 {
        // The scroll area already fades its edges. The arrow tells the user
        // which way to scroll while there are still options out of view.
        let ink = theme::colors(ui.ctx())
            .muted
            .gamma_multiply((more / 16.0).min(1.0));
        let center = pos2(visible.center().x, visible.bottom() - 8.0);
        paint_icon(
            &ui.painter().with_clip_rect(visible),
            Rect::from_center_size(center, Vec2::splat(12.0)),
            Icon::ChevronDown,
            ink,
        );
    }
}

/// The space between sidebar groups.
const GROUP_GAP: f32 = 12.0;

fn section_label(ui: &mut Ui, text: &str) {
    let colors = theme::colors(ui.ctx());
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        ui.label(
            RichText::new(text)
                .font(strong(Size::MICRO))
                .color(colors.faint),
        );
    });
    ui.add_space(2.0);
}

pub(in crate::gui) fn nav_item(
    ui: &mut Ui,
    icon: Option<Icon>,
    label: &str,
    count: Option<usize>,
    selected: bool,
) -> egui::Response {
    let colors = theme::colors(ui.ctx());
    let lead = if icon.is_some() { 26.0 } else { 0.0 };
    nav_item_with(ui, lead, label, count, selected, |ui, rect| {
        if let Some(icon) = icon {
            let color = if selected {
                colors.accent_text
            } else {
                colors.muted
            };
            let r =
                Rect::from_center_size(pos2(rect.left() + 8.0, rect.center().y), Vec2::splat(16.0));
            paint_icon(ui.painter(), r, icon, color);
        }
    })
}

/// A sidebar row. `lead` is the room `paint_lead` gets before the label.
pub(super) fn nav_item_with(
    ui: &mut Ui,
    lead: f32,
    label: &str,
    count: Option<usize>,
    selected: bool,
    paint_lead: impl FnOnce(&Ui, Rect),
) -> egui::Response {
    let colors = theme::colors(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
    theme::follow_focus(&response);
    let enabled = ui.is_enabled();
    response
        .widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, selected, label));
    if ui.is_rect_visible(rect) {
        let fill = if selected {
            colors.surface_hi
        } else if response.hovered() {
            colors.surface
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(rect, CornerRadius::same(7), fill);
        let mut x = rect.left() + 10.0;
        if lead > 0.0 {
            paint_lead(
                ui,
                Rect::from_min_max(pos2(x, rect.top()), pos2(x + lead, rect.bottom())),
            );
            x += lead;
        }
        let painter = ui.painter();
        let count_text = count.map(|n| catalog::count(n, "", "").trim().to_owned());
        let count_w = count_text
            .as_ref()
            .map_or(0.0, |t| t.len() as f32 * 7.0 + 10.0);
        clipped(
            painter,
            pos2(x, rect.center().y - 9.0),
            label,
            if selected {
                strong(Size::BODY)
            } else {
                regular(Size::BODY)
            },
            if selected { colors.text } else { colors.muted },
            rect.right() - x - count_w - 8.0,
        );
        if let Some(text) = count_text {
            painter.text(
                pos2(rect.right() - 10.0, rect.center().y),
                Align2::RIGHT_CENTER,
                text,
                regular(Size::SMALL),
                colors.faint,
            );
        }
        theme::focus_ring(ui, &response, rect, CornerRadius::same(7));
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

impl App {
    pub(in crate::gui) fn sidebar(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let colors = theme::colors(ui.ctx());
        // The button that hides the sidebar: on macOS level with the window
        // buttons at the top right, elsewhere beside the app name.
        let top = ui.max_rect();
        let center = if cfg!(target_os = "macos") {
            pos2(
                top.right() - 8.0,
                ui.ctx().content_rect().top() + TOOLBAR_LINE,
            )
        } else {
            pos2(top.right() - 8.0, top.top() + 18.0)
        };
        let tip = sidebar_tip(false);
        if toolbar_button(ui, center, Icon::Sidebar, "Hide sidebar", tip, true, false).clicked() {
            actions.push(Action::ToggleSidebar);
        }
        // On macOS the name sits under the window buttons: as much room above
        // it as below, so it neither crowds them nor drifts from the search
        // field. A full-screen window shows no buttons to keep clear of.
        if cfg!(target_os = "macos") && ui.input(|input| input.viewport().fullscreen) != Some(true)
        {
            ui.add_space(6.0);
        }
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            theme::brand_mark(ui, 36.0, colors);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(
                    RichText::new(APP_NAME)
                        .font(strong(Size::LEAD))
                        .color(colors.text),
                );
                ui.label(
                    RichText::new("Player for iBroadcast")
                        .font(regular(Size::MICRO))
                        .color(colors.muted),
                );
            });
        });
        ui.add_space(8.0);
        self.search_field(ui, actions);
        ui.add_space(12.0);

        let footer_height = 50.0
            + if self.audio_error.is_some() {
                22.0
            } else {
                0.0
            };
        let bottom = ui.max_rect().bottom();
        let room = (bottom - footer_height - ui.cursor().top() - 6.0).max(0.0);
        scroll_navigation(ui, room, |ui| self.nav_groups(ui, actions));
        let max = ui.max_rect();
        let footer = Rect::from_min_max(
            pos2(max.left(), bottom - footer_height),
            pos2(max.right(), bottom),
        );
        ui.scope_builder(UiBuilder::new().max_rect(footer), |ui| {
            self.sidebar_footer(ui, actions)
        });
    }

    fn search_field(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        // The query shows only while displaying its results. Typing on
        // another page starts a new search.
        let searching = self.account.page == Page::Search;
        let text = if searching {
            &mut self.account.query
        } else {
            &mut self.account.search_draft
        };
        let focus = std::mem::take(&mut self.search_focus);
        if library_search_input(ui, text, searching, focus) {
            if searching && self.account.query.trim().is_empty() {
                actions.push(Action::Back);
            } else if !searching && !self.account.search_draft.trim().is_empty() {
                self.account.query = std::mem::take(&mut self.account.search_draft);
                actions.push(Action::Go(Page::Search));
            }
        }
    }

    /// The Listen and Library groups.
    fn nav_groups(&self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let catalog = self.catalog.as_ref();
        let compilations = Page::BrowseAlbums(BrowseGroup::Compilations);
        let page = if matches!(self.account.page, Page::Album(_))
            && self
                .account
                .history
                .last()
                .is_some_and(|visit| !visit.now_open && visit.page == compilations)
        {
            &compilations
        } else {
            &self.account.page
        };
        let role = self.artist_role();
        let library = [
            (
                Icon::Note,
                "Songs",
                Page::Songs,
                catalog.map(|c| c.library.tracks.len()),
            ),
            (
                Icon::Album,
                "Albums",
                Page::Albums,
                catalog.map(|c| c.albums.len()),
            ),
            (
                Icon::Grid,
                "Compilations",
                compilations.clone(),
                catalog.map(Catalog::compilation_count),
            ),
            (
                Icon::Artist,
                "Artists",
                Page::Artists(role),
                catalog.map(|c| c.artist_count(role)),
            ),
        ];
        let listen = [
            (
                Icon::Star(false),
                "Favourites",
                Page::Collection(Collection::Favourites),
                None,
            ),
            (
                Icon::Clock,
                "Recently played",
                Page::Collection(Collection::Recent),
                None,
            ),
            (Icon::Grid, "Browse", Page::Browse, None),
            (
                Icon::Playlist,
                "Playlists",
                Page::Playlists,
                catalog.map(|c| c.playlist_count),
            ),
        ];
        for (title, items) in [
            ("LISTEN", listen.as_slice()),
            ("LIBRARY", library.as_slice()),
        ] {
            if title == "LIBRARY" {
                ui.add_space(GROUP_GAP);
            }
            section_label(ui, title);
            if title == "LISTEN"
                && nav_item(
                    ui,
                    Some(Icon::Home),
                    "Home",
                    None,
                    *page == Page::Home && !self.account.now_open,
                )
                .clicked()
            {
                actions.push(Action::Show(Page::Home));
            }
            if title == "LISTEN" {
                let icon = if self.now().1 {
                    Icon::Bars
                } else {
                    Icon::BarsStill
                };
                if nav_item(ui, Some(icon), "Now playing", None, self.account.now_open).clicked()
                    && !self.account.now_open
                {
                    actions.push(Action::ToggleNowPlaying);
                }
            }
            for (icon, label, target, n) in items.iter().cloned() {
                let selected = *page == target
                    || matches!(
                        (page, &target),
                        (Page::Album(_), Page::Albums)
                            | (Page::Playlist(_), Page::Playlists)
                            | (Page::Artists(_) | Page::Artist(..), Page::Artists(_))
                    )
                    || (target == Page::Browse
                        && matches!(page, Page::BrowseAlbums(group) if *group != BrowseGroup::Compilations));
                if nav_item(ui, Some(icon), label, n, selected && !self.account.now_open).clicked()
                {
                    actions.push(Action::Show(target));
                }
            }
        }
    }

    fn sidebar_footer(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let colors = theme::colors(ui.ctx());
        ui.painter().hline(
            ui.max_rect().x_range(),
            ui.max_rect().top(),
            Stroke::new(1.0, colors.line),
        );
        ui.add_space(6.0);
        if let Some(error) = &self.audio_error {
            ui.scope(|ui| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                ui.visuals_mut().hyperlink_color = colors.warn;
                let reconnect =
                    RichText::new("No audio output. Click to reconnect").font(regular(Size::SMALL));
                if ui.link(reconnect).on_hover_text(error.as_str()).clicked() {
                    actions.push(Action::RecoverOutput);
                }
            });
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let width = (ui.available_width() - 36.0).max(80.0);
            let account = self.account_button(ui, width);
            egui::Popup::menu(&account).show(|ui| {
                ui.set_min_width(190.0);
                ui.add_space(2.0);
                self.show_ibroadcast_badge(ui, 120.0);
                ui.add_space(6.0);
                if ui.button("Account…").clicked() {
                    actions.push(Action::OpenAccount);
                    ui.close();
                }
                if ui.button("Settings…").clicked() {
                    actions.push(Action::OpenSettings);
                    ui.close();
                }
                ui.separator();
                if ui.button("Sign out…").clicked() {
                    actions.push(Action::AskSignOut);
                    ui.close();
                }
            });
            let update_available = self.updates.available().is_some();
            let tip = if update_available {
                "Update available · Open Settings"
            } else if cfg!(target_os = "macos") {
                "Settings (⌘,)"
            } else {
                "Settings (Ctrl+,)"
            };
            let settings = theme::icon_button(ui, Icon::Settings, 30.0, colors.muted, tip);
            settings.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), "Settings")
            });
            if update_available {
                ui.painter().circle_filled(
                    settings.rect.right_top() + vec2(-5.0, 5.0),
                    3.0,
                    colors.accent_text,
                );
            }
            if settings.clicked() {
                actions.push(if update_available {
                    Action::OpenUpdates
                } else {
                    Action::OpenSettings
                });
            }
        });
    }

    /// The signed-in account: an initial, the username and the plan. It opens the account menu.
    fn account_button(&self, ui: &mut Ui, width: f32) -> egui::Response {
        let colors = theme::colors(ui.ctx());
        let library = self.catalog.as_ref().map(|c| &c.library);
        let name = library
            .map(|l| l.username.as_str())
            .filter(|n| !n.is_empty())
            .unwrap_or("iBroadcast");
        let plan = if self.loading.is_some() {
            "Updating library…"
        } else {
            match library.map(|l| l.premium) {
                Some(true) => "iBroadcast Premium",
                Some(false) => "iBroadcast Free",
                None => "Signed in",
            }
        };
        let (rect, response) = ui.allocate_exact_size(vec2(width, 40.0), Sense::click());
        let label = format!("Account: {name}, {plan}");
        let enabled = ui.is_enabled();
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, &label));
        if ui.is_rect_visible(rect) {
            let painter = ui.painter();
            if response.hovered()
                || egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response))
            {
                painter.rect_filled(rect, CornerRadius::same(8), colors.surface);
            }
            let avatar = Rect::from_center_size(
                pos2(rect.left() + 20.0, rect.center().y),
                Vec2::splat(30.0),
            );
            painter.circle_filled(avatar.center(), 15.0, colors.accent);
            let initial = name
                .chars()
                .next()
                .map(|c| c.to_uppercase().to_string())
                .unwrap_or_default();
            painter.text(
                avatar.center(),
                Align2::CENTER_CENTER,
                initial,
                strong(Size::BODY),
                colors.on_accent,
            );
            let x = avatar.right() + 10.0;
            let text_width = rect.right() - x - 6.0;
            clipped(
                painter,
                pos2(x, rect.top() + 3.0),
                name,
                strong(Size::BODY),
                colors.text,
                text_width,
            );
            clipped(
                painter,
                pos2(x, rect.top() + 21.0),
                plan,
                regular(Size::SMALL),
                colors.muted,
                text_width,
            );
            theme::focus_ring(ui, &response, rect, CornerRadius::same(8));
        }
        response
            .on_hover_text("Account, settings and sign out")
            .on_hover_cursor(CursorIcon::PointingHand)
    }

    /// The toolbar band above the page: the sidebar button when the sidebar
    /// is hidden, Back, and Now playing while something is playing. Its empty
    /// part moves the window, like a title bar.
    pub(in crate::gui) fn toolbar(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let band = ui.max_rect();
        let drag = ui.interact(
            ui.clip_rect(),
            Id::unique("toolbar-drag"),
            Sense::CLICK | Sense::DRAG,
        );
        if drag.drag_started() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        if drag.double_clicked() {
            let maximized = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
        }
        let y = ui.ctx().content_rect().top() + TOOLBAR_LINE;
        let mut x = band.left() + 14.0;
        if self.settings.sidebar_hidden {
            let tip = sidebar_tip(true);
            if toolbar_button(
                ui,
                pos2(x, y),
                Icon::Sidebar,
                "Show sidebar",
                tip,
                true,
                false,
            )
            .clicked()
            {
                actions.push(Action::ToggleSidebar);
            }
            x += 34.0;
        }
        let can_go_back = self.account.now_open || !self.account.history.is_empty();
        let tip = if self.account.now_open {
            "Back to library (Esc)"
        } else {
            "Back (Esc)"
        };
        if toolbar_button(ui, pos2(x, y), Icon::Back, "Back", tip, can_go_back, false).clicked() {
            actions.push(if self.account.now_open {
                Action::ToggleNowPlaying
            } else {
                Action::Back
            });
        }
        x += 34.0;
        if self.queue.current_entry().is_some() {
            let (_, playing) = self.now();
            let icon = if playing { Icon::Bars } else { Icon::BarsStill };
            let tip = if cfg!(target_os = "macos") {
                "Now playing (⌘L)"
            } else {
                "Now playing (Ctrl+L)"
            };
            if toolbar_button(
                ui,
                pos2(x, y),
                icon,
                "Now playing",
                tip,
                true,
                self.account.now_open,
            )
            .clicked()
            {
                actions.push(Action::ToggleNowPlaying);
            }
            x += 34.0;
        }
        if self.settings.sidebar_hidden {
            let start = x + 12.0;
            let width = (band.right() - start).clamp(0.0, 320.0);
            let left = (band.center().x - width * 0.5).max(start);
            let center = pos2(left + width * 0.5, y + TOOLBAR_SEARCH_INSET);
            let field = Rect::from_center_size(center, vec2(width, 34.0));
            ui.scope_builder(UiBuilder::new().max_rect(field), |ui| {
                self.search_field(ui, actions);
            });
        }
    }

    /// The saved library still opens when iBroadcast refuses the session, but
    /// nothing plays or updates until the user signs in again.
    pub(in crate::gui) fn session_ended(&self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let refused = self.account.library_error == Some(Failure::Auth)
            || self.player.output.snapshot().phase == Phase::Failed(Failure::Auth);
        if self.catalog.is_none() || !refused {
            return;
        }
        let colors = theme::colors(ui.ctx());
        theme::panel(colors.surface, egui::Margin::symmetric(10, 6)).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("iBroadcast refused the session")
                        .strong()
                        .color(colors.warn),
                );
                if ui
                    .button("Sign in again")
                    .on_hover_text("Your queue, favourites and mixes return after you sign in.")
                    .clicked()
                {
                    actions.push(Action::SignOut);
                }
            });
        });
        ui.add_space(6.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toolbar_buttons_click_only_when_enabled() {
        for enabled in [true, false] {
            let ctx = egui::Context::default();
            theme::install(&ctx);
            let mut clicked = false;
            let mut frame = |events| {
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(640.0, 200.0))),
                    events,
                    ..Default::default()
                };
                let mut output = ctx.run_ui(input, |ui| {
                    clicked |= toolbar_button(
                        ui,
                        pos2(40.0, TOOLBAR_LINE),
                        Icon::Back,
                        "Back",
                        "Back",
                        enabled,
                        false,
                    )
                    .clicked();
                });
                output.textures_delta.clear();
            };
            let pos = pos2(40.0, TOOLBAR_LINE);
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            frame(Vec::new());
            frame(vec![egui::Event::PointerMoved(pos)]);
            frame(vec![button(true)]);
            frame(vec![button(false)]);
            assert_eq!(clicked, enabled);
        }
    }

    #[test]
    fn library_search_uses_both_shortcuts_with_or_without_the_sidebar() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let key = |key, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        let id = Id::unique("library-search");
        let scopes = [
            ("sidebar", pos2(12.0, 86.0), 212.0),
            (
                "toolbar",
                pos2(230.0, TOOLBAR_LINE - 17.0 + TOOLBAR_SEARCH_INSET),
                320.0,
            ),
        ];
        let modifiers = [
            egui::Modifiers {
                mac_cmd: true,
                command: true,
                ..Default::default()
            },
            egui::Modifiers {
                ctrl: true,
                command: true,
                ..Default::default()
            },
        ];
        for (binding, modifiers) in [egui::Key::F, egui::Key::K]
            .into_iter()
            .flat_map(|key| modifiers.map(|mods| (key, mods)))
        {
            for initial in [0, 1] {
                let mut query = String::new();
                let mut draw = |placement: usize, events: Vec<egui::Event>| {
                    let input = egui::RawInput {
                        events,
                        ..Default::default()
                    };
                    ctx.run_ui(input, |ui| {
                        let focus = ui.input_mut(crate::gui::search_shortcut);
                        let (scope, origin, width) = scopes[placement];
                        ui.scope_builder(
                            UiBuilder::new()
                                .id_salt(scope)
                                .max_rect(Rect::from_min_size(origin, vec2(width, 34.0))),
                            |ui| {
                                let searching = !query.is_empty();
                                library_search_input(ui, &mut query, searching, focus)
                            },
                        );
                    })
                    .drop_without_applying_deltas();
                    (ctx.memory(|memory| memory.has_focus(id)), query.clone())
                };
                draw(initial, vec![]);
                assert_eq!(
                    draw(
                        initial,
                        vec![key(binding, modifiers), egui::Event::Text("Amber".into())]
                    ),
                    (true, "Amber".into())
                );
                assert_eq!(
                    draw(1 - initial, vec![egui::Event::Text(" Lines".into())]),
                    (true, "Amber Lines".into())
                );
                assert_eq!(
                    draw(
                        1 - initial,
                        vec![key(egui::Key::Escape, egui::Modifiers::NONE)]
                    ),
                    (false, "Amber Lines".into())
                );
            }
        }
    }

    #[test]
    fn library_navigation_keeps_the_focused_row_in_view() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let frame = |key: Option<bool>, time| {
            let events = key
                .into_iter()
                .map(|pressed| egui::Event::Key {
                    key: egui::Key::Tab,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                })
                .collect();
            let input = egui::RawInput {
                events,
                time: Some(time),
                ..Default::default()
            };
            let mut last = (false, false);
            let mut output = ctx.run_ui(input, |ui| {
                scroll_navigation(ui, 86.0, |ui| {
                    for label in ["Home", "Browse", "Playlists", "Songs", "Albums"] {
                        let item = nav_item(ui, None, label, None, false);
                        if label == "Albums" {
                            last = (item.has_focus(), ui.clip_rect().contains_rect(item.rect));
                        }
                    }
                });
            });
            output.textures_delta.clear();
            (
                last,
                output
                    .shapes
                    .iter()
                    .any(|entry| matches!(&entry.shape, egui::Shape::Path(path) if path.points.len() == 3)),
            )
        };
        let (_, more) = frame(None::<bool>, 0.0);
        assert!(more, "the opening view shows the scroll cue");
        for index in 0..5 {
            frame(Some(true), f64::from(index) + 1.0);
            frame(Some(false), f64::from(index) + 1.5);
        }
        let (last, more) = frame(None, 6.0);
        assert_eq!(last, (true, true));
        assert!(!more, "the cue is gone once the last row is in view");
    }
}
