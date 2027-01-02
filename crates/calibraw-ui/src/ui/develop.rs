use crate::app::{
    AppAction, AppTab, CalibRawApp, CompareLayout, CompareOrientation, GamepadCommand, KeyFocus,
    ShortcutAction, SidePanelTab, SidebarTab,
};
use crate::i18n::tr;
use crate::photo_label::photo_name;
use crate::ui::compare::{apply_filmstrip_compare, filmstrip_compare_item, FilmstripCompare};
use crate::ui::layout::DevelopArrangement;
use crate::ui::library::{
    apply_library_action, library_actions_enabled, paint_copy_badge, paint_edit_badge,
    paint_glyph_badge, paint_label_strip, paint_review_badge, paint_thumbnail_selection,
    selection_bar_fits, show_selection_action_bar, shown_document_id, shown_photo_asset,
    take_photo_key, take_review_key, thumbnail_info, BadgeSlots, Corner, EditBadge, FilmstripItem,
    Library, LibraryAsset, LibraryAssetId, LibraryState, TileSelection, BADGE_EDGE,
    MIN_BADGE_TILE_WIDTH,
};
use crate::ui::swipe::Swipe;
use crate::ui::{photo_contents, photo_flight};
use eframe::egui::{self, Align2, Color32, FontId, Sense, Stroke, StrokeKind, Ui};
use moduwu_design::ScrollFade;
use std::collections::HashSet;

/// Space above the filmstrip's thumbnails, in points; the space below them
/// is [`FILMSTRIP_BOTTOM_MARGIN`].
const FILMSTRIP_TOP_MARGIN: i8 = 8;
const FILMSTRIP_BOTTOM_MARGIN: i8 = 12;
/// Space before the first and after the last thumbnail, in points.
const FILMSTRIP_SIDE_MARGIN: i8 = 12;
/// Room inside the scroll area around the thumbnails, in points, for the
/// selection ring (a 2 point gap, then 3 points of ring), which the scroll
/// area would otherwise clip.
const FILMSTRIP_RING_ROOM: i8 = 6;
const FILMSTRIP_GAP: f32 = 8.0;
/// Corner radius of a filmstrip thumbnail, in points.
const FILMSTRIP_THUMBNAIL_RADIUS: f32 = 6.0;
const FILMSTRIP_PRELOAD_POINTS: f32 = 360.0;
/// How close to the filmstrip's ends, in points, the open photo may stay when
/// the photos around it change: about a landscape thumbnail.
const FILMSTRIP_OPEN_PHOTO_MARGIN: f32 = 96.0;
const FILMSTRIP_HOVER_ANIMATION_SECONDS: f32 = 0.18;
/// The name strip shown over a hovered thumbnail: its height, opacity, text
/// size and side padding.
const FILMSTRIP_NAME_STRIP_HEIGHT: f32 = 16.0;
const FILMSTRIP_NAME_STRIP_ALPHA: u8 = 170;
const FILMSTRIP_NAME_SIZE: f32 = 10.0;
const FILMSTRIP_NAME_PADDING: f32 = 4.0;

/// A photo's place in the filmstrip: how many photos come before it, and
/// where it begins in the strip, in points.
#[derive(Clone, Copy)]
struct FilmstripPlace {
    position: usize,
    start: f32,
}

/// Where the filmstrip is scrolled, and what keeps it there while its photos
/// change.
#[derive(Default)]
pub(crate) struct FilmstripScroll {
    /// The open photo the filmstrip last scrolled to, so it centres each newly
    /// opened photo once.
    centered: Option<LibraryAssetId>,
    /// The photos in view when it last drew.
    in_view: Vec<(LibraryAssetId, FilmstripPlace)>,
    /// The scroll offset it was left at, in points.
    offset: f32,
    /// How wide the strip showed, in points.
    width: f32,
    /// The photo a key moved the selection to, scrolled into view on the next
    /// frame.
    reveal: Option<LibraryAssetId>,
}

impl FilmstripScroll {
    /// The offset that leaves what was in view at its place on screen once
    /// filters, sorting, a new review or a loaded thumbnail moved photos to
    /// the places `place_of` tells: the open photo, or scrolled away from it
    /// most of the others. The filmstrip centres the open photo again when a
    /// move leaves it at an end, with its neighbours out of view, and when
    /// nothing that was in view is left.
    fn offset_after_change(
        &mut self,
        open: Option<&LibraryAssetId>,
        place_of: impl Fn(&LibraryAssetId) -> Option<FilmstripPlace>,
    ) -> Option<f32> {
        let in_view = std::mem::take(&mut self.in_view);
        let open = in_view
            .iter()
            .find(|(photo, _)| Some(photo) == open)
            .and_then(|(photo, before)| Some((before, place_of(photo)?)));
        let shift = match open {
            Some((before, now)) => Some(now.start - before.start),
            None => {
                // The median, which one photo sorted elsewhere does not move.
                let mut shifts: Vec<f32> = in_view
                    .iter()
                    .filter_map(|(photo, before)| Some(place_of(photo)?.start - before.start))
                    .collect();
                shifts.sort_by(f32::total_cmp);
                shifts.get(shifts.len() / 2).copied()
            }
        };
        let left_at_end = open.is_some_and(|(before, now)| {
            let on_screen = before.start - self.offset;
            let end = self.width - 2.0 * FILMSTRIP_OPEN_PHOTO_MARGIN;
            now.position != before.position
                && !(FILMSTRIP_OPEN_PHOTO_MARGIN..=end).contains(&on_screen)
        });
        if left_at_end || shift.is_none() && !in_view.is_empty() {
            self.centered = None;
        }
        shift
            .filter(|shift| *shift != 0.0)
            .map(|shift| (self.offset + shift).max(0.0))
    }
}

pub(crate) struct Develop;

/// Height of the docked filmstrip in points: 84 at comfortable density and
/// 62 at compact, the thumbnails filling it between its margins.
pub(crate) fn filmstrip_height(ctx: &egui::Context) -> f32 {
    if moduwu_design::Metrics::of(ctx).density.is_compact() {
        62.0
    } else {
        84.0
    }
}

/// Height of a filmstrip thumbnail in points.
fn filmstrip_card_height(ctx: &egui::Context) -> f32 {
    filmstrip_height(ctx) - f32::from(FILMSTRIP_TOP_MARGIN + FILMSTRIP_BOTTOM_MARGIN)
}

/// Opens the photo before or after the open one, or the one opening, as the
/// library shows them: for the previous and next photo keys and a swipe
/// across the photo. Photos on the move, which do not open, are passed over.
pub(crate) fn open_adjacent_photo(
    ctx: &egui::Context,
    app: &mut CalibRawApp,
    forward: bool,
    frame: &eframe::Frame,
) {
    let neighbour = shown_document_id(app).and_then(|shown| {
        let moves = |asset: &LibraryAsset| app.library.takes_away(&asset.locator);
        let place = app.library.place_of(&shown, moves)?;
        place.neighbour(forward, moves).cloned()
    });
    if let Some(asset) = neighbour {
        open_library_asset(ctx, app, asset, frame);
    }
}

/// Runs `review`, which changes the review of `assets` and returns whether it
/// did, then goes on from the photo shown, open or opening, as the library
/// grid does from its active photo: to the next photo with `advance`, and to
/// the nearest one still shown when the filters hide it now. With none left it
/// stays open. Returns whether another photo opens.
pub(crate) fn review_then_move_on(
    ctx: &egui::Context,
    app: &mut CalibRawApp,
    assets: Vec<LibraryAsset>,
    advance: bool,
    frame: &eframe::Frame,
    review: impl FnOnce(&mut CalibRawApp, Vec<LibraryAsset>) -> bool,
) -> bool {
    let changed: HashSet<_> = assets.iter().map(|asset| &asset.id).collect();
    let place = shown_document_id(app).and_then(|shown| {
        app.library.place_of(&shown, |asset| {
            changed.contains(&asset.id) || app.library.takes_away(&asset.locator)
        })
    });
    if !review(app, assets) {
        return false;
    }
    let next = place.and_then(|place| app.library.photo_after_review(place, advance));
    let moves_on = next.is_some();
    if let Some(asset) = next {
        open_library_asset(ctx, app, asset, frame);
    }
    moves_on
}

/// Opens the photo that a `swipe` across the photo asks for, on phones and
/// tablets. On a desktop the drag was a mouse's, which turns nothing here.
pub(crate) fn follow_touch_swipe(
    ctx: &egui::Context,
    app: &mut CalibRawApp,
    swipe: Option<Swipe>,
    frame: &eframe::Frame,
) {
    if let Some(swipe) = swipe.filter(|_| app.caps().is_mobile()) {
        open_adjacent_photo(ctx, app, swipe.forward(), frame);
    }
}

/// Opens `asset` from Develop: a folder photo at the current zoom and
/// position. The photo fades in where the last one was
/// ([`photo_flight::switch`]).
pub(crate) fn open_library_asset(
    ctx: &egui::Context,
    app: &mut CalibRawApp,
    asset: LibraryAsset,
    frame: &eframe::Frame,
) {
    app.switch_to_photo(asset.locator, frame);
    // Unless the photo was open already or something kept it from opening.
    if photo_contents::loading(app) {
        photo_flight::switch(ctx);
    }
}

impl Develop {
    /// A controller's triggers open the previous and next photo wherever the
    /// focus is, unless a text field, dialog or menu has the keyboard.
    pub(crate) fn handle_gamepad_commands(
        context: &egui::Context,
        app: &mut CalibRawApp,
        frame: &mut eframe::Frame,
        commands: &[GamepadCommand],
    ) {
        if commands.is_empty() || app.shortcut_focus(context).is_none() {
            return;
        }
        for command in commands {
            let forward = *command == GamepadCommand::NextPhoto;
            open_adjacent_photo(context, app, forward, frame);
        }
    }

    /// The previous and next photo keys (← and → by default) open those
    /// photos; rating, flag and label keys change the open photo, or the one
    /// opening, and open the next one with Shift or when the filters hide it
    /// now ([`review_then_move_on`]). With photos selected in the filmstrip they
    /// change those and Shift does not move on, the library's keys for photos
    /// (Delete, copying and pasting edits, Export) act on them, and Shift with
    /// ← and →, Select All and Escape change the selection
    /// ([`Self::handle_selection_keys`]). The clipping key (J) shows or hides both clipping
    /// indicators, the focus key (K) the focus, the backdrop key (B) switches to the next preview
    /// background, the Compare key (`\`) switches Compare on or off, and
    /// the layout keys (Y, Shift+Y, Alt+Y) show Side by side, Split view and
    /// Side by side top and bottom, or switch Compare off again. In Retouch,
    /// the next-source key (`/`) makes the latest Clone or Heal stroke again
    /// from the next source found for it. In Crop, the overlay keys (O and
    /// Shift+O) show the next overlay over the crop and turn it. The Full
    /// screen key (F) turns Full screen on or off, and Escape ends it. While
    /// a brush is in use, the brush keys (`[`, `]` and Shift with them) and
    /// the digits change its size, feather and opacity in place of the rating
    /// keys.
    pub(crate) fn handle_shortcuts(
        context: &egui::Context,
        app: &mut CalibRawApp,
        frame: &eframe::Frame,
    ) {
        // Only typing in a text field stops these keys. A focused control
        // keeps the keys that move and edit (`KeyFocus::Control`).
        let Some(focus) = app.shortcut_focus(context) else {
            return;
        };
        app.handle_brush_keys(context, focus);
        if app.ui.sidebar_tab == SidebarTab::Inpainting
            && Self::handle_stroke_keys(context, app, focus)
        {
            return;
        }
        if app.full_screen()
            && focus == KeyFocus::Photo
            && context
                .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            app.set_full_screen(false);
            return;
        }
        if Self::handle_selection_keys(context, app, focus) {
            return;
        }

        // Every press counts, also several in one slow frame: each can open
        // the photo that the next one changes.
        let mut reviewed = false;
        while let Some(key) = take_review_key(context, &app.preferences.shortcuts, focus) {
            reviewed = true;
            // Not photos that another key in this frame hid.
            let shown = app.library.visible_entry_indices();
            app.library.retain_visible_selection(&shown);
            let selecting = Self::selects_photos(context, app);
            // As in the grid, no selection changes while an action on files
            // runs, which may move them away. The open photo is its own.
            if selecting && !library_actions_enabled(app) {
                continue;
            }
            let assets = if selecting {
                app.library.selected_assets()
            } else {
                shown_photo_asset(app).into_iter().collect()
            };
            // As in the grid, Shift moves on from one photo only.
            let advance = key.advance && !selecting;
            review_then_move_on(context, app, assets, advance, frame, |app, assets| {
                app.review_photos_from_keyboard(assets, key.change)
            });
        }
        if reviewed {
            return;
        }

        let shortcuts = &app.preferences.shortcuts;
        let browse: &[ShortcutAction] = if crate::ui::preview::arrows_pan_photo(context) {
            &[]
        } else {
            &[ShortcutAction::PreviousPhoto, ShortcutAction::NextPhoto]
        };
        let pressed = context.input_mut(|input| {
            shortcuts.take(
                input,
                &[
                    ShortcutAction::ToggleClipping,
                    ShortcutAction::FocusOverlay,
                    ShortcutAction::NextPreviewBackground,
                    ShortcutAction::Compare,
                    ShortcutAction::CompareSideBySide,
                    ShortcutAction::CompareSplit,
                    ShortcutAction::CompareTopBottom,
                    ShortcutAction::NextRetouchSource,
                    ShortcutAction::NextCropOverlay,
                    ShortcutAction::TurnCropOverlay,
                    ShortcutAction::ShowHistory,
                    ShortcutAction::ShowInfo,
                    ShortcutAction::NewSnapshot,
                    ShortcutAction::FullScreen,
                ]
                .iter()
                .chain(browse)
                .copied()
                .collect::<Vec<_>>(),
                focus,
            )
        });
        match pressed {
            Some(ShortcutAction::ToggleClipping) => {
                let state = &mut app.preview.clipping;
                let show = !state.enabled();
                state.shadows = show;
                state.highlights = show;
            }
            Some(ShortcutAction::FocusOverlay) => {
                let shown = &mut app.preview.focus_overlay.shown;
                *shown = !*shown;
            }
            Some(ShortcutAction::NextPreviewBackground) => {
                app.set_preview_backdrop(app.preferences.preview_backdrop.next());
            }
            Some(ShortcutAction::ShowHistory) => {
                app.toggle_develop_side_panel(SidePanelTab::History);
            }
            Some(ShortcutAction::ShowInfo) => {
                app.toggle_develop_side_panel(SidePanelTab::Info);
            }
            Some(ShortcutAction::NewSnapshot) => {
                app.dispatch_action(AppAction::NewSnapshot);
            }
            Some(ShortcutAction::FullScreen) => app.toggle_full_screen(),
            // Like the Compare button, which needs a preview to compare.
            Some(ShortcutAction::Compare) if app.preview.gpu_pipeline.is_some() => {
                app.toggle_compare();
            }
            Some(ShortcutAction::CompareSideBySide) if app.preview.gpu_pipeline.is_some() => {
                app.toggle_compare_layout(
                    CompareLayout::SideBySide,
                    Some(CompareOrientation::LeftRight),
                );
            }
            Some(ShortcutAction::CompareSplit) if app.preview.gpu_pipeline.is_some() => {
                app.toggle_compare_layout(CompareLayout::Split, None);
            }
            Some(ShortcutAction::CompareTopBottom) if app.preview.gpu_pipeline.is_some() => {
                app.toggle_compare_layout(
                    CompareLayout::SideBySide,
                    Some(CompareOrientation::TopBottom),
                );
            }
            Some(ShortcutAction::NextRetouchSource)
                if app.ui.sidebar_tab == SidebarTab::Inpainting =>
            {
                app.switch_to_next_retouch_source(frame);
            }
            Some(ShortcutAction::NextCropOverlay) if app.ui.sidebar_tab == SidebarTab::Crop => {
                app.show_next_crop_overlay();
            }
            Some(ShortcutAction::TurnCropOverlay) if app.ui.sidebar_tab == SidebarTab::Crop => {
                app.turn_crop_overlay();
            }
            Some(ShortcutAction::PreviousPhoto) => open_adjacent_photo(context, app, false, frame),
            Some(ShortcutAction::NextPhoto) => open_adjacent_photo(context, app, true, frame),
            // After Develop's own keys, which a person may have bound to the
            // same press.
            None if Self::selects_photos(context, app) => {
                if let Some(action) = take_photo_key(context, app, focus) {
                    apply_library_action(context, app, frame, action);
                }
            }
            _ => {}
        }
    }

    /// Whether the filmstrip shows: in docked Develop while it is open.
    pub(crate) fn filmstrip_shown(ctx: &egui::Context, app: &CalibRawApp) -> bool {
        app.ui.active_tab == AppTab::Develop
            && app.develop_ui.filmstrip_open
            && !app.full_screen()
            && DevelopArrangement::current(app.caps(), ctx) == DevelopArrangement::Docked
    }

    /// Whether keys act on the photos selected in the filmstrip. A selection
    /// made in the library counts only while the filmstrip shows it.
    pub(crate) fn selects_photos(ctx: &egui::Context, app: &CalibRawApp) -> bool {
        app.library.selected_count() > 0 && Self::filmstrip_shown(ctx, app)
    }

    /// While the filmstrip shows, Shift with ← and → extends the selection,
    /// Select All selects every photo, though not in Retouch, where it is for
    /// the strokes, and Escape ends the selection, unless a tool on the photo
    /// ends with it. Returns whether a key was taken.
    fn handle_selection_keys(
        context: &egui::Context,
        app: &mut CalibRawApp,
        focus: KeyFocus,
    ) -> bool {
        if !Self::filmstrip_shown(context, app) {
            return false;
        }
        let shortcuts = &app.preferences.shortcuts;
        if app.ui.sidebar_tab != SidebarTab::Inpainting
            && context.input_mut(|input| shortcuts.consume(input, ShortcutAction::SelectAll, focus))
        {
            app.library.select_all();
            return true;
        }
        if focus == KeyFocus::Photo && !crate::ui::preview::arrows_pan_photo(context) {
            let extend = [(egui::Key::ArrowLeft, false), (egui::Key::ArrowRight, true)]
                .into_iter()
                .find(|(key, _)| {
                    context.input_mut(|input| input.consume_key(egui::Modifiers::SHIFT, *key))
                });
            if let Some((_, forward)) = extend {
                let open = shown_document_id(app);
                let end = app.library.extend_selection(open.as_ref(), forward);
                app.develop_ui.filmstrip_scroll.reveal = end;
                return true;
            }
        }
        let tool_ends = app.develop_ui.point_color.picker_active
            || app.develop_ui.mask_point_color.picker_active
            || app.ui.sidebar_tab == SidebarTab::Inpainting && !app.inpaint.draft.is_empty();
        let ends = app.library.is_selecting()
            && focus == KeyFocus::Photo
            && !tool_ends
            && context
                .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if ends {
            app.library.clear_selection();
        }
        ends
    }

    /// Select All selects the Retouch tool's strokes and Delete deletes the
    /// selected ones. Returns whether a key was taken.
    fn handle_stroke_keys(context: &egui::Context, app: &mut CalibRawApp, focus: KeyFocus) -> bool {
        // Full screen shows neither the history nor the strokes.
        if app.full_screen() || app.inpaint_processing() || app.inpaint_tool_strokes().is_empty() {
            return false;
        }
        let mut actions = vec![ShortcutAction::SelectAll];
        if !app.inpaint.selected_strokes.is_empty() {
            actions.push(ShortcutAction::Delete);
        }
        let shortcuts = &app.preferences.shortcuts;
        match context.input_mut(|input| shortcuts.take(input, &actions, focus)) {
            Some(ShortcutAction::SelectAll) => app.select_all_inpaint_strokes(),
            Some(ShortcutAction::Delete) => app.delete_selected_inpaint_strokes(),
            _ => return false,
        }
        true
    }

    /// Where the filmstrip toggle shows at the bottom right of the central
    /// `panel`.
    pub(crate) fn filmstrip_toggle_rect(panel: egui::Rect) -> egui::Rect {
        let size = moduwu_design::toolbar_icon_size();
        let margin = moduwu_design::SPACE_SM;
        egui::Rect::from_min_size(
            panel.right_bottom() - size - egui::vec2(margin, margin),
            size,
        )
    }

    /// Where Sort & filter shows at the bottom left of the central `panel`, or
    /// `None` while there is no filmstrip with photos to sort.
    pub(crate) fn filmstrip_filter_rect(
        ctx: &egui::Context,
        app: &CalibRawApp,
        panel: egui::Rect,
    ) -> Option<egui::Rect> {
        let toggle = Self::filmstrip_toggle_rect(panel);
        let margin = panel.right() - toggle.right();
        let left = egui::pos2(panel.left() + margin, toggle.top());
        (Self::filmstrip_shown(ctx, app) && app.library.has_photos())
            .then(|| egui::Rect::from_min_size(left, toggle.size()))
    }

    /// The controls on the filmstrip's edge, over the bottom corners of the
    /// photo `canvas`: a neutral toggle at the right that shows or hides the
    /// filmstrip, whether it is open or not, and the library's Sort & filter at
    /// the left while it shows.
    pub(crate) fn show_filmstrip_controls(
        ctx: &egui::Context,
        app: &mut CalibRawApp,
        canvas: egui::Rect,
    ) {
        let size = moduwu_design::toolbar_icon_size();
        if let Some(rect) = Self::filmstrip_filter_rect(ctx, app, canvas) {
            show_on_canvas(ctx, "develop-filmstrip-sort-filter", rect.min, |ui| {
                Library::show_filmstrip_sort_filter(ui, app, size);
            });
        }
        let origin = Self::filmstrip_toggle_rect(canvas).min;
        let open = app.develop_ui.filmstrip_open;
        show_on_canvas(ctx, "develop-filmstrip-toggle", origin, |ui| {
            if moduwu_design::neutral_icon_toggle_button(
                ui,
                crate::ui::icons::UiIcon::Filmstrip.glyph(),
                open,
                size,
                if open {
                    tr("Hide filmstrip")
                } else {
                    tr("Show filmstrip")
                },
            )
            .clicked()
            {
                app.set_develop_filmstrip_open(!open);
            }
        });
    }

    /// The library's bar for the photos selected in the filmstrip, over the
    /// bottom of the docked `canvas`, between what sits in its corners, or above
    /// that where the space between is too narrow.
    pub(crate) fn show_selection_bar(
        ui: &Ui,
        app: &mut CalibRawApp,
        frame: &eframe::Frame,
        canvas: egui::Rect,
    ) {
        /// The bar's height with its margins, in points, and the narrowest it
        /// gets beside a mask list.
        const ROOM: egui::Vec2 = egui::vec2(320.0, 72.0);
        let ctx = ui.ctx();
        if !Self::selects_photos(ctx, app) {
            return;
        }
        let toggle = Self::filmstrip_toggle_rect(canvas);
        let mut bounds = canvas.with_max_x(toggle.left());
        if let Some(filter) = Self::filmstrip_filter_rect(ctx, app, canvas) {
            bounds = bounds.with_min_x(filter.right());
        }
        if !selection_bar_fits(ui, app, bounds.width()) {
            bounds = canvas.with_max_y(toggle.top());
        }
        let list = crate::ui::preview::mask_list_rect(ctx)
            .filter(|list| list.bottom() > canvas.bottom() - ROOM.y);
        if let Some(list) = list {
            let beside = if list.center().x < canvas.center().x {
                bounds.with_min_x(list.right())
            } else {
                bounds.with_max_x(list.left())
            };
            if beside.width() >= ROOM.x {
                bounds = beside;
            }
        }
        let mut compare = None;
        let action = show_selection_action_bar(ctx, app, bounds, |ui, app, photo| {
            if let Some(action) = compare_row(ui, app, &photo.id) {
                compare = Some((action, photo.id.clone()));
            }
        });
        if let Some(action) = action {
            apply_library_action(ctx, app, frame, action);
        }
        if let Some((action, photo)) = compare {
            let index = app.library.filmstrip_index(&photo);
            if let Some(item) = index.and_then(|index| app.library.filmstrip_item(index)) {
                apply_filmstrip_compare(app, action, &item);
            }
        }
    }

    pub(crate) fn show_filmstrip(ui: &mut Ui, app: &mut CalibRawApp, frame: &eframe::Frame) {
        app.library.poll(ui.ctx());
        // Like the photo, the filmstrip is a key surface: the previous and
        // next photo keys browse it.
        let strip = ui.max_rect().intersect(ui.clip_rect());
        crate::ui::keyboard_focus::surface(
            ui,
            crate::ui::keyboard_focus::FocusRegion::Filmstrip,
            egui::Id::new("filmstrip-key-surface"),
            strip,
            tr("Filmstrip"),
        );
        // The filmstrip is the lower end of the canvas surface, whose frame
        // paints the backdrop around the thumbnails.
        egui::Frame::new()
            .inner_margin(egui::Margin {
                left: FILMSTRIP_SIDE_MARGIN - FILMSTRIP_RING_ROOM,
                right: FILMSTRIP_SIDE_MARGIN - FILMSTRIP_RING_ROOM,
                top: FILMSTRIP_TOP_MARGIN - FILMSTRIP_RING_ROOM,
                bottom: FILMSTRIP_BOTTOM_MARGIN - FILMSTRIP_RING_ROOM,
            })
            .show(ui, |ui| {
                ui.set_min_height(
                    filmstrip_card_height(ui.ctx()) + 2.0 * f32::from(FILMSTRIP_RING_ROOM),
                );
                show_filmstrip_contents(ui, app, frame);
            });
    }
}

/// What the filmstrip shows without photos: that the folder has none, or why
/// none match and the way out the library offers. `reading` says that photos
/// the filters cannot judge yet are being read.
fn show_filmstrip_without_photos(ui: &mut Ui, app: &mut CalibRawApp, reading: bool) {
    let text = |text: &str, ui: &Ui| {
        egui::RichText::new(text)
            .small()
            .color(ui.visuals().weak_text_color())
    };
    if !app.library.has_photos() {
        let message = text(tr("No photos in the active folder"), ui);
        ui.centered_and_justified(|ui| ui.label(message));
        return;
    }
    let message = text(
        if reading {
            tr("Loading photos…")
        } else if app.library.filters_wait_for_focus() {
            tr("The focus check continues in the Library")
        } else {
            tr("No matching photos")
        },
        ui,
    );
    let clear = tr("Clear search & filters");
    let gap = moduwu_design::SPACE_MD;
    let message_width = egui::WidgetText::from(message.clone())
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Extend),
            f32::INFINITY,
            egui::TextStyle::Small,
        )
        .size()
        .x
        .ceil();
    let clear_width = moduwu_design::labelled_icon_button_width(ui, clear);
    let strip = ui.available_rect_before_wrap();
    let width = (message_width + gap + clear_width).min(strip.width());
    let row = egui::Rect::from_center_size(strip.center(), egui::vec2(width, strip.height()));
    let mut row = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(row)
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    row.spacing_mut().item_spacing.x = gap;
    let clear = moduwu_design::large_labelled_icon_button(
        &mut row,
        moduwu_design::ButtonKind::Secondary,
        None,
        clear,
        Some(clear_width),
    );
    row.add(egui::Label::new(message).truncate());
    if clear.clicked() {
        app.library.clear_search_and_filters();
    }
}

fn show_filmstrip_contents(ui: &mut Ui, app: &mut CalibRawApp, frame: &eframe::Frame) {
    let reading = app.library.read_for_filters();
    let active_id = shown_document_id(app);
    let filmstrip = app.library.visible_entry_indices();
    app.library.retain_visible_selection(&filmstrip);
    // With nothing selected, a click opens a photo and the keys act on the open
    // one.
    if app.library.is_selecting() && app.library.selected_count() == 0 {
        app.library.clear_selection();
    }
    let count = filmstrip.len();
    if count == 0 {
        show_filmstrip_without_photos(ui, app, reading);
        return;
    }

    let card_height = filmstrip_card_height(ui.ctx());
    let mut tiles = TileSelection::in_filmstrip(ui.ctx(), app, active_id.clone());
    let reference = app
        .compare
        .reference()
        .map(|reference| reference.asset().clone());
    let mut open_asset = None;
    let mut library_action = None;
    let mut compare_action = None;
    let mut protected_indices = HashSet::new();
    let mut cards_width = 0.0;
    let filmstrip_cards = filmstrip
        .iter()
        .map(|&index| {
            // Every card keeps room for one column of badges.
            let width =
                (app.library.filmstrip_item_aspect(index) * card_height).max(MIN_BADGE_TILE_WIDTH);
            let card = (cards_width, width);
            cards_width += width + FILMSTRIP_GAP;
            card
        })
        .collect::<Vec<_>>();
    let ring_room = f32::from(FILMSTRIP_RING_ROOM);
    cards_width = (cards_width - FILMSTRIP_GAP).max(0.0) + 2.0 * ring_room;

    let position_of = |library: &LibraryState, photo: &LibraryAssetId| {
        let index = library.filmstrip_index(photo)?;
        filmstrip.binary_search(&index).ok()
    };
    let mut scroll = std::mem::take(&mut app.develop_ui.filmstrip_scroll);
    let kept_offset = scroll.offset_after_change(active_id.as_ref(), |photo| {
        let position = position_of(&app.library, photo)?;
        let (start, _) = filmstrip_cards[position];
        Some(FilmstripPlace { position, start })
    });
    let active_position = active_id
        .as_ref()
        .and_then(|id| Some((position_of(&app.library, id)?, id.clone())));
    if active_position.is_none() {
        // Hidden by the filters: centred once it shows again.
        scroll.centered = None;
    }
    let center_request = active_position.filter(|(_, id)| scroll.centered.as_ref() != Some(id));

    ui.scope(|ui| {
        ui.style_mut().always_scroll_the_only_direction = true;
        // A thin floating bar, so the thumbnails keep the strip's height;
        // the edge fade still shows that more photos follow. egui's own
        // fade stays off as the theme set it.
        let fade = ui.spacing().scroll.fade;
        ui.spacing_mut().scroll = egui::style::ScrollStyle {
            fade,
            ..egui::style::ScrollStyle::thin()
        };

        let mut scroll_area = egui::ScrollArea::horizontal();
        if let Some(offset) = kept_offset {
            scroll_area = scroll_area.horizontal_scroll_offset(offset);
        }
        let output = scroll_area
            .scroll_source(tiles.scroll_source())
            .wheel_scroll_multiplier(egui::vec2(1.35, 1.0))
            .id_salt("develop-filmstrip-scroll")
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
            .auto_shrink([false, false])
            .show_viewport_faded(ui, |ui, viewport| {
                let content_height = ui.available_height().max(card_height);
                let (content_rect, _) = ui.allocate_exact_size(
                    egui::vec2(cards_width.max(1.0), content_height),
                    Sense::hover(),
                );
                let items_left = content_rect.left() + ring_room;

                if let Some((position, id)) = center_request.as_ref() {
                    let index = filmstrip[*position];
                    let (offset, width) = filmstrip_cards[*position];
                    let x = items_left + offset;
                    let y = content_rect.center().y - card_height * 0.5;
                    let active_rect =
                        egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(width, card_height));
                    ui.scroll_to_rect(active_rect, Some(egui::Align::Center));
                    scroll.centered = Some(id.clone());
                    protected_indices.insert(index);
                    app.library.touch_and_request_thumbnail(index, ui.ctx());
                    ui.ctx().request_repaint();
                }

                let revealed = scroll.reveal.take();
                if let Some(position) = revealed.and_then(|photo| position_of(&app.library, &photo))
                {
                    let (offset, width) = filmstrip_cards[position];
                    let card = egui::Rect::from_min_size(
                        egui::pos2(items_left + offset, content_rect.top()),
                        egui::vec2(width, card_height),
                    );
                    // With a part of the next one, where more follow.
                    let reveal = card.expand2(egui::vec2(FILMSTRIP_OPEN_PHOTO_MARGIN, 0.0));
                    ui.scroll_to_rect(reveal, None);
                }

                let items_origin_in_content = items_left - ui.max_rect().left();
                let preload = viewport.expand(FILMSTRIP_PRELOAD_POINTS);
                let relative_left =
                    (preload.left() - items_origin_in_content).clamp(0.0, cards_width.max(0.0));
                let relative_right =
                    (preload.right() - items_origin_in_content).clamp(0.0, cards_width.max(0.0));
                let first = filmstrip_cards.partition_point(|(offset, width)| {
                    offset + width + FILMSTRIP_GAP < relative_left
                });
                let last = filmstrip_cards
                    .partition_point(|(offset, _)| *offset <= relative_right)
                    .min(count);

                for (position, &(offset, width)) in
                    filmstrip_cards.iter().enumerate().take(last).skip(first)
                {
                    let index = filmstrip[position];
                    protected_indices.insert(index);
                    app.library.touch_and_request_thumbnail(index, ui.ctx());
                    let Some(item) = app.library.filmstrip_item(index) else {
                        continue;
                    };

                    let x = items_left + offset;
                    let y = content_rect.center().y - card_height * 0.5;
                    let rect =
                        egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(width, card_height));
                    let active = active_id.as_ref() == Some(&item.asset.id);
                    if viewport.x_range().intersects(egui::Rangef::new(
                        items_origin_in_content + offset,
                        items_origin_in_content + offset + width,
                    )) {
                        let place = FilmstripPlace {
                            position,
                            start: offset,
                        };
                        scroll.in_view.push((item.asset.id.clone(), place));
                    }
                    let reference = reference.as_ref() == Some(&item.asset.id);
                    let selected = app.library.is_selected(&item.asset.id);
                    let shown = ShownAs {
                        open: active,
                        reference,
                        selected: tiles.selecting().then_some(selected),
                        check: tiles.check_rect(ui, rect),
                        pointed_at: tiles.hovers(ui, rect),
                        always_name: app.preferences.always_show_thumbnail_details,
                    };
                    let mut response = filmstrip_thumbnail(ui, &item, rect, &shown);
                    let opens = tiles.interact(
                        ui,
                        &mut app.library,
                        index,
                        rect,
                        &mut response,
                        &filmstrip,
                    );
                    if opens && !active {
                        open_asset = Some(item.asset.clone());
                    }

                    let action = tiles.menu(app, &response, index, |ui, app| {
                        if let Some(action) = compare_row(ui, app, &item.asset.id) {
                            compare_action = Some((action, item.clone()));
                        }
                    });
                    if let Some(action) = action {
                        library_action = Some(action);
                    }
                }
                tiles.finish(ui, &mut app.library, &filmstrip);
            });
        scroll.offset = output.state.offset.x;
        scroll.width = output.inner_rect.width();
    });
    app.develop_ui.filmstrip_scroll = scroll;

    app.library.evict_old_textures(&protected_indices);

    if let Some(action) = library_action {
        apply_library_action(ui.ctx(), app, frame, action);
    }
    if let Some((action, item)) = compare_action {
        apply_filmstrip_compare(app, action, &item);
    }
    if let Some(asset) = open_asset {
        open_library_asset(ui.ctx(), app, asset, frame);
    }
}

/// Shows a button over the photo, at `origin`, on the panels' fill.
fn show_on_canvas(ctx: &egui::Context, id: &str, origin: egui::Pos2, add: impl FnOnce(&mut Ui)) {
    egui::Area::new(egui::Id::new(id))
        .order(egui::Order::Middle)
        .fixed_pos(origin)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(ui.visuals().panel_fill)
                .corner_radius(moduwu_design::Metrics::of(ui.ctx()).control_radius())
                .show(ui, add);
        });
}

/// The row under a photo's menu that compares the open photo with `photo`, or
/// stops that.
fn compare_row(ui: &mut Ui, app: &CalibRawApp, photo: &LibraryAssetId) -> Option<FilmstripCompare> {
    ui.separator();
    let reference = app
        .compare
        .reference()
        .is_some_and(|reference| reference.asset() == photo);
    filmstrip_compare_item(ui, reference, app.preview.gpu_pipeline.is_some())
}

/// How a filmstrip thumbnail shows its photo.
struct ShownAs {
    /// The photo is the one Develop shows.
    open: bool,
    /// Compare compares with the photo.
    reference: bool,
    /// `None` while browsing.
    selected: Option<bool>,
    /// Where its check circle shows, if it does.
    check: Option<egui::Rect>,
    /// A pointer is over the thumbnail, also on its check circle.
    pointed_at: bool,
    always_name: bool,
}

fn filmstrip_thumbnail(
    ui: &mut Ui,
    item: &FilmstripItem,
    rect: egui::Rect,
    shown: &ShownAs,
) -> egui::Response {
    let response = ui.interact(
        rect,
        ui.make_persistent_id(("develop-filmstrip-thumbnail", &item.asset.id)),
        Sense::click(),
    );
    let name = photo_name(&item.asset.locator);
    response.widget_info(|| thumbnail_info(&name, shown.selected));
    let selected = shown.selected == Some(true);
    let hovered = shown.pointed_at || response.hovered();
    let painter = ui.painter_at(rect);
    let card_radius = FILMSTRIP_THUMBNAIL_RADIUS;
    let photo_rect = rect;
    let format_label = crate::ui::library::rendered_format_label(&item.asset.display_name);

    if let Some(texture) = item.texture.as_ref() {
        painter.add(
            egui::epaint::RectShape::filled(photo_rect, card_radius, Color32::WHITE).with_texture(
                texture.id(),
                cover_uv(item.thumbnail_size, photo_rect.size()),
            ),
        );
    } else {
        painter.rect_filled(photo_rect, card_radius, ui.visuals().extreme_bg_color);
        crate::ui::components::loading_wave::paint_loading_wave(ui, photo_rect, card_radius);
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            format_label.unwrap_or("RAW"),
            FontId::proportional(11.0),
            ui.visuals().weak_text_color(),
        );
    }

    // The other photos dim slightly, so the open one stands out.
    if !shown.open && !selected && !hovered {
        painter.rect_filled(photo_rect, card_radius, Color32::from_black_alpha(80));
    }

    filmstrip_name_hover_overlay(ui, &response, rect, &name, hovered || shown.always_name);
    let label = item.asset.metadata.review.label;
    paint_label_strip(&painter, rect, card_radius, label);
    let response = response.on_hover_text(name);
    // In priority order: the Compare reference, the edit mark, the copy's
    // number, then the review badges. The file format shows in the name strip instead.
    let mut badges = BadgeSlots::new(rect);
    if let Some(check) = shown.check {
        badges.reserve(check);
    }
    if shown.reference {
        paint_reference_badge(ui, &mut badges);
    }
    paint_edit_badge(
        ui,
        &mut badges,
        EditBadge {
            edited: item.asset.metadata.edited,
            stale: item.developed_thumbnail_pending,
        },
    );
    paint_copy_badge(ui, &mut badges, item.asset.virtual_copy());
    if !hovered {
        paint_review_badge(ui, &mut badges, item.asset.metadata.review);
    }

    paint_thumbnail_selection(ui, rect, card_radius, selected, false);
    if shown.open {
        // A 2 point gap, then a 3 point ring in the selection colour, so the
        // selection shows over photos of any colour.
        ui.painter().rect_stroke(
            rect.expand(5.0),
            card_radius + 5.0,
            Stroke::new(3.0, moduwu_design::selection_outline(ui.visuals())),
            StrokeKind::Inside,
        );
    }

    response
}

/// Marks the photo Compare compares with: its icon on a badge in the
/// thumbnail's upper left corner.
fn paint_reference_badge(ui: &Ui, badges: &mut BadgeSlots) {
    if let Some(slot) = badges.place(Corner::TopLeft, BADGE_EDGE) {
        paint_glyph_badge(ui.painter(), slot, crate::ui::compare::REFERENCE_ICON);
    }
}

/// While `shown`, the name of a thumbnail's photo runs along a dark strip at
/// its lower edge, ellipsized to fit; the tooltip has it whole.
fn filmstrip_name_hover_overlay(
    ui: &Ui,
    response: &egui::Response,
    rect: egui::Rect,
    name: &str,
    shown: bool,
) {
    let hover_progress = ui.ctx().animate_bool_with_time_and_easing(
        response.id.with("overlay"),
        shown,
        crate::ui::guide::motion::seconds(ui.ctx(), FILMSTRIP_HOVER_ANIMATION_SECONDS),
        egui::emath::easing::cubic_out,
    );
    if hover_progress <= 0.0 {
        return;
    }

    let painter = ui.painter_at(rect);
    let strip = egui::Rect::from_min_max(
        egui::pos2(rect.left(), rect.bottom() - FILMSTRIP_NAME_STRIP_HEIGHT),
        rect.max,
    );
    let alpha = |full: u8| (f32::from(full) * hover_progress).round() as u8;
    painter.rect_filled(
        strip,
        egui::CornerRadius {
            nw: 0,
            ne: 0,
            sw: FILMSTRIP_THUMBNAIL_RADIUS as u8,
            se: FILMSTRIP_THUMBNAIL_RADIUS as u8,
        },
        Color32::from_black_alpha(alpha(FILMSTRIP_NAME_STRIP_ALPHA)),
    );
    let text_color = Color32::from_white_alpha(alpha(255));
    let mut job = egui::text::LayoutJob::simple_singleline(
        name.to_owned(),
        FontId::proportional(FILMSTRIP_NAME_SIZE),
        text_color,
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(
        (strip.width() - 2.0 * FILMSTRIP_NAME_PADDING).max(1.0),
    );
    job.halign = egui::Align::Center;
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    painter.galley(
        egui::pos2(strip.center().x, strip.center().y - galley.size().y * 0.5),
        galley,
        text_color,
    );
}

fn cover_uv(source_size: Option<[u32; 2]>, target_size: egui::Vec2) -> egui::Rect {
    let Some([width, height]) = source_size.filter(|[width, height]| *width > 0 && *height > 0)
    else {
        return egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
    };
    let source_aspect = width as f32 / height as f32;
    let target_aspect = target_size.x / target_size.y.max(1.0);
    if source_aspect > target_aspect {
        let visible = (target_aspect / source_aspect).clamp(0.0, 1.0);
        let inset = (1.0 - visible) * 0.5;
        egui::Rect::from_min_max(egui::pos2(inset, 0.0), egui::pos2(1.0 - inset, 1.0))
    } else {
        let visible = (source_aspect / target_aspect).clamp(0.0, 1.0);
        let inset = (1.0 - visible) * 0.5;
        egui::Rect::from_min_max(egui::pos2(0.0, inset), egui::pos2(1.0, 1.0 - inset))
    }
}
