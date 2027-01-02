use super::focus::{FocusVerdict, SOFT_ICON};
use super::*;
use crate::i18n::{tr, tr_fmt};
use crate::sidecar::{ColorLabel, PhotoFlag};
use crate::ui::guide::{anchors, Anchor};
use egui_phosphor::bold;
use moduwu_design::{MenuItem, ScrollFade};

mod capture;
pub(super) use capture::Equipment;
use capture::{name_label, CaptureFilter, NameChoices, FOCAL_LENGTH_RANGES, ISO_RANGES};

/// An empty selection means all values; choices within a group are combined with OR.
/// The groups and the filename search are combined with AND.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct LibraryPhotoFilter {
    ratings: [bool; 6],
    /// In the order of `flag_labels`: picked, unflagged, rejected.
    flags: [bool; 3],
    /// In the order of `label_choices`: the colors, then no label.
    labels: [bool; 6],
    /// In the order of `edit_labels`: edited, unedited.
    edits: [bool; 2],
    capture: CaptureFilter,
    /// Only photos marked possibly soft.
    possibly_soft: bool,
}

impl LibraryPhotoFilter {
    pub(super) fn active(&self) -> bool {
        any_selected(&self.ratings)
            || any_selected(&self.flags)
            || any_selected(&self.labels)
            || any_selected(&self.edits)
            || self.capture.active()
            || self.possibly_soft
    }

    /// Whether the photos' focus decides what is shown.
    pub(super) fn possibly_soft(&self) -> bool {
        self.possibly_soft
    }

    /// A photo whose rating is still to be read matches no choice of ratings,
    /// flags or labels, so that no action meant for unrated photos reaches it.
    pub(super) fn matches(
        &self,
        photo: &LibraryAssetMetadata,
        focus: Option<FocusVerdict>,
    ) -> bool {
        let by_review =
            any_selected(&self.ratings) || any_selected(&self.flags) || any_selected(&self.labels);
        if by_review && photo.review_unread {
            return false;
        }
        let flag = match photo.review.flag {
            PhotoFlag::Picked => 0,
            PhotoFlag::Unflagged => 1,
            PhotoFlag::Rejected => 2,
        };
        let label = ColorLabel::COLORS
            .iter()
            .position(|label| *label == photo.review.label)
            .unwrap_or(ColorLabel::COLORS.len());
        let edit = if photo.edited { 0 } else { 1 };
        allows(&self.ratings, usize::from(photo.review.rating.min(5)))
            && allows(&self.flags, flag)
            && allows(&self.labels, label)
            && allows(&self.edits, edit)
            && self.capture.matches(photo)
            && (!self.possibly_soft || focus == Some(FocusVerdict::PossiblySoft))
    }

    /// Whether the filter judges `photo` by something the scan left unread.
    pub(super) fn waits_for(&self, photo: &LibraryAssetMetadata) -> bool {
        let by_review =
            any_selected(&self.ratings) || any_selected(&self.flags) || any_selected(&self.labels);
        by_review && (photo.review_unread || photo.sidecar_unread)
            || any_selected(&self.edits) && photo.sidecar_unread
            || self.capture.active() && photo.dimensions_hint.is_none()
    }

    /// The ratings the filter shows, such as "5★, 4★", or `None` for all.
    fn rating_summary(&self) -> Option<String> {
        let labels = (0..=5).rev().map(|rating| {
            let label = match rating {
                0 => tr("unrated").to_owned(),
                _ => format!("{rating}★"),
            };
            (rating, label)
        });
        chosen_labels(&self.ratings, labels)
    }

    /// The flags the filter shows, such as "Pick, Reject", or `None` for all.
    fn flag_summary(&self) -> Option<String> {
        chosen_labels(&self.flags, flag_labels().into_iter().enumerate())
    }

    /// The color labels the filter shows, such as "Red, Green", or `None` for
    /// all.
    fn label_summary(&self) -> Option<String> {
        chosen_labels(&self.labels, label_choices().into_iter().enumerate())
    }

    /// The edit states the filter shows, such as "Edited", or `None` for all.
    fn edit_summary(&self) -> Option<String> {
        chosen_labels(&self.edits, edit_labels().into_iter().enumerate())
    }

    /// The ISO ranges the filter shows, such as "200–399", or `None` for all.
    fn iso_summary(&self) -> Option<String> {
        chosen_labels(
            &self.capture.iso,
            ISO_RANGES.labels().into_iter().enumerate(),
        )
    }

    /// The focal lengths the filter shows, such as "35–69 mm", or `None` for
    /// all.
    fn focal_length_summary(&self) -> Option<String> {
        chosen_labels(
            &self.capture.focal_length,
            FOCAL_LENGTH_RANGES.labels().into_iter().enumerate(),
        )
    }

    pub(super) fn summary(&self) -> String {
        // A range or a name alone does not say what it is of.
        let named = |name: &str, summary: Option<String>| {
            summary.map(|summary| format!("{name}: {summary}"))
        };
        [
            self.rating_summary(),
            self.flag_summary(),
            named(tr("Color label"), self.label_summary()),
            self.edit_summary(),
            named(tr("Camera"), self.capture.cameras.summary()),
            named(tr("Lens"), self.capture.lenses.summary()),
            named(tr("ISO"), self.iso_summary()),
            named(tr("Focal length"), self.focal_length_summary()),
            self.possibly_soft
                .then(|| FocusVerdict::PossiblySoft.label().to_owned()),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
    }
}

/// The flag filter's labels, in the order of `LibraryPhotoFilter::flags`.
fn flag_labels() -> [String; 3] {
    [tr("Pick"), tr("Unflagged"), tr("Reject")].map(str::to_owned)
}

/// The color label filter's choices, in the order of
/// `LibraryPhotoFilter::labels`.
fn label_choices() -> [String; 6] {
    let mut choices = [ColorLabel::None; 6];
    choices[..ColorLabel::COLORS.len()].copy_from_slice(&ColorLabel::COLORS);
    choices.map(|label| super::review::color_label_name(label).to_owned())
}

/// The edit filter's labels, in the order of `LibraryPhotoFilter::edits`.
fn edit_labels() -> [String; 2] {
    [tr("Edited"), tr("Unedited")].map(str::to_owned)
}

fn any_selected(choices: &[bool]) -> bool {
    choices.iter().any(|selected| *selected)
}

/// Whether a filter with these `choices` shows photos of the one numbered
/// `choice`.
fn allows(choices: &[bool], choice: usize) -> bool {
    !any_selected(choices) || choices[choice]
}

/// The labels of the selected `choices`, out of each choice's number and
/// label, or `None` when none is.
fn chosen_labels(
    choices: &[bool],
    labels: impl IntoIterator<Item = (usize, String)>,
) -> Option<String> {
    any_selected(choices).then(|| {
        labels
            .into_iter()
            .filter(|(choice, _)| choices[*choice])
            .map(|(_, label)| label)
            .collect::<Vec<_>>()
            .join(", ")
    })
}

/// The icon of what a sort key sorts by.
fn sort_key_icon(key: LibrarySortKey) -> &'static str {
    match key {
        LibrarySortKey::Date => bold::CALENDAR_BLANK,
        LibrarySortKey::Name => bold::TEXT_AA,
        LibrarySortKey::Size => bold::FILE,
        LibrarySortKey::Rating => bold::STAR,
        LibrarySortKey::Flag => bold::FLAG,
        LibrarySortKey::Edits => bold::SLIDERS_HORIZONTAL,
    }
}

/// Sort & filter, laid out like the other menus and the same on every
/// platform: what to sort by as a list that closes the menu once a choice is
/// made, and the direction as a switch below it; the RAW + JPEG switch; the
/// rating, flag, label, edit and capture filters, whose lists stay open for
/// several choices; Clear filters, which clears the filename search too where
/// its field does not show; and, where the header has no room for the View menu,
/// its options. Only a list closes the menu, so a sheet gets a close button.
fn sort_filter_menu(
    ui: &mut Ui,
    library: &LibraryState,
    choices: &mut SortFilterChoices,
    place: SortFilterPlace,
) {
    let SortFilterChoices {
        sort,
        filter,
        stack_raw_companions,
        view,
        lists_equipment,
        clear,
    } = choices;
    moduwu_design::menu_title_with_close(ui, tr("Sort & filter"));
    let sort_icon = match sort.direction {
        LibrarySortDirection::Ascending => bold::SORT_ASCENDING,
        LibrarySortDirection::Descending => bold::SORT_DESCENDING,
    };
    let sort_item = MenuItem::new(tr("Sort by"))
        .icon(sort_icon)
        .value(sort.key.label());
    moduwu_design::submenu(ui, sort_item, |ui| {
        for key in LibrarySortKey::ALL {
            let item = MenuItem::new(key.label())
                .icon(sort_key_icon(key))
                .selected(sort.key == key);
            if ui.add(item).clicked() {
                if sort.key != key {
                    *sort = LibrarySortOrder::by(key);
                }
                ui.close();
            }
        }
    });
    // The key's usual order on the left, its reverse on the right.
    let usual = sort.key.usual_direction();
    let reversed = match usual {
        LibrarySortDirection::Ascending => LibrarySortDirection::Descending,
        LibrarySortDirection::Descending => LibrarySortDirection::Ascending,
    };
    ui.add_space(moduwu_design::SPACE_XS);
    let width = menu_choice_width(ui);
    moduwu_design::segmented_control(
        ui,
        &mut sort.direction,
        &[
            (usual, sort.key.direction_label(usual)),
            (reversed, sort.key.direction_label(reversed)),
        ],
        width,
    );
    moduwu_design::menu_checkbox_item_with_icon(
        ui,
        stack_raw_companions,
        bold::STACK,
        tr("Show only the RAW"),
    )
    .on_hover_text(tr(
        "Cameras shooting RAW+JPEG save both files. Show each pair once, \
             as the RAW, and hide the JPEG with the same name.",
    ));

    ui.separator();
    let filter_item = |label, icon, summary: Option<String>| {
        let summary = summary.unwrap_or_else(|| tr("All").to_owned());
        MenuItem::new(label).icon(icon).value(summary)
    };
    let item = filter_item(tr("Rating"), bold::STAR, filter.rating_summary());
    moduwu_design::submenu(ui, item, |ui| rating_filter_menu(ui, sort, filter));
    let item = filter_item(tr("Flag"), bold::FLAG, filter.flag_summary());
    moduwu_design::submenu(ui, item, |ui| flag_filter_menu(ui, sort, filter));
    let item = filter_item(tr("Color label"), bold::TAG, filter.label_summary());
    // Unlike ratings and flags, choosing one of the others does not sort by
    // it: the photos shown then all share it.
    moduwu_design::submenu(ui, item, |ui| {
        choice_rows(
            ui,
            &mut filter.labels,
            label_choices().into_iter().enumerate(),
        );
    });
    let item = filter_item(tr("Edits"), bold::SLIDERS_HORIZONTAL, filter.edit_summary());
    moduwu_design::submenu(ui, item, |ui| {
        choice_rows(ui, &mut filter.edits, edit_labels().into_iter().enumerate());
    });
    let CaptureFilter {
        cameras, lenses, ..
    } = &mut filter.capture;
    for (label, icon, equipment, choices) in [
        (tr("Camera"), bold::CAMERA, Equipment::Camera, cameras),
        (tr("Lens"), bold::APERTURE, Equipment::Lens, lenses),
    ] {
        let item = filter_item(label, icon, choices.short_summary());
        moduwu_design::submenu(ui, item, |ui| {
            *lists_equipment = true;
            name_filter_menu(ui, choices, library.equipment_names(equipment));
            if library.equipment_unread() {
                menu_note(ui, tr("Loading photos…"));
            }
        });
    }
    let item = filter_item(tr("ISO"), bold::SUN, filter.iso_summary());
    moduwu_design::submenu(ui, item, |ui| {
        choice_rows(
            ui,
            &mut filter.capture.iso,
            ISO_RANGES.labels().into_iter().enumerate(),
        );
    });
    let item = filter_item(
        tr("Focal length"),
        bold::RULER,
        filter.focal_length_summary(),
    );
    moduwu_design::submenu(ui, item, |ui| {
        choice_rows(
            ui,
            &mut filter.capture.focal_length,
            FOCAL_LENGTH_RANGES.labels().into_iter().enumerate(),
        );
    });
    moduwu_design::menu_checkbox_item_with_icon(
        ui,
        &mut filter.possibly_soft,
        SOFT_ICON,
        FocusVerdict::PossiblySoft.label(),
    )
    .on_hover_text(tr(
        "Shows photos that are softer than the best of their burst, or not sharp anywhere. \
             Photos appear as they are checked.",
    ));
    if place.in_filmstrip() && library.filters_wait_for_focus() {
        menu_note(ui, tr("The focus check continues in the Library"));
    }
    let searches = place.in_filmstrip() && library.search_active();
    let clear_item = MenuItem::new(if searches {
        tr("Clear search & filters")
    } else {
        tr("Clear filters")
    })
    .icon(bold::ARROW_COUNTER_CLOCKWISE);
    *clear = ui
        .add_enabled(filter.active() || searches, clear_item)
        .clicked();
    if matches!(place, SortFilterPlace::NarrowLibrary) {
        ui.separator();
        view_menu_items(ui, view);
    }
}

/// How wide a menu's segmented choices are in a popup; a sheet gives them
/// its own width.
const MENU_CHOICE_WIDTH: f32 = 320.0;

fn menu_choice_width(ui: &Ui) -> f32 {
    if moduwu_design::menu_sheet_open(ui.ctx()) {
        ui.available_width().max(1.0)
    } else {
        MENU_CHOICE_WIDTH
    }
}

/// The View menu's options, each a segmented control like the app's tabs
/// under a static label. Choosing keeps the menu open, so several options can
/// be changed at once.
fn view_menu_items(ui: &mut Ui, view: &mut LibraryView) {
    let width = menu_choice_width(ui);
    let sizes = LibraryThumbnailSize::ALL.map(|size| (size, size.label()));
    view_choice(
        ui,
        tr("Thumbnail size"),
        &mut view.thumbnail_size,
        &sizes,
        width,
    );
    view_choice(
        ui,
        tr("Thumbnail shape"),
        &mut view.square_thumbnails,
        &[(false, tr("Original")), (true, tr("Square"))],
        width,
    );
    view_choice(
        ui,
        tr("Folders"),
        &mut view.include_subfolders,
        &[(false, tr("This folder")), (true, tr("Include subfolders"))],
        width,
    );
    ui.add_space(moduwu_design::SPACE_XS);
    moduwu_design::menu_checkbox_item_with_icon(
        ui,
        &mut view.focus_crops,
        FOCUS_ICON,
        tr("Focus crops"),
    )
    .on_hover_text(tr("Show each photo at 100% where the camera focused"));
}

fn view_choice<T: PartialEq + Copy>(
    ui: &mut Ui,
    heading: &str,
    value: &mut T,
    options: &[(T, &str)],
    width: f32,
) {
    ui.add_space(moduwu_design::SPACE_XS);
    // Normal text, as `form_row` labels its segmented controls.
    ui.label(heading);
    moduwu_design::segmented_control(ui, value, options, width);
}

/// The header's View menu, where it has room for one: a button as tall as
/// the filename search beside it.
pub(super) fn view_popup(ui: &mut Ui, view: &mut LibraryView) {
    let response = moduwu_design::large_labelled_icon_button(
        ui,
        moduwu_design::ButtonKind::Secondary,
        Some(moduwu_design::Icon::Grid),
        tr("Size"),
        None,
    );
    anchors::mark(ui, Anchor::LibraryFind, response.rect);
    moduwu_design::dropdown_menu(&response, |ui| {
        moduwu_design::menu_title_with_close(ui, tr("Size"));
        view_menu_items(ui, view);
    });
}

/// "All", then a row for each choice's number and label; several can be
/// chosen.
fn choice_rows(
    ui: &mut Ui,
    choices: &mut [bool],
    labels: impl IntoIterator<Item = (usize, String)>,
) {
    if all_row(ui, any_selected(choices)) {
        choices.fill(false);
    }
    for (choice, label) in labels {
        let selected = &mut choices[choice];
        if ui.add(MenuItem::new(label).selected(*selected)).clicked() {
            *selected = !*selected;
        }
    }
}

/// The row that shows every photo again, checked while nothing is `chosen`.
/// Returns whether it was clicked.
fn all_row(ui: &mut Ui, chosen: bool) -> bool {
    ui.add(MenuItem::new(tr("All")).selected(!chosen)).clicked()
}

/// The ratings to show; several can be chosen. The first one chosen sorts by
/// rating, unless the photos already are.
fn rating_filter_menu(ui: &mut Ui, sort: &mut LibrarySortOrder, filter: &mut LibraryPhotoFilter) {
    let had_ratings = any_selected(&filter.ratings);
    let labels = (0..=5).rev().map(|rating| {
        let label = match rating {
            0 => tr("Unrated").to_owned(),
            1 => tr("1 star").to_owned(),
            _ => tr_fmt("{rating} stars", &[("rating", &rating)]),
        };
        (rating, label)
    });
    choice_rows(ui, &mut filter.ratings, labels);
    if !had_ratings && any_selected(&filter.ratings) && sort.key != LibrarySortKey::Rating {
        *sort = LibrarySortOrder::by(LibrarySortKey::Rating);
    }
}

/// The flags to show; several can be chosen. The first one chosen sorts by
/// flag, unless the photos are sorted by rating or flag already.
fn flag_filter_menu(ui: &mut Ui, sort: &mut LibrarySortOrder, filter: &mut LibraryPhotoFilter) {
    let had_flags = any_selected(&filter.flags);
    choice_rows(ui, &mut filter.flags, flag_labels().into_iter().enumerate());
    if !had_flags
        && any_selected(&filter.flags)
        && !any_selected(&filter.ratings)
        && sort.key != LibrarySortKey::Flag
    {
        *sort = LibrarySortOrder::by(LibrarySortKey::Flag);
    }
}

/// The tallest a popup's list of cameras or lenses grows before it scrolls.
const NAME_LIST_HEIGHT: f32 = 320.0;

/// "All", then the cameras or lenses in the library, which `names` lists;
/// several can be chosen.
fn name_filter_menu(ui: &mut Ui, choices: &mut NameChoices, names: BTreeSet<Option<String>>) {
    if all_row(ui, choices.any()) {
        choices.clear();
    }
    let offered = choices.offered(names);
    let rows = |ui: &mut Ui| {
        for name in offered {
            let item = MenuItem::new(name_label(&name)).selected(choices.has(&name));
            if ui.add(item).clicked() {
                choices.toggle(name);
            }
        }
    };
    // A sheet scrolls by itself.
    if moduwu_design::menu_sheet_open(ui.ctx()) {
        rows(ui);
    } else {
        egui::ScrollArea::vertical()
            .max_height(NAME_LIST_HEIGHT)
            .show(ui, rows);
    }
}

/// A small line under the menu row that it is about.
fn menu_note(ui: &mut Ui, text: &str) {
    ui.add_space(moduwu_design::SPACE_XXS);
    ui.horizontal(|ui| {
        ui.add_space(moduwu_design::SPACE_SM);
        ui.weak(egui::RichText::new(text).small());
    });
}

/// Marks the filmstrip's button while a filter is active. Its fill alone would
/// look like that of the filmstrip's toggle, which is on too.
fn paint_filter_dot(ui: &Ui, button: egui::Rect) {
    const RADIUS: f32 = 3.0;
    let center = button.right_top() + egui::vec2(-2.0 * RADIUS, 2.0 * RADIUS);
    ui.painter()
        .circle_filled(center, RADIUS, ui.visuals().strong_text_color());
}

/// Where Sort & filter shows. Its button is selected while a filter is active.
#[derive(Clone, Copy)]
pub(super) enum SortFilterPlace {
    /// The icon and label, as tall as the filename search beside it.
    Header,
    /// The icon alone, as tall, for a narrow library whose menu also holds the
    /// View options.
    NarrowLibrary,
    /// The icon alone, in this size, for Develop's filmstrip. The library's
    /// filename search shows nowhere there, so it counts as a filter.
    Filmstrip(egui::Vec2),
}

impl SortFilterPlace {
    const fn in_filmstrip(self) -> bool {
        matches!(self, Self::Filmstrip(_))
    }
}

/// What Sort & filter shows and changes.
pub(super) struct SortFilterChoices {
    pub(super) sort: LibrarySortOrder,
    pub(super) filter: LibraryPhotoFilter,
    pub(super) stack_raw_companions: bool,
    pub(super) view: LibraryView,
    /// The cameras or lenses were listed.
    pub(super) lists_equipment: bool,
    /// Clear filters was chosen.
    pub(super) clear: bool,
}

pub(super) fn sort_filter_popup(
    ui: &mut Ui,
    library: &LibraryState,
    choices: &mut SortFilterChoices,
    place: SortFilterPlace,
) {
    let name = tr("Sort & filter");
    let icon = moduwu_design::Icon::Sliders;
    let searches = place.in_filmstrip() && library.search_active();
    let active = choices.filter.active() || searches;
    let kind = if active {
        moduwu_design::ButtonKind::Selected
    } else {
        moduwu_design::ButtonKind::Secondary
    };
    let response = match place {
        SortFilterPlace::Header => {
            moduwu_design::large_labelled_icon_button(ui, kind, Some(icon), name, None)
        }
        SortFilterPlace::NarrowLibrary => moduwu_design::large_icon_button(ui, kind, icon, name),
        SortFilterPlace::Filmstrip(size) => {
            let button = moduwu_design::ghost_icon_toggle_button(ui, icon, active, size, name);
            if active {
                paint_filter_dot(ui, button.rect);
            }
            button
        }
    };
    let mut shown = choices.sort.label();
    if choices.filter.active() {
        shown = format!("{shown} · {}", choices.filter.summary());
    }
    if searches {
        let query = library.search_query.trim();
        shown = format!("{shown} · {}: {query}", tr("Search filenames"));
    }
    let response = response.on_hover_text(shown);
    if !place.in_filmstrip() {
        anchors::mark(ui, Anchor::LibraryFind, response.rect);
        anchors::mark(ui, Anchor::LibraryFilter, response.rect);
    }
    moduwu_design::dropdown_menu(&response, |ui| {
        let mut menu = |ui: &mut Ui| {
            sort_filter_menu(ui, library, choices, place);
        };
        // A sheet scrolls by itself; a popup would run out of a low window.
        if moduwu_design::menu_sheet_open(ui.ctx()) {
            menu(ui);
        } else {
            let height = ui.ctx().content_rect().height() - 2.0 * moduwu_design::SPACE_LG;
            // egui gives a popup's contents 400 points of height, which the
            // minimum lifts to what the window has room for.
            egui::ScrollArea::vertical()
                .max_height(height)
                .min_scrolled_height(height)
                .show_faded(ui, menu);
        }
    });
}
