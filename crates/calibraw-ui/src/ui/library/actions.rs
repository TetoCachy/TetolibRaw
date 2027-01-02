use super::*;
use crate::app::AppTab;
use crate::export_folders::PublishedExportLocation;
use crate::i18n::{tr, tr_fmt};
use crate::photo_label::photo_name;
use crate::pipeline::{FilmSource, FilmStock};
use crate::ui::develop::{open_library_asset, review_then_move_on};
use crate::ui::guide::{anchors, Anchor};
use egui_phosphor::bold;
use moduwu_design::{ButtonKind, Icon, MenuItem};

const SELECTION_BAR_COUNT_LABEL_BREAKPOINT: f32 = 360.0;

#[derive(Clone, Debug)]
pub(crate) enum LibraryAction {
    Review(Vec<LibraryAsset>, super::review::ReviewChange),
    Export(Vec<LibraryAsset>),
    EditIn(LibraryAsset, crate::edit_in::EditInTarget),
    Merge(super::MergeKind, Vec<LibraryAsset>),
    CopyAdjustments(LibraryAsset),
    /// Opens the dialog that chooses which settings Copy adjustments takes.
    ChooseAdjustmentsToCopy(LibraryAsset),
    PasteAdjustments(Vec<LibraryAsset>),
    /// Saves the photo's edit as an edit file.
    ExportEdit(LibraryAsset),
    /// Applies an edit file to the photo.
    ImportEdit(LibraryAsset),
    ApplyPreset(Vec<LibraryAsset>, PathBuf),
    SetFilm(Vec<LibraryAsset>, FilmSource),
    /// Opens the dialog that chooses what to change on the photos.
    BatchEdit(Vec<LibraryAsset>),
    Copy(Vec<LibraryAsset>),
    Cut(Vec<LibraryAsset>),
    PasteIntoAssetFolder(LibraryAsset),
    Duplicate(Vec<LibraryAsset>),
    /// Adds a virtual copy of each photo, with the edits it shows.
    CreateVirtualCopy(Vec<LibraryAsset>),
    Rename(LibraryAsset),
    RevealFile(LibraryAsset),
    ResetAdjustments(Vec<LibraryAsset>),
    Delete(Vec<LibraryAsset>),
}

/// Whether photo actions can start: no file action, batch export or AI mask
/// refresh is running.
pub(crate) fn library_actions_enabled(app: &CalibRawApp) -> bool {
    !local_action_in_progress(app)
        && app.library_batch_export_progress().is_none()
        && app.library_ai_mask_refresh_status().is_none()
}

/// The photo menu of the grid, the filmstrip and the selection bar: the
/// rating, flag and label rows, then the actions for `assets`. `anchor` is the photo
/// the menu was opened on, whose folder Paste here pastes into; the selection
/// bar's menu has none.
pub(crate) fn photo_actions_menu(
    ui: &mut Ui,
    app: &CalibRawApp,
    assets: &[LibraryAsset],
    anchor: Option<&LibraryAsset>,
) -> Option<LibraryAction> {
    let enabled = library_actions_enabled(app) && !assets.is_empty();
    let single = match assets {
        [asset] => Some(asset),
        _ => None,
    };
    let mut action = None;
    moduwu_design::menu_title(
        ui,
        &single.map_or_else(
            || tr_fmt("{count} photos", &[("count", &assets.len())]),
            |asset| photo_name(&asset.locator),
        ),
    );
    let review = ui
        .add_enabled_ui(enabled, |ui| {
            let reviews = assets.iter().map(|asset| asset.metadata.review);
            super::review::menu_review_row(ui, "photo-menu-review", shared_review(reviews))
        })
        .inner;
    if let Some(change) = review {
        action = Some(LibraryAction::Review(assets.to_vec(), change));
        ui.close();
    }

    ui.separator();
    if menu_row(
        ui,
        enabled,
        MenuItem::new(tr("Export…")).icon(BarAction::Export.icon().glyph()),
    )
    .clicked()
    {
        action = Some(LibraryAction::Export(assets.to_vec()));
    }
    // One photo of folder storage, as Edit In opens one file.
    if let Some(asset) = single.filter(|asset| asset.desktop_path().is_some()) {
        ui.scope(|ui| {
            // An editor's name can be long; the menu widens rather than wrapping it.
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
            for target in app.edit_in_targets() {
                let label = match &target {
                    crate::edit_in::EditInTarget::Editor(editor) => {
                        tr_fmt("Edit in {editor}", &[("editor", &editor.name)])
                    }
                    crate::edit_in::EditInTarget::SystemChooser => tr("Edit in…").to_owned(),
                };
                let item = MenuItem::new(label).icon(bold::ARROW_SQUARE_OUT);
                if menu_row(ui, enabled, item).clicked() {
                    action = Some(LibraryAction::EditIn(asset.clone(), target));
                }
            }
        });
    }
    if assets.len() >= 2 {
        let merge = ui.add_enabled_ui(enabled, |ui| {
            moduwu_design::submenu(
                ui,
                MenuItem::new(tr("Merge")).icon(BarAction::Merge.icon().glyph()),
                merge_menu,
            )
        });
        if let Some(Some(kind)) = merge.inner.inner {
            action = Some(LibraryAction::Merge(kind, assets.to_vec()));
        }
    }

    ui.separator();
    let edits = ui.add_enabled_ui(enabled, |ui| {
        moduwu_design::submenu(ui, MenuItem::new(tr("Edits")).icon(bold::COPY), |ui| {
            let mut chosen = None;
            if assets.len() >= 2 {
                let item =
                    MenuItem::new(tr("Batch edit…")).icon(BarAction::BatchEdit.icon().glyph());
                if menu_row(ui, enabled, item).clicked() {
                    chosen = Some(LibraryAction::BatchEdit(assets.to_vec()));
                }
                ui.separator();
            }
            if let Some(adjustment_action) = adjustment_actions_menu(ui, app, assets, enabled) {
                chosen = Some(adjustment_action);
            }
            if let Some(preset) = apply_preset_menu(ui, app, enabled) {
                chosen = Some(LibraryAction::ApplyPreset(assets.to_vec(), preset));
            }
            let film = ui.add_enabled_ui(enabled, |ui| {
                moduwu_design::submenu(
                    ui,
                    MenuItem::new(tr("Film negative")).icon(bold::FILM_STRIP),
                    film_menu,
                )
            });
            if let Some(Some(film)) = film.inner.inner {
                chosen = Some(LibraryAction::SetFilm(assets.to_vec(), film));
            }
            ui.separator();
            if menu_row(
                ui,
                enabled,
                MenuItem::new(tr("Reset adjustments")).icon(bold::ARROW_COUNTER_CLOCKWISE),
            )
            .clicked()
            {
                chosen = Some(LibraryAction::ResetAdjustments(assets.to_vec()));
            }
            chosen
        })
    });
    if let Some(Some(chosen)) = edits.inner.inner {
        action = Some(chosen);
    }

    if app.caps().virtual_copies
        && menu_row(
            ui,
            enabled,
            MenuItem::new(tr("Create virtual copy")).icon(VIRTUAL_COPY_ICON),
        )
        .on_hover_text(tr(
            "Another edit of the same photo, without copying its file",
        ))
        .clicked()
    {
        action = Some(LibraryAction::CreateVirtualCopy(assets.to_vec()));
    }
    // Only Duplicate works on photos outside folders, so it needs no submenu.
    if app.caps().has_folders() {
        let file = ui.add_enabled_ui(enabled, |ui| {
            moduwu_design::submenu(
                ui,
                MenuItem::new(tr("File")).icon(bold::FOLDER_SIMPLE),
                |ui| file_menu(ui, app, assets, anchor, enabled),
            )
        });
        if let Some(Some(chosen)) = file.inner.inner {
            action = Some(chosen);
        }
    } else if menu_row(ui, enabled, duplicate_item()).clicked() {
        action = Some(LibraryAction::Duplicate(assets.to_vec()));
    }
    if let Some(asset) = single {
        if menu_row(
            ui,
            enabled,
            MenuItem::new(tr("Rename…")).icon(bold::PENCIL_SIMPLE),
        )
        .clicked()
        {
            action = Some(LibraryAction::Rename(asset.clone()));
        }
    }

    ui.separator();
    if menu_row(
        ui,
        enabled,
        MenuItem::new(tr("Delete…")).icon(bold::TRASH).destructive(),
    )
    .clicked()
    {
        action = Some(LibraryAction::Delete(assets.to_vec()));
    }
    action
}

fn adjustment_actions_menu(
    ui: &mut Ui,
    app: &CalibRawApp,
    assets: &[LibraryAsset],
    enabled: bool,
) -> Option<LibraryAction> {
    let single = match assets {
        [asset] => Some(asset),
        _ => None,
    };
    if let Some(asset) = single {
        if menu_row(
            ui,
            enabled,
            MenuItem::new(tr("Copy edits")).icon(BarAction::CopyAdjustments.icon().glyph()),
        )
        .clicked()
        {
            return Some(LibraryAction::CopyAdjustments(asset.clone()));
        }
        if menu_row(
            ui,
            enabled,
            MenuItem::new(tr("Copy some edits…")).icon(bold::LIST_CHECKS),
        )
        .clicked()
        {
            return Some(LibraryAction::ChooseAdjustmentsToCopy(asset.clone()));
        }
    }
    if app.library.has_copied_adjustments()
        && menu_row(
            ui,
            enabled,
            MenuItem::new(tr("Paste edits")).icon(BarAction::PasteAdjustments.icon().glyph()),
        )
        .clicked()
    {
        return Some(LibraryAction::PasteAdjustments(assets.to_vec()));
    }
    if let Some(asset) =
        single.filter(|_| app.caps().edit_files && !app.develop_ui.edit_packages.busy())
    {
        if menu_row(
            ui,
            enabled,
            MenuItem::new(tr("Export edit…")).icon(bold::FILE_ARROW_UP),
        )
        .clicked()
        {
            return Some(LibraryAction::ExportEdit(asset.clone()));
        }
        if menu_row(
            ui,
            enabled,
            MenuItem::new(tr("Import edit…")).icon(bold::FILE_ARROW_DOWN),
        )
        .clicked()
        {
            return Some(LibraryAction::ImportEdit(asset.clone()));
        }
    }
    None
}

pub(crate) fn show_current_photo_adjustment_actions(
    ui: &mut Ui,
    app: &mut CalibRawApp,
    frame: &eframe::Frame,
) {
    let asset = current_photo_asset(app);
    let enabled =
        asset.is_some() && library_actions_enabled(app) && !app.foreground_operation_active();
    if let Some(action) = adjustment_actions_menu(ui, app, asset.as_slice(), enabled) {
        apply_library_action(ui.ctx(), app, frame, action);
    }
}

/// Adds a menu row, closing the menu when it is chosen.
fn menu_row(ui: &mut Ui, enabled: bool, item: MenuItem<'_>) -> egui::Response {
    let response = ui.add_enabled(enabled, item);
    if response.clicked() {
        ui.close();
    }
    response
}

fn duplicate_item() -> MenuItem<'static> {
    MenuItem::new(tr("Duplicate")).icon(bold::COPY_SIMPLE)
}

/// How the photos are read: as colour or black-and-white negatives, each
/// estimated when it is next decoded, or as they are.
fn film_menu(ui: &mut Ui) -> Option<FilmSource> {
    let mut chosen = None;
    for (film, label, icon) in [
        (
            FilmSource::NegativeToEstimate(FilmStock::Color),
            tr("Color negative"),
            bold::DROP_HALF_BOTTOM,
        ),
        (
            FilmSource::NegativeToEstimate(FilmStock::BlackAndWhite),
            tr("Black & white negative"),
            bold::CIRCLE_HALF,
        ),
        (FilmSource::Positive, tr("Not a negative"), bold::IMAGE),
    ] {
        if menu_row(ui, true, MenuItem::new(label).icon(icon)).clicked() {
            chosen = Some(film);
        }
    }
    chosen
}

/// The merges, for two or more photos.
fn merge_menu(ui: &mut Ui) -> Option<super::MergeKind> {
    let mut chosen = None;
    for kind in super::MergeKind::ALL {
        let item = MenuItem::new(kind.title()).icon(kind.icon());
        if menu_row(ui, true, item)
            .on_hover_text(kind.help())
            .clicked()
        {
            chosen = Some(kind);
        }
    }
    chosen
}

/// The photos' files: the clipboard, Duplicate and the file manager.
fn file_menu(
    ui: &mut Ui,
    app: &CalibRawApp,
    assets: &[LibraryAsset],
    anchor: Option<&LibraryAsset>,
    enabled: bool,
) -> Option<LibraryAction> {
    let mut action = None;
    if menu_row(
        ui,
        enabled,
        MenuItem::new(tr("Copy")).icon(BarAction::Copy.icon().glyph()),
    )
    .clicked()
    {
        action = Some(LibraryAction::Copy(assets.to_vec()));
    }
    if menu_row(ui, enabled, MenuItem::new(tr("Cut")).icon(bold::SCISSORS)).clicked() {
        action = Some(LibraryAction::Cut(assets.to_vec()));
    }
    if let (Some(anchor), Some(clipboard)) = (anchor, app.library.image_clipboard.as_ref()) {
        let item = MenuItem::new(clipboard.paste_label()).icon(bold::CLIPBOARD);
        if menu_row(ui, enabled, item).clicked() {
            action = Some(LibraryAction::PasteIntoAssetFolder(anchor.clone()));
        }
    }
    if menu_row(ui, enabled, duplicate_item())
        .on_hover_text(tr("Copies the RAW with its sidecar"))
        .clicked()
    {
        action = Some(LibraryAction::Duplicate(assets.to_vec()));
    }
    if app.caps().is_desktop() {
        if let [asset] = assets {
            if asset.desktop_path().is_some()
                && menu_row(
                    ui,
                    enabled,
                    MenuItem::new(tr("Show in File Manager")).icon(bold::FOLDER_OPEN),
                )
                .clicked()
            {
                action = Some(LibraryAction::RevealFile(asset.clone()));
            }
        }
    }
    action
}

pub(crate) fn apply_library_action(
    ctx: &egui::Context,
    app: &mut CalibRawApp,
    frame: &eframe::Frame,
    action: LibraryAction,
) {
    if app.adjusting_photos() {
        return;
    }
    // What waits for the saves before it reads or writes a photo.
    let library_job = matches!(
        action,
        LibraryAction::CopyAdjustments(..)
            | LibraryAction::ChooseAdjustmentsToCopy(..)
            | LibraryAction::PasteAdjustments(..)
            | LibraryAction::ExportEdit(..)
            | LibraryAction::ImportEdit(..)
            | LibraryAction::ApplyPreset(..)
            | LibraryAction::ResetAdjustments(..)
            | LibraryAction::SetFilm(..)
            | LibraryAction::BatchEdit(..)
            | LibraryAction::CreateVirtualCopy(..)
            | LibraryAction::Rename(..)
            | LibraryAction::Delete(..)
    );
    if library_job && app.caps().has_media_library() {
        // The worker needs to know which selected photo belongs to the editor.
        if app.android.picker_pending || app.develop.running_load.is_some() {
            app.library
                .report(tr("Wait for the current photo to finish opening."));
            return;
        }
    } else if !matches!(action, LibraryAction::Review(..)) {
        app.settle_library_review_saves();
    }
    match action {
        LibraryAction::Merge(kind, assets) => super::merge::ask(app, kind, assets),
        LibraryAction::Review(assets, change) => {
            if app.review_waits_for_open(&assets) {
                return;
            }
            if app.ui.active_tab == AppTab::Develop {
                review_then_move_on(ctx, app, assets, false, frame, |app, assets| {
                    app.review_photos(assets, change);
                    true
                });
            } else {
                app.review_photos(assets, change);
            }
        }
        LibraryAction::Export(assets) => {
            if !assets.is_empty() {
                app.library.export_dialog = Some(LibraryExportDialog {
                    assets,
                    settings: app.export.settings.clone(),
                    format: app.export.format,
                    overrides: app.export.override_choice.clone(),
                    lut_browser: None,
                });
            }
        }
        LibraryAction::EditIn(asset, target) => {
            save_open_photo_among(app, std::slice::from_ref(&asset));
            if let SidecarTarget::Desktop(photo) = asset.locator {
                app.edit_library_photo_in(frame, photo, target);
            }
        }
        LibraryAction::CopyAdjustments(asset) => copy_adjustments(app, asset, false, frame),
        LibraryAction::ChooseAdjustmentsToCopy(asset) => copy_adjustments(app, asset, true, frame),
        LibraryAction::PasteAdjustments(assets) => inspect_adjustment_paste(app, assets, frame),
        LibraryAction::ExportEdit(asset) => app.export_edit(asset, frame),
        LibraryAction::ImportEdit(asset) => app.import_edit(asset),
        LibraryAction::ApplyPreset(assets, preset) => {
            apply_library_preset(app, assets, &preset, frame);
        }
        LibraryAction::SetFilm(assets, film) => {
            start_transfer(app, assets, LibraryTransfer::Film(film), frame);
        }
        LibraryAction::BatchEdit(assets) => app
            .library
            .open_batch_edit_dialog(assets, crate::sidecar::BatchEdit::default()),
        LibraryAction::Copy(assets) => {
            set_library_clipboard(app, ImageClipboardMode::Copy, assets);
        }
        LibraryAction::Cut(assets) => {
            set_library_clipboard(app, ImageClipboardMode::Cut, assets);
        }
        LibraryAction::PasteIntoAssetFolder(asset) => match duplicate_destination(&asset) {
            Ok(destination) => start_image_clipboard_paste(app, destination, ctx),
            Err(error) => app.library.report(tr_fmt(
                "Could not determine paste folder: {error}",
                &[("error", &error)],
            )),
        },
        LibraryAction::Duplicate(assets) => {
            app.library.clear_selection();
            start_duplicate_assets(app, &assets, ctx);
        }
        LibraryAction::CreateVirtualCopy(assets) => create_virtual_copies(app, assets),
        LibraryAction::Rename(asset) => {
            app.library.raw_name_dialog = Some(LibraryRawNameDialog {
                name: asset.display_name.clone(),
                asset,
                error: None,
                focus_requested: false,
            });
        }
        LibraryAction::RevealFile(asset) => {
            if let Some(path) = asset.desktop_path() {
                if let Err(error) = app.platform.reveal_file(path) {
                    app.report_error(crate::app::ErrorKind::RevealFile, error);
                }
            }
        }
        LibraryAction::ResetAdjustments(assets) => reset_adjustments(app, assets, frame),
        LibraryAction::Delete(assets) => {
            if !assets.is_empty() {
                app.library.delete_confirmation = Some(app.library.confirm_delete(assets));
            }
        }
    }
}

/// An "Apply preset" submenu listing every preset. Returns the chosen preset.
fn apply_preset_menu(ui: &mut Ui, app: &CalibRawApp, enabled: bool) -> Option<PathBuf> {
    let presets = crate::ui::presets::PresetList::from_app(app);
    if presets.is_empty() {
        return None;
    }
    ui.add_enabled_ui(enabled, |ui| {
        moduwu_design::submenu(
            ui,
            MenuItem::new(tr("Apply preset")).icon(bold::PALETTE),
            |ui| presets.show_menu(ui),
        )
        .inner
        .flatten()
    })
    .inner
}

/// Saves what the open photo, if it is among `assets`, has not saved yet, for
/// an action that reads its saved edits once that is written.
pub(super) fn save_open_photo_among(app: &mut CalibRawApp, assets: &[LibraryAsset]) {
    if assets
        .iter()
        .any(|asset| app.library_asset_is_current(asset))
    {
        app.save_open_photo();
    }
}

/// Adds a virtual copy of each of `assets` on a worker, once the edits of the
/// open photo are saved.
fn create_virtual_copies(app: &mut CalibRawApp, assets: Vec<LibraryAsset>) {
    save_open_photo_among(app, &assets);
    let platform = Arc::clone(&app.library.platform);
    let total = assets.len();
    app.start_library_steps(
        LibraryJob::VirtualCopy,
        total,
        move |steps| {
            steps
                .each(assets)
                .map(|asset| {
                    let created = match &asset.locator {
                        SidecarTarget::Desktop(photo) => crate::sidecar::create_virtual_copy(photo)
                            .map(|_| ())
                            .map_err(|error| error.to_string()),
                        SidecarTarget::Android(photo) => {
                            platform.create_virtual_copy(photo).map(|_| ())
                        }
                    };
                    (photo_name(&asset.locator), created)
                })
                .collect::<Vec<_>>()
        },
        move |app, _, ctx, results| {
            app.library.clear_selection();
            app.library.refresh(ctx);
            let mut failures = results
                .iter()
                .filter_map(|(name, created)| {
                    let error = created.as_ref().err()?;
                    Some(format!("{name}: {error}"))
                })
                .collect::<Vec<_>>();
            let created = results.len() - failures.len();
            note_cancelled(&mut failures, results.len() < total);
            app.library
                .report(match (failures.as_slice(), &results[..]) {
                    ([], [(name, _)]) => {
                        tr_fmt("Created a virtual copy of {name}.", &[("name", name)])
                    }
                    ([], _) => tr_fmt("Created {count} virtual copies.", &[("count", &total)]),
                    (failures, _) => tr_fmt(
                        "Created {count} of {total} virtual copies. {details}",
                        &[
                            ("count", &created),
                            ("total", &total),
                            ("details", &failures.join(" · ")),
                        ],
                    ),
                });
        },
    );
}

/// Deletes `assets` as `deletion` says, then has `report` say what was done:
/// the outcome of each photo before the person cancelled. The open photo is
/// closed first, and opened again if it is still there.
fn delete_library_assets(
    app: &mut CalibRawApp,
    frame: &eframe::Frame,
    assets: Vec<LibraryAsset>,
    deletion: Deletion,
    report: impl FnOnce(&mut CalibRawApp, &egui::Context, Vec<DeletedAsset>) + Send + 'static,
) {
    let neighbour = neighbour_kept(app, &assets);
    let open = assets
        .iter()
        .enumerate()
        .find_map(|(index, asset)| Some((index, close_for_deletion(app, &asset.locator)?)));
    let platform = Arc::clone(&app.library.platform);
    app.queue_library_steps(
        LibraryJob::Delete,
        frame,
        assets.len(),
        move |steps| {
            steps
                .each(assets)
                .map(|asset| {
                    let deleted = delete_library_asset(&asset, deletion, &*platform);
                    (asset, deleted)
                })
                .collect::<Vec<_>>()
        },
        move |app, frame, ctx, results| {
            if let Some((index, photo)) = open {
                match results.get(index) {
                    Some((_, Ok(()))) => {
                        if let Some(asset) = neighbour {
                            open_library_asset(ctx, app, asset, frame);
                        }
                        // Nobody goes on editing a photo that is gone.
                        if !app.photo_is_opening() {
                            app.close_open_photo();
                            if app.ui.active_tab == AppTab::Develop {
                                app.activate_tab(AppTab::Library);
                            }
                        }
                    }
                    // One the trash refused closes again if the person then
                    // has it deleted without the trash.
                    Some((_, Err(_))) | None => app.reopen_photo(photo, frame),
                }
            }
            report(app, ctx, results);
        },
    );
}

/// In Develop, the photo to go on to when `assets`, the open one among them,
/// are deleted: the nearest shown that stays, rather one after it.
fn neighbour_kept(app: &CalibRawApp, assets: &[LibraryAsset]) -> Option<LibraryAsset> {
    if app.ui.active_tab != AppTab::Develop {
        return None;
    }
    // A photo file takes its virtual copies with it.
    let files: HashSet<_> = assets.iter().map(|asset| &asset.locator).collect();
    let goes = |asset: &LibraryAsset| {
        files.contains(&asset.locator) || files.contains(&asset.locator.with_copy(None))
    };
    let open = super::review::shown_document_id(app)?;
    let place = app.library.place_of(&open, goes)?;
    place.nearest_staying(goes).cloned()
}

fn report_deleted_library_assets(
    app: &mut CalibRawApp,
    ctx: &egui::Context,
    total: usize,
    results: Vec<DeletedAsset>,
) {
    let undone = results.len() < total;
    let only_copies = results
        .iter()
        .all(|(asset, _)| asset.virtual_copy().is_some());
    let mut deleted = 0usize;
    let mut failures = Vec::new();
    // Failures other than a trash refusal, which stay reported after the
    // refused photos are deleted permanently.
    let mut other_failures = Vec::new();
    let mut refused = Vec::new();
    for (asset, result) in results {
        match result {
            Ok(()) => deleted += 1,
            Err(DeleteAssetError::NotRecycled(error)) => {
                failures.push(format!("{}: {error}", photo_name(&asset.locator)));
                refused.push((asset, error));
            }
            Err(DeleteAssetError::Failed(error)) => {
                let failure = format!("{}: {error}", photo_name(&asset.locator));
                failures.push(failure.clone());
                other_failures.push(failure);
            }
        }
    }
    note_cancelled(&mut failures, undone);
    note_cancelled(&mut other_failures, undone);
    app.library.clear_selection();
    app.library.refresh(ctx);
    let status = match (failures.is_empty(), app.caps().has_folders(), deleted == 1) {
        (true, _, true) if only_copies => tr("Deleted the virtual copy.").to_owned(),
        (true, _, false) if only_copies => {
            tr_fmt("Deleted {count} virtual copies.", &[("count", &deleted)])
        }
        (true, true, true) => tr_fmt(
            "Moved {deleted} selected original to the {trash}",
            &[
                ("deleted", &deleted),
                ("trash", &crate::platform::trash_name()),
            ],
        ),
        (true, true, false) => tr_fmt(
            "Moved {deleted} selected originals to the {trash}",
            &[
                ("deleted", &deleted),
                ("trash", &crate::platform::trash_name()),
            ],
        ),
        (true, false, true) => tr_fmt(
            "Deleted {deleted} selected original",
            &[("deleted", &deleted)],
        ),
        (true, false, false) => tr_fmt(
            "Deleted {deleted} selected originals",
            &[("deleted", &deleted)],
        ),
        (false, _, _) => tr_fmt(
            "Removed {deleted} of {total} selected originals. {details}",
            &[
                ("deleted", &deleted),
                ("total", &total),
                ("details", &failures.join(" · ")),
            ],
        ),
    };
    if refused.is_empty() {
        app.library.report(status);
    } else {
        app.library.set_status(status.clone());
        app.library.permanent_delete_confirmation = Some(LibraryPermanentDeleteConfirmation {
            refused,
            total,
            recycled: deleted,
            failures: other_failures,
            outcome: status,
        });
    }
}

/// Deletes the photos the trash refused without it, after the person
/// confirmed that, and reports the whole delete.
fn delete_refused_library_assets_permanently(
    app: &mut CalibRawApp,
    frame: &eframe::Frame,
    confirmation: LibraryPermanentDeleteConfirmation,
) {
    let LibraryPermanentDeleteConfirmation {
        refused,
        total,
        recycled,
        mut failures,
        outcome: _,
    } = confirmation;
    let count = refused.len();
    let assets = refused.into_iter().map(|(asset, _)| asset).collect();
    let report = move |app: &mut CalibRawApp, ctx: &egui::Context, results: Vec<DeletedAsset>| {
        let undone = results.len() < count;
        let mut deleted = 0usize;
        for (asset, result) in results {
            match result {
                Ok(()) => deleted += 1,
                Err(DeleteAssetError::NotRecycled(error) | DeleteAssetError::Failed(error)) => {
                    failures.push(format!("{}: {error}", photo_name(&asset.locator)));
                }
            }
        }
        note_cancelled(&mut failures, undone);
        app.library.refresh(ctx);
        let status = match (failures.is_empty(), recycled, deleted == 1) {
            (true, 0, true) => tr_fmt(
                "Deleted {deleted} original permanently",
                &[("deleted", &deleted)],
            ),
            (true, 0, false) => tr_fmt(
                "Deleted {deleted} originals permanently",
                &[("deleted", &deleted)],
            ),
            (true, recycled, _) => tr_fmt(
                "Moved to the {trash}: {recycled} · Deleted permanently: {deleted}",
                &[
                    ("trash", &crate::platform::trash_name()),
                    ("recycled", &recycled),
                    ("deleted", &deleted),
                ],
            ),
            (false, recycled, _) => tr_fmt(
                "Removed {deleted} of {total} selected originals. {details}",
                &[
                    ("deleted", &(recycled + deleted)),
                    ("total", &total),
                    ("details", &failures.join(" · ")),
                ],
            ),
        };
        app.library.report(status);
    };
    delete_library_assets(app, frame, assets, Deletion::Permanent, report);
}

fn set_library_clipboard(
    app: &mut CalibRawApp,
    mode: ImageClipboardMode,
    assets: Vec<LibraryAsset>,
) {
    let count = assets.len();
    app.library.image_clipboard = Some(ImageClipboard { mode, assets });
    app.library.folder_clipboard = None;
    app.library.clear_selection();
    let status = match (mode == ImageClipboardMode::Copy, count == 1) {
        (true, true) => tr_fmt(
            "Copied {count} photo. Choose Paste in a Library folder.",
            &[("count", &count)],
        ),
        (true, false) => tr_fmt(
            "Copied {count} photos. Choose Paste in a Library folder.",
            &[("count", &count)],
        ),
        (false, true) => tr_fmt(
            "Cut {count} photo. Choose Paste in a Library folder.",
            &[("count", &count)],
        ),
        (false, false) => tr_fmt(
            "Cut {count} photos. Choose Paste in a Library folder.",
            &[("count", &count)],
        ),
    };
    app.library.report(status);
}

/// A photo action with a button on the selection bar while the bar has
/// room. More lists every photo action, these included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BarAction {
    Export,
    BatchEdit,
    /// Opens the menu of merges.
    Merge,
    CopyAdjustments,
    PasteAdjustments,
    Copy,
}

impl BarAction {
    /// The actions for `count` selected photos, in the order they give up
    /// their buttons last to first.
    fn available(count: usize, caps: PlatformCaps, can_paste_adjustments: bool) -> Vec<Self> {
        let mut actions = vec![Self::Export];
        if count >= 2 {
            actions.extend([Self::BatchEdit, Self::Merge]);
        }
        if count == 1 {
            actions.push(Self::CopyAdjustments);
        }
        if can_paste_adjustments {
            actions.push(Self::PasteAdjustments);
        }
        // Copying and cutting work on photos in folders.
        if caps.has_folders() {
            actions.push(Self::Copy);
        }
        actions
    }

    /// The icon of the action's button and menu item.
    fn icon(self) -> Icon {
        match self {
            Self::Export => Icon::Export,
            Self::Merge => Icon::Layers,
            Self::BatchEdit | Self::CopyAdjustments => Icon::Sliders,
            Self::PasteAdjustments => Icon::Paste,
            Self::Copy => Icon::Copy,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Export => tr("Export"),
            Self::BatchEdit => tr("Batch edit"),
            Self::Merge => tr("Merge"),
            Self::CopyAdjustments => tr("Copy edits"),
            Self::PasteAdjustments => tr("Paste edits"),
            Self::Copy => tr("Copy"),
        }
    }

    /// What its button, `response`, asks for on the photos `assets` gives.
    fn action(
        self,
        response: &egui::Response,
        assets: impl FnOnce() -> Vec<LibraryAsset>,
    ) -> Option<LibraryAction> {
        if self != Self::Merge && !response.clicked() {
            return None;
        }
        Some(match self {
            Self::Merge => {
                let kind = moduwu_design::dropdown_menu(response, merge_menu)??;
                LibraryAction::Merge(kind, assets())
            }
            Self::Export => LibraryAction::Export(assets()),
            Self::BatchEdit => LibraryAction::BatchEdit(assets()),
            Self::CopyAdjustments => LibraryAction::CopyAdjustments(assets().into_iter().next()?),
            Self::PasteAdjustments => LibraryAction::PasteAdjustments(assets()),
            Self::Copy => LibraryAction::Copy(assets()),
        })
    }
}

/// How the bar shows its photo actions in the width it has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BarLayout {
    /// Every action as a labelled button.
    Labeled,
    /// The first `inline` actions as icons; the others in More.
    Icons { inline: usize },
}

/// egui's default separator width, fixed here so the bar can measure itself.
const BAR_SEPARATOR_SPACING: f32 = 6.0;
/// Keeps the bar this far from the library's edges.
const BAR_OUTER_MARGIN: f32 = 12.0;

/// The width of `text` in the body font.
fn body_text_width(ui: &Ui, text: String) -> f32 {
    let font = egui::TextStyle::Body.resolve(ui.style());
    ui.painter()
        .layout_no_wrap(text, font, Color32::WHITE)
        .size()
        .x
}

/// The width of what the selection bar always shows but ⋯: `count_label`,
/// Select all, Select by list, ✕ and the separators.
fn selection_bar_fixed_width(ui: &Ui, count_label: String) -> f32 {
    let spacing = moduwu_design::SPACE_SM;
    let icon = moduwu_design::toolbar_icon_size().x + spacing;
    body_text_width(ui, count_label) + spacing + 3.0 * icon + BAR_SEPARATOR_SPACING + spacing
}

/// Whether the selection bar at its narrowest fits between two controls that
/// are `width` apart.
pub(crate) fn selection_bar_fits(ui: &Ui, app: &CalibRawApp, width: f32) -> bool {
    let count_label = app.library.selected_count().to_string();
    let more = moduwu_design::labelled_icon_button_width(ui, "");
    let frame = 2.0 * (moduwu_design::SPACE_SM + 1.0);
    let bar = frame + selection_bar_fixed_width(ui, count_label) + more;
    bar + 2.0 * moduwu_design::SPACE_XS <= width
}

/// Labels when all of them fit in `room`, otherwise as many icons as fit
/// beside the More button.
fn selection_bar_layout(ui: &Ui, actions: &[BarAction], room: f32) -> BarLayout {
    let spacing = ui.spacing().item_spacing.x;
    let labeled_width = |text| moduwu_design::labelled_icon_button_width(ui, text) + spacing;
    let more = labeled_width(tr("More"));
    let labeled = actions
        .iter()
        .map(|action| labeled_width(action.label()))
        .sum::<f32>();
    if labeled + more <= room {
        return BarLayout::Labeled;
    }
    let icon = labeled_width("");
    let fitting = ((room - icon) / icon).floor().max(0.0) as usize;
    BarLayout::Icons {
        inline: fitting.min(actions.len()),
    }
}

/// A button of the selection bar, labelled or as its icon alone: filled and
/// as large as the buttons of the library's bottom bar.
fn selection_bar_button(ui: &mut Ui, icon: Icon, label: &str, labeled: bool) -> egui::Response {
    if labeled {
        moduwu_design::large_labelled_icon_button(
            ui,
            ButtonKind::Secondary,
            Some(icon),
            label,
            None,
        )
    } else {
        moduwu_design::large_icon_button(ui, ButtonKind::Secondary, icon, label)
    }
}

fn selection_bar_action_button(
    ui: &mut Ui,
    action: BarAction,
    enabled: bool,
    labeled: bool,
) -> egui::Response {
    ui.add_enabled_ui(enabled, |ui| {
        selection_bar_button(ui, action.icon(), action.label(), labeled)
    })
    .inner
}

/// The review the selected photos share, field by field; a field they
/// differ in shows as unrated, unflagged or without a label.
fn shared_review(
    mut reviews: impl Iterator<Item = crate::sidecar::PhotoReview>,
) -> crate::sidecar::PhotoReview {
    let Some(first) = reviews.next() else {
        return crate::sidecar::PhotoReview::default();
    };
    reviews.fold(first, |shared, review| crate::sidecar::PhotoReview {
        rating: if shared.rating == review.rating {
            shared.rating
        } else {
            0
        },
        flag: if shared.flag == review.flag {
            shared.flag
        } else {
            crate::sidecar::PhotoFlag::Unflagged
        },
        label: if shared.label == review.label {
            shared.label
        } else {
            crate::sidecar::ColorLabel::None
        },
    })
}

/// The selection bar, whose place on screen egui remembers.
fn selection_bar_id() -> egui::Id {
    egui::Id::new("library-selection-action-bar")
}

/// Where the selection bar showed when it was last drawn.
pub(crate) fn selection_bar_rect(ctx: &egui::Context) -> Option<egui::Rect> {
    ctx.memory(|memory| memory.area_rect(selection_bar_id()))
}

/// The bar shown while selecting, at the bottom of `bounds`, in the library and
/// over Develop's photo: the count, Select all, Select by list, rating and
/// flags, the photo actions and the way back to browsing. It fits the width:
/// actions give up their labels first, then their buttons, then the rating
/// goes, as More holds all of them. `more` adds rows to More's menu while one
/// photo is selected. Returns the action chosen.
pub(crate) fn show_selection_action_bar(
    ctx: &egui::Context,
    app: &mut CalibRawApp,
    bounds: egui::Rect,
    more: impl FnOnce(&mut Ui, &CalibRawApp, &LibraryAsset),
) -> Option<LibraryAction> {
    let mut library_action = None;
    // A whole folder can be selected: its photos are copied for an action only.
    let selected = || app.library.selected_assets();
    let compact = !moduwu_design::ResponsiveWidth::from_width(bounds.width()).is_wide();
    let count = app.library.selected_count();
    let caps = app.caps();
    // A phone keeps the count, both Selects, Share, ⋯ and ✕; rating, flag and
    // the other actions wait in ⋯, which holds them all.
    let phone = caps.is_mobile() && compact;
    let can_paste_adjustments = app.library.has_copied_adjustments();
    let actions = BarAction::available(count, caps, can_paste_adjustments);
    let action_enabled = library_actions_enabled(app) && count > 0;
    let inner_margin = moduwu_design::SPACE_SM;
    let mut select_all = false;
    let mut select_by_list = false;
    let mut clear_selection = false;
    let bar = egui::Area::new(selection_bar_id())
        .order(super::view::BOTTOM_BAR_ORDER)
        .pivot(egui::Align2::CENTER_BOTTOM)
        .fixed_pos(egui::pos2(
            bounds.center().x,
            bounds.bottom() - BAR_OUTER_MARGIN,
        ))
        .constrain_to(bounds)
        .movable(false)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style())
                .inner_margin(egui::Margin::symmetric(
                    inner_margin as i8,
                    super::view::BOTTOM_BAR_INNER_MARGIN_Y,
                ))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.x = moduwu_design::SPACE_SM;
                    // The row is as tall as its buttons from the start, so
                    // what comes before them is centred with them.
                    ui.spacing_mut().interact_size.y =
                        moduwu_design::labelled_icon_button_height(ui.ctx());
                    let spacing = ui.spacing().item_spacing.x;
                    // A phone gives the room to its labelled buttons.
                    let count_label =
                        if phone || bounds.width() < SELECTION_BAR_COUNT_LABEL_BREAKPOINT {
                            count.to_string()
                        } else {
                            tr_fmt("{count} selected", &[("count", &count)])
                        };
                    // The count, Select all, Select by list, ⋯, ✕ and the
                    // separators always show; the rating, where it fits beside
                    // them, and the actions share what is left.
                    let fixed = selection_bar_fixed_width(ui, count_label.clone());
                    let shown = if phone {
                        &actions[..actions.len().min(1)]
                    } else {
                        &actions[..]
                    };
                    let room =
                        bounds.width() - 2.0 * (BAR_OUTER_MARGIN + inner_margin + 1.0) - fixed;
                    let review = super::review::COMPACT_REVIEW_EDITOR_WIDTH
                        + BAR_SEPARATOR_SPACING
                        + 2.0 * spacing;
                    let more_width = moduwu_design::labelled_icon_button_width(ui, "") + spacing;
                    let rates = !phone && room >= review + more_width;
                    let room = if rates { room - review } else { room };
                    let layout = selection_bar_layout(ui, shown, room);
                    let inline = match layout {
                        BarLayout::Labeled => shown,
                        BarLayout::Icons { inline } => &shown[..inline],
                    };
                    let labeled = layout == BarLayout::Labeled;
                    let together = [BarAction::BatchEdit, BarAction::Merge];
                    let inline_together = together.iter().all(|action| inline.contains(action));

                    ui.horizontal(|ui| {
                        ui.strong(count_label).on_hover_text(if count == 1 {
                            tr_fmt("{count} selected photo", &[("count", &count)])
                        } else {
                            tr_fmt("{count} selected photos", &[("count", &count)])
                        });
                        select_all = moduwu_design::ghost_icon_button(
                            ui,
                            egui_phosphor::bold::SELECTION_ALL,
                            moduwu_design::toolbar_icon_size(),
                            tr("Select all"),
                        )
                        .clicked();
                        let by_list = moduwu_design::ghost_icon_button(
                            ui,
                            egui_phosphor::bold::LIST_MAGNIFYING_GLASS,
                            moduwu_design::toolbar_icon_size(),
                            tr("Select by list"),
                        );
                        anchors::mark(ui, Anchor::SelectByList, by_list.rect);
                        select_by_list = by_list.clicked();
                        if rates {
                            ui.add(egui::Separator::default().spacing(BAR_SEPARATOR_SPACING));
                            let review = ui
                                .add_enabled_ui(action_enabled, |ui| {
                                    super::review::compact_review_editor(
                                        ui,
                                        "library-selection-review",
                                        shared_review(app.library.selected_reviews()),
                                    )
                                })
                                .inner;
                            if let Some(change) = review {
                                library_action = Some(LibraryAction::Review(selected(), change));
                            }
                        }
                        for bar_action in inline {
                            let button = selection_bar_action_button(
                                ui,
                                *bar_action,
                                action_enabled,
                                labeled,
                            );
                            if inline_together && together.contains(bar_action) {
                                anchors::mark(ui, Anchor::SelectionActions, button.rect);
                            }
                            if let Some(action) = bar_action.action(&button, selected) {
                                library_action = Some(action);
                            }
                        }
                        let more_button = ui
                            .add_enabled_ui(action_enabled, |ui| {
                                let name = tr("More selection actions");
                                if labeled {
                                    selection_bar_button(ui, Icon::More, tr("More"), true)
                                        .on_hover_text(name)
                                } else {
                                    selection_bar_button(ui, Icon::More, name, false)
                                }
                            })
                            .inner;
                        if !inline_together {
                            anchors::mark(ui, Anchor::SelectionMore, more_button.rect);
                        }
                        if !app.presets.all().is_empty() {
                            anchors::mark(ui, Anchor::SelectionPresets, more_button.rect);
                        }
                        let chosen = moduwu_design::dropdown_menu(&more_button, |ui| {
                            let selected = selected();
                            let action = photo_actions_menu(ui, app, &selected, None);
                            if let [photo] = &selected[..] {
                                more(ui, app, photo);
                            }
                            action
                        });
                        if let Some(Some(action)) = chosen {
                            library_action = Some(action);
                        }
                        ui.add(egui::Separator::default().spacing(BAR_SEPARATOR_SPACING));
                        clear_selection = moduwu_design::ghost_icon_button(
                            ui,
                            egui_phosphor::bold::X,
                            moduwu_design::toolbar_icon_size(),
                            tr("Clear selection"),
                        )
                        .clicked();
                    });
                });
        });
    crate::ui::keyboard_focus::region(
        ctx,
        crate::ui::keyboard_focus::FocusRegion::BottomBar,
        bar.response.rect,
    );
    if select_all {
        app.library.select_all();
    }
    if select_by_list {
        app.library.select_by_list = Some(Default::default());
    }
    if clear_selection {
        app.library.clear_selection();
    }
    library_action
}

pub(crate) fn show_library_action_overlays(
    ui: &mut Ui,
    app: &mut CalibRawApp,
    frame: &eframe::Frame,
) {
    let delete_choice = app
        .library
        .delete_confirmation
        .as_ref()
        .and_then(|confirmation| {
            show_delete_confirmation(
                ui,
                confirmation,
                app.caps(),
                app.library.linked_folder_label(),
            )
        });
    if let Some(confirmed) = delete_choice {
        if let Some(confirmation) = app.library.delete_confirmation.take() {
            if confirmed {
                let total = confirmation.assets.len();
                delete_library_assets(
                    app,
                    frame,
                    confirmation.assets,
                    Deletion::Trash,
                    move |app, ctx, results| {
                        report_deleted_library_assets(app, ctx, total, results);
                    },
                );
            }
        }
    }

    let permanent_choice = app
        .library
        .permanent_delete_confirmation
        .as_ref()
        .and_then(|confirmation| show_permanent_delete_confirmation(ui, &confirmation.refused));
    if let Some(confirmed) = permanent_choice {
        if let Some(confirmation) = app.library.permanent_delete_confirmation.take() {
            if confirmed {
                delete_refused_library_assets_permanently(app, frame, confirmation);
            } else if confirmation.recycled > 0 || !confirmation.failures.is_empty() {
                // The dialog itself named the photos the trash refused.
                app.library.report(confirmation.outcome);
            }
        }
    }

    show_library_raw_name_dialog(ui, app, frame);
    super::select_by_list::show_dialog(ui.ctx(), &mut app.library);
    super::merge::show_dialog(ui, app, frame);

    let copy_choice = app
        .library
        .adjustment_copy_dialog
        .as_mut()
        .map(|dialog| show_adjustment_copy_dialog(ui, dialog));
    match copy_choice {
        Some(moduwu_design::DialogAction::Confirm) => {
            if let Some(dialog) = app.library.adjustment_copy_dialog.take() {
                app.library.chosen_copy_selection = Some(dialog.selection);
                app.library
                    .install_adjustment_clipboard(*dialog.edits, dialog.selection);
                let status = tr_fmt(
                    "Copied adjustments from {display_name}",
                    &[("display_name", &dialog.asset.display_name)],
                );
                app.library.report(status);
            }
        }
        Some(moduwu_design::DialogAction::Cancel) => app.library.adjustment_copy_dialog = None,
        Some(moduwu_design::DialogAction::None) | None => {}
    }

    let paste_choice = app
        .library
        .adjustment_paste_dialog
        .as_ref()
        .and_then(|dialog| {
            show_adjustment_paste_choice(
                ui,
                "library-adjustment-paste-conflict-dialog",
                dialog.edited_count,
                dialog.assets.len(),
            )
        });
    if let Some(choice) = paste_choice {
        if let Some(dialog) = app.library.adjustment_paste_dialog.take() {
            let mode = match choice {
                AdjustmentPasteChoice::Merge => Some(crate::sidecar::AdjustmentPasteMode::Merge),
                AdjustmentPasteChoice::Replace => {
                    Some(crate::sidecar::AdjustmentPasteMode::Replace)
                }
                AdjustmentPasteChoice::Cancel => None,
            };
            if let Some(mode) = mode {
                apply_library_adjustment_paste(app, dialog.assets, mode, frame);
            }
        }
    }

    let lens_corrections = app.preferences.automatic_lens_correction.corrections;
    let batch_choice = app
        .library
        .batch_edit_dialog
        .as_mut()
        .map(|dialog| show_batch_edit_dialog(ui, dialog, lens_corrections));
    match batch_choice {
        Some(moduwu_design::DialogAction::Confirm) => {
            if let Some(LibraryBatchEditDialog {
                assets,
                edit,
                rename,
            }) = app.library.batch_edit_dialog.take()
            {
                match rename {
                    Some(template) => start_batch_rename(app, assets, template, edit),
                    None => start_transfer(app, assets, LibraryTransfer::Batch(edit), frame),
                }
            }
        }
        Some(moduwu_design::DialogAction::Cancel) => app.library.batch_edit_dialog = None,
        Some(moduwu_design::DialogAction::None) | None => {}
    }

    let can_regenerate = app.can_start_library_ai_mask_refresh();
    let in_develop = app.ui.active_tab == AppTab::Develop;
    let refresh_choice = app
        .library
        .ai_mask_refresh_prompt
        .as_ref()
        .and_then(|prompt| {
            let ends_history = !app.refreshes_open_photo_alone(&prompt.photos)
                && (app.can_undo_edit() || app.can_redo_edit());
            // In Develop the person is at work on the photo whose history ends.
            if prompt.requested && !(in_develop && ends_history) {
                return can_regenerate.then_some(AiMaskRefreshChoice::Regenerate);
            }
            show_ai_mask_refresh_choice(
                ui,
                "library-ai-mask-refresh-prompt",
                prompt.photos.len(),
                ends_history,
                can_regenerate,
            )
        });
    if let Some(choice) = refresh_choice {
        if let Some(prompt) = app.library.ai_mask_refresh_prompt.take() {
            match (choice, &prompt.photos[..]) {
                (AiMaskRefreshChoice::Regenerate, [photo])
                    if app.refreshes_open_photo_alone(&prompt.photos) =>
                {
                    app.refresh_open_photo_ai(photo.masks_needed, frame);
                }
                (AiMaskRefreshChoice::Regenerate, photos) => {
                    app.start_library_ai_mask_refresh(photos, frame);
                }
                // The photo keeps AI denoise without its result, as the others
                // do, and the next open asks; here the person just answered.
                (AiMaskRefreshChoice::Dismiss, _) if in_develop => {}
                (AiMaskRefreshChoice::Dismiss, _) => app.ask_about_missing_ai_denoise(),
            }
        }
    }

    if let Some((completed, total, failed, current_name)) = app.library_ai_mask_refresh_status() {
        let tip = app.progress_tip(ui.ctx());
        if show_ai_mask_refresh_progress(ui, completed, total, failed, current_name.as_deref(), tip)
        {
            app.cancel_library_ai_mask_refresh();
        }
    }

    let mut close_export_dialog = false;
    let mut confirm_export = false;
    let mut chosen_settings = None;
    let mut watermark_action = None;
    let mut frame_action = None;
    // The watermark and frame are app-wide, so the dialog edits the Export
    // panel's.
    let watermark = app.export.watermark.view();
    let frame_view = app.batch_frame_view();
    // Folder exports ask where to save; media-library exports are published
    // where the Export folder setting says, which may also ask.
    let publishes = app.caps().has_media_library();
    let published_location = app.published_export_location();
    let media_store = app.platform.export_location_label();
    let presets = app.presets.all();
    let picked_lut = app.luts.take_export_pick();
    let catalog = app.luts.catalog();
    let mut chosen_lut = None;
    if let Some(dialog) = app.library.export_dialog.as_mut() {
        if picked_lut.is_some() {
            dialog.overrides.look_lut = picked_lut;
        }
        let lut_field = ExportLutField {
            available: !catalog.is_empty(),
            picking: app.luts.picking_for_export(),
        };
        let count = dialog.assets.len();
        let title = if count == 1 {
            tr("Export image").to_owned()
        } else {
            tr_fmt("Export {count} images", &[("count", &count)])
        };
        let help = if publishes {
            match published_location {
                PublishedExportLocation::CalibRawFolder => tr_fmt(
                    "Exports are saved to {location}. File names are generated from each photo's name.",
                    &[("location", &media_store)],
                ),
                PublishedExportLocation::PhotoFolder => tr_fmt(
                    "Exports are saved next to each photo; photos in CalibRaw's library go to {location}. File names are generated from each photo's name.",
                    &[("location", &media_store)],
                ),
                PublishedExportLocation::Ask => tr(
                    "Choose the folder after pressing Export. File names are generated from each photo's name.",
                )
                .to_owned(),
            }
        } else if count > 1 {
            tr("A destination folder will be selected for the batch. File names are generated from each photo's name.").to_owned()
        } else {
            tr("Choose the output file after pressing Export.").to_owned()
        };
        let asks = !publishes || published_location == PublishedExportLocation::Ask;
        let label = match (count, asks) {
            (1, true) => tr("Export 1 image…").to_owned(),
            (1, false) => tr("Export 1 image").to_owned(),
            (_, true) => tr_fmt("Export {count} images…", &[("count", &count)]),
            (_, false) => tr_fmt("Export {count} images", &[("count", &count)]),
        };
        moduwu_design::Dialog::new("library-export-dialog", title)
            .size(moduwu_design::DialogSize::Wide)
            .show_with_footer(
                ui.ctx(),
                |ui| {
                    let change = show_library_export_settings_controls(
                        ui,
                        &mut dialog.format,
                        &mut dialog.settings,
                        watermark,
                        frame_view,
                    );
                    if change.settings_changed {
                        chosen_settings = Some((dialog.format, dialog.settings.clone()));
                    }
                    watermark_action = change.watermark;
                    frame_action = change.frame;
                    if show_export_override_controls(ui, &mut dialog.overrides, presets, lut_field)
                    {
                        dialog.lut_browser = Some(LutBrowser::default());
                    }
                },
                |ui| {
                    let ready = lut_field.picking.is_none();
                    if ui
                        .add_enabled_ui(ready, |ui| moduwu_design::primary_action_button(ui, label))
                        .inner
                        .on_hover_text(help)
                        .clicked()
                    {
                        confirm_export = true;
                    }
                    if moduwu_design::secondary_button(ui, tr("Cancel")).clicked() {
                        close_export_dialog = true;
                    }
                    if !close_export_dialog
                        && !confirm_export
                        && moduwu_design::dialog_keyboard_action(
                            ui,
                            moduwu_design::DialogKeyboard::CLOSE_ONLY,
                            false,
                        ) == moduwu_design::DialogAction::Cancel
                    {
                        close_export_dialog = true;
                    }
                },
            );
        chosen_lut = show_export_lut_dialog(
            ui.ctx(),
            &mut dialog.lut_browser,
            catalog,
            dialog.overrides.look_lut.as_ref(),
        );
    }

    match chosen_lut {
        Some(Some(lut)) => app.pick_export_lut(lut),
        Some(None) => {
            app.luts.cancel_export_pick();
            if let Some(dialog) = app.library.export_dialog.as_mut() {
                dialog.overrides.look_lut = None;
            }
        }
        None => {}
    }

    // The dialog's choices are remembered for every export, the Export
    // panel's too.
    if let Some((format, settings)) = chosen_settings {
        app.export.format = format;
        app.export.settings = settings;
        app.export_settings_edited();
    }
    if let Some(action) = watermark_action {
        app.apply_watermark_action(action);
    }
    if let Some(action) = frame_action {
        app.apply_frame_action(action);
    }

    if confirm_export {
        if let Some(dialog) = app.library.export_dialog.clone() {
            let export_override = app.export_override(&dialog.overrides);
            app.export.override_choice = dialog.overrides;
            save_open_photo_among(app, &dialog.assets);
            if start_local_library_export(
                app,
                &dialog.assets,
                dialog.settings,
                dialog.format,
                export_override,
                frame,
            ) {
                app.library.clear_selection();
                app.library.export_dialog = None;
            }
        }
    } else if close_export_dialog {
        app.luts.cancel_export_pick();
        app.library.export_dialog = None;
    }
}
