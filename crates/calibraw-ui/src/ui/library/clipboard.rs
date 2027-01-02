use super::actions::save_open_photo_among;
use super::*;
use crate::i18n::{tr, tr_fmt};
use crate::photo_label::photo_name;

pub(super) fn image_paste_summary(
    mode: ImageClipboardMode,
    total: usize,
    completed: usize,
    destination: &str,
    errors: Vec<String>,
) -> Result<String, String> {
    let copy = mode == ImageClipboardMode::Copy;
    let one = total == 1;
    if errors.is_empty() {
        Ok(match (copy, one) {
            (true, true) => tr_fmt(
                "Copied {completed} photo to {destination}.",
                &[("completed", &completed), ("destination", &destination)],
            ),
            (true, false) => tr_fmt(
                "Copied {completed} photos to {destination}.",
                &[("completed", &completed), ("destination", &destination)],
            ),
            (false, true) => tr_fmt(
                "Moved {completed} photo to {destination}.",
                &[("completed", &completed), ("destination", &destination)],
            ),
            (false, false) => tr_fmt(
                "Moved {completed} photos to {destination}.",
                &[("completed", &completed), ("destination", &destination)],
            ),
        })
    } else {
        let details = errors.join(" · ");
        Err(match (copy, one) {
            (true, true) => tr_fmt(
                "Copied {completed} of {total} photo to {destination}. {details}",
                &[
                    ("completed", &completed),
                    ("total", &total),
                    ("destination", &destination),
                    ("details", &details),
                ],
            ),
            (true, false) => tr_fmt(
                "Copied {completed} of {total} photos to {destination}. {details}",
                &[
                    ("completed", &completed),
                    ("total", &total),
                    ("destination", &destination),
                    ("details", &details),
                ],
            ),
            (false, true) => tr_fmt(
                "Moved {completed} of {total} photo to {destination}. {details}",
                &[
                    ("completed", &completed),
                    ("total", &total),
                    ("destination", &destination),
                    ("details", &details),
                ],
            ),
            (false, false) => tr_fmt(
                "Moved {completed} of {total} photos to {destination}. {details}",
                &[
                    ("completed", &completed),
                    ("total", &total),
                    ("destination", &destination),
                    ("details", &details),
                ],
            ),
        })
    }
}

fn copy_asset_to_destination(
    asset: &LibraryAsset,
    destination: &LibraryTransferDestination,
    all_versions: bool,
    platform: &dyn Platform,
    steps: &JobSteps,
) -> Result<ImportedLibraryAsset, String> {
    let materialized = materialize_library_asset(asset, platform)?;
    import_materialized_library_asset(&materialized, destination, all_versions, platform, steps)
        .and_then(|imported| {
            if let Err(error) = preserve_imported_thumbnail(asset, &imported, platform) {
                rollback_imported_library_asset(imported, platform);
                Err(error)
            } else {
                Ok(imported)
            }
        })
}

/// `clipboard` with each photo file it moves once: a cut file goes with all
/// its versions, whichever were cut.
fn with_each_moved_file_once(mut clipboard: ImageClipboard) -> ImageClipboard {
    if clipboard.mode == ImageClipboardMode::Cut {
        let mut files = HashSet::new();
        clipboard
            .assets
            .retain(|asset| files.insert(LibraryAssetId::from(&asset.locator.with_copy(None))));
    }
    clipboard
}

/// Copied photos become new photos, each with the edits it was copied with.
/// The photos left when `steps` are cancelled stay on the clipboard.
/// `open` is what becomes of the open photo if its file is among those moved.
fn run_image_paste(
    clipboard: ImageClipboard,
    destination: LibraryTransferDestination,
    open: OpenPhotoMove,
    platform: &dyn Platform,
    steps: &JobSteps,
) -> AssetTransferCompletion {
    let mode = clipboard.mode;
    let moves = mode == ImageClipboardMode::Cut;
    let total = clipboard.assets.len();
    let mut completed = 0usize;
    let mut errors = Vec::new();
    let mut remaining = clipboard.assets.clone();
    let (mut open_photo, stays) = match open {
        OpenPhotoMove::Goes(closed) => (closed, None),
        OpenPhotoMove::Stays(photo) => (None, Some(photo)),
    };

    for asset in steps.each(clipboard.assets) {
        if moves && asset_is_at_destination(&asset, &destination) {
            completed += 1;
            remaining.retain(|candidate| candidate.id != asset.id);
            continue;
        }
        if stays
            .as_ref()
            .is_some_and(|open| open.same_file(&asset.locator))
        {
            let (name, error) = (photo_name(&asset.locator), tr("Could not save edits"));
            errors.push(format!("{name}: {error}"));
            continue;
        }
        let result = copy_asset_to_destination(&asset, &destination, moves, platform, steps)
            .and_then(|imported| {
                if !moves {
                    return Ok(None);
                }
                if let Err(error) = remove_moved_photo(&asset) {
                    rollback_imported_library_asset(imported, platform);
                    Err(error)
                } else {
                    Ok(Some(imported))
                }
            });

        match result {
            Ok(moved) => {
                completed += 1;
                remaining.retain(|candidate| candidate.id != asset.id);
                let open = open_photo
                    .as_mut()
                    .map(|open| &mut open.photo)
                    .filter(|open| open.same_file(&asset.locator));
                if let (Some(open), Some(ImportedLibraryAsset::Desktop(path))) = (open, moved) {
                    *open = SidecarTarget::Desktop(PhotoFile::new(path, open.copy()));
                }
            }
            // Left undone like the photos after it.
            Err(_) if steps.cancelled() => {}
            Err(error) => errors.push(format!("{}: {error}", photo_name(&asset.locator))),
        }
    }
    let undone = completed + errors.len() < total;
    note_cancelled(&mut errors, undone);

    let destination_label = match &destination {
        LibraryTransferDestination::LocalFolder(folder) => folder.display().to_string(),
        LibraryTransferDestination::LocalLibrary => tr("the library").to_owned(),
    };

    let result = image_paste_summary(mode, total, completed, &destination_label, errors);
    let remaining_clipboard = if moves && !remaining.is_empty() {
        Some(ImageClipboard {
            mode,
            assets: remaining,
        })
    } else {
        None
    };
    AssetTransferCompletion {
        result,
        clear_clipboard: moves && remaining_clipboard.is_none(),
        remaining_clipboard,
        open_photo,
    }
}

fn run_duplicate_assets(
    assets: Vec<LibraryAsset>,
    platform: &dyn Platform,
    steps: &JobSteps,
) -> AssetTransferCompletion {
    let total = assets.len();
    let mut completed = 0usize;
    let mut errors = Vec::new();
    for asset in steps.each(assets) {
        let result = duplicate_destination(&asset).and_then(|destination| {
            copy_asset_to_destination(&asset, &destination, false, platform, steps).map(|_| ())
        });
        match result {
            Ok(()) => completed += 1,
            Err(_) if steps.cancelled() => {}
            Err(error) => errors.push(format!("{}: {error}", photo_name(&asset.locator))),
        }
    }
    let undone = completed + errors.len() < total;
    note_cancelled(&mut errors, undone);
    let one = total == 1;
    let result = match (errors.is_empty(), one) {
        (true, true) => Ok(tr_fmt(
            "Duplicated {completed} selected image",
            &[("completed", &completed)],
        )),
        (true, false) => Ok(tr_fmt(
            "Duplicated {completed} selected images",
            &[("completed", &completed)],
        )),
        (false, _) => Err(tr_fmt(
            "Duplicated {completed} of {total} selected images. {details}",
            &[
                ("completed", &completed),
                ("total", &total),
                ("details", &errors.join(" · ")),
            ],
        )),
    };
    AssetTransferCompletion {
        result,
        clear_clipboard: false,
        remaining_clipboard: None,
        open_photo: None,
    }
}

pub(super) fn start_duplicate_assets(
    app: &mut CalibRawApp,
    assets: &[LibraryAsset],
    context: &egui::Context,
) {
    if app.library.local_mutation_in_progress() {
        app.library
            .report(tr("Another Library asset transfer is still running."));
        return;
    }
    if assets.is_empty() {
        return;
    }
    let assets = assets.to_vec();
    let total = assets.len();
    let status = if total == 1 {
        tr_fmt(
            "Duplicating {display_name}…",
            &[("display_name", &photo_name(&assets[0].locator))],
        )
    } else {
        tr_fmt("Duplicating {total} selected images…", &[("total", &total)])
    };
    save_open_photo_among(app, &assets);
    let saved = app.edit_saves_written();
    let platform = Arc::clone(&app.library.platform);
    let action = FileAction::start(
        context,
        "calibraw-library-duplicate",
        tr("Duplicate"),
        status.clone(),
        total,
        move |steps| {
            let _ = saved.recv();
            run_duplicate_assets(assets, &*platform, steps)
        },
    );
    match action {
        Ok(action) => {
            app.library.asset_transfer = Some(action);
            app.library.status = status;
        }
        Err(error) => app.library.report(tr_fmt(
            "Could not start duplicate operation: {error}",
            &[("error", &error)],
        )),
    }
}

/// The photos whose files pasting `clipboard` moves to `destination`.
fn moved_photos(
    clipboard: &ImageClipboard,
    destination: &LibraryTransferDestination,
) -> Vec<SidecarTarget> {
    if clipboard.mode != ImageClipboardMode::Cut {
        return Vec::new();
    }
    clipboard
        .assets
        .iter()
        .filter(|asset| !asset_is_at_destination(asset, destination))
        .map(|asset| asset.locator.clone())
        .collect()
}

/// Lets go of the open photo if its file is among the `moved` ones, as its
/// edits would be saved at the old place otherwise, and sends `answer` what
/// becomes of it: for a photo with edits to save, once that has ended
/// (`CalibRawApp::poll_open_photo_to_move`).
fn close_for_move(
    app: &mut CalibRawApp,
    moved: &[SidecarTarget],
    answer: mpsc::Sender<OpenPhotoMove>,
) {
    let moves = |open: &SidecarTarget| moved.iter().any(|photo| photo.same_file(open));
    if let Some(photo) = app.persistence.sidecar_target.clone().filter(moves) {
        app.save_open_snapshots();
        app.save_open_photo();
        app.library.open_photo_to_move = Some(OpenPhotoToMove { photo, answer });
        return;
    }
    let view = app.shown_view();
    let closed = app
        .take_from_develop(moves)
        .map(|photo| PhotoToReopen { photo, view });
    let _ = answer.send(OpenPhotoMove::Goes(closed));
}

pub(super) fn start_image_clipboard_paste(
    app: &mut CalibRawApp,
    destination: LibraryTransferDestination,
    context: &egui::Context,
) {
    if app.library.local_mutation_in_progress() {
        app.library
            .report(tr("Another Library asset transfer is still running."));
        return;
    }
    let Some(clipboard) = app.library.image_clipboard.clone() else {
        app.library.report(tr("Copy or cut Library images first."));
        return;
    };
    let status = tr_fmt(
        "Pasting {paste_label}…",
        &[("paste_label", &clipboard.paste_label())],
    );
    let clipboard = with_each_moved_file_once(clipboard);
    app.settle_library_review_saves();
    save_open_photo_among(app, &clipboard.assets);
    let saved = app.edit_saves_written();
    let moved = moved_photos(&clipboard, &destination);
    let (answer, open) = mpsc::channel();
    let platform = Arc::clone(&app.library.platform);
    let action = FileAction::start(
        context,
        "calibraw-library-paste",
        tr("Paste"),
        status.clone(),
        clipboard.assets.len(),
        move |steps| {
            let _ = saved.recv();
            let open = open.recv().unwrap_or_else(|_| {
                // The app closes.
                steps.cancel();
                OpenPhotoMove::Goes(None)
            });
            run_image_paste(clipboard, destination, open, &*platform, steps)
        },
    );
    match action {
        Ok(action) => {
            let files = moved.iter().map(|photo| photo.with_copy(None)).collect();
            let takes = Some(TakenAway::Photos(files));
            app.library.asset_transfer = Some(action.taking(takes));
            app.library.status = status;
            close_for_move(app, &moved, answer);
        }
        Err(error) => app.library.report(tr_fmt(
            "Could not start Library paste: {error}",
            &[("error", &error)],
        )),
    }
}
