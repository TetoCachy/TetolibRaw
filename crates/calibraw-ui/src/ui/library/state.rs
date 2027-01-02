use super::*;
use crate::i18n::tr;

mod grid_anchor;
mod hdd_mode;
mod reviews;
mod scan;
mod selection;

pub(super) use grid_anchor::{GridAnchor, GridPass};
pub(crate) use hdd_mode::HddMode;
pub(super) use reviews::ReviewWriter;
pub(crate) use reviews::{FinishedReviewSaves, ReviewSave};
pub(super) use selection::LibrarySelection;

/// Library settings restored from the persisted performance settings.
#[derive(Clone, Debug)]
pub(crate) struct LibraryPreferences {
    /// The manual worker limit, used while `automatic_thumbnail_workers` is off.
    pub(crate) thumbnail_workers: usize,
    pub(crate) automatic_thumbnail_workers: bool,
    /// Folder storage only.
    pub(crate) hdd_mode: HddMode,
    pub(crate) view: LibraryView,
    pub(crate) sort_order: LibrarySortOrder,
    pub(crate) stack_raw_companions: bool,
    pub(crate) pinned_folders: Vec<crate::performance_settings::PinnedFolder>,
}

impl LibraryPreferences {
    /// Clamps the manual worker limit and applies the active worker count to
    /// the shared rendered-thumbnail limit.
    fn thumbnail_workers(&self) -> usize {
        let thumbnail_workers = self
            .thumbnail_workers
            .clamp(1, maximum_thumbnail_worker_count());
        apply_rendered_thumbnail_limit(active_thumbnail_worker_count(
            self.automatic_thumbnail_workers,
            thumbnail_workers,
        ));
        thumbnail_workers
    }
}

fn active_thumbnail_worker_count(automatic: bool, manual: usize) -> usize {
    if automatic {
        automatic_thumbnail_worker_count()
    } else {
        manual
    }
}

fn apply_rendered_thumbnail_limit(active_workers: usize) {
    calibraw_core::thumbnail_cache::set_rendered_thumbnail_worker_limit(
        active_workers.min(MAX_RENDERED_THUMBNAIL_WORKERS),
    );
}

/// A photo's place in the grid's order, noted before photos change their
/// review, which can re-sort them or hide them behind a filter, or go.
pub(crate) struct PhotoPlace {
    photo: LibraryAssetId,
    /// Whether the filters show the photo. Hidden, it still has the place it
    /// sorts to.
    shown: bool,
    /// The photos before it that change too, nearest first, up to one that
    /// does not.
    previous: Vec<LibraryAsset>,
    /// The same after it.
    next: Vec<LibraryAsset>,
}

impl PhotoPlace {
    /// The photo before this one, or after it for `forward`.
    pub(crate) fn neighbour(&self, forward: bool) -> Option<&LibraryAsset> {
        if forward {
            self.next.first()
        } else {
            self.previous.first()
        }
    }

    /// The nearest photo that is not one of those that change, which `changes`
    /// tells again, rather one after this one.
    pub(crate) fn nearest_staying(
        &self,
        changes: impl Fn(&LibraryAsset) -> bool,
    ) -> Option<&LibraryAsset> {
        [&self.next, &self.previous]
            .into_iter()
            .find_map(|photos| photos.last().filter(|photo| !changes(photo)))
    }
}

impl LibraryState {
    /// A library of folders; none is open until the person picks one.
    pub(crate) fn new_desktop(
        platform: Arc<dyn Platform>,
        preferences: LibraryPreferences,
        folder_sidebar_open: bool,
    ) -> Self {
        preferences.hdd_mode.apply();
        Self::with_preferences(
            preferences,
            None,
            folder_sidebar_open,
            tr("Open a folder to build your photo library.").to_owned(),
            platform,
            MediaLibraryState::default(),
        )
    }

    /// The platform's media library, scanned from `selected_folder`.
    pub(crate) fn new_android(
        platform: Arc<dyn Platform>,
        context: &egui::Context,
        preferences: LibraryPreferences,
        selected_root: String,
        selected_folder: String,
    ) -> Self {
        let mut pending_error = None;
        let linked_folders = platform.list_linked_folders().unwrap_or_else(|error| {
            pending_error = Some(error);
            Vec::new()
        });
        let (root, selected_folder) = match platform.select_library_root(&selected_root) {
            Ok(()) => (selected_root, selected_folder),
            Err(error) => {
                pending_error = Some(tr_fmt(
                    "The linked folder used last is no longer available, so the Library is shown instead. ({error})",
                    &[("error", &error)],
                ));
                if let Err(root_error) = platform.select_library_root("") {
                    log::warn!("{root_error}");
                }
                (String::new(), String::new())
            }
        };
        let root_location = platform.library_location().unwrap_or_else(|error| {
            log::warn!("{error}");
            "Android/media/de.duecki.calibraw/.library".to_owned()
        });
        let selected_folder = match platform.select_library_folder(&selected_folder) {
            Ok(()) => selected_folder,
            Err(error) => {
                log::warn!("{error}");
                if let Err(root_error) = platform.select_library_folder("") {
                    log::warn!("{root_error}");
                }
                String::new()
            }
        };
        let location = android_library_location_label(&root_location, &selected_folder);
        let mut state = Self::with_preferences(
            preferences,
            Some(location),
            false,
            String::new(),
            platform,
            MediaLibraryState {
                root_location,
                folder: selected_folder.clone(),
                trees: HashMap::from([(
                    root.clone(),
                    FolderTree {
                        expanded: android_folder_ancestors(&selected_folder),
                        ..FolderTree::default()
                    },
                )]),
                folder_name_dialog: None,
                root,
                linked_folders,
                unavailable_roots: HashSet::new(),
                link_dialog: false,
                unlink_dialog: None,
                pending_error,
                tree_walk: None,
                tree_walk_due: false,
            },
        );
        state.refresh(context);
        state
    }

    /// A library with nothing scanned yet, shared by both kinds of storage.
    fn with_preferences(
        preferences: LibraryPreferences,
        location: Option<String>,
        folder_sidebar_open: bool,
        status: String,
        platform: Arc<dyn Platform>,
        media: MediaLibraryState,
    ) -> Self {
        let thumbnail_workers = preferences.thumbnail_workers();
        let LibraryPreferences {
            view,
            sort_order,
            stack_raw_companions,
            automatic_thumbnail_workers,
            hdd_mode,
            pinned_folders,
            ..
        } = preferences;
        Self {
            location,
            folder: None,
            root_folder: None,
            folder_tree: None,
            expanded_folders: HashSet::new(),
            folder_sidebar_open,
            pinned: PinnedFolders::new(pinned_folders),
            platform,
            media,
            entries: Vec::new(),
            entry_indices: HashMap::new(),
            event_receiver: None,
            request_sender: None,
            generation: Arc::new(AtomicU64::new(0)),
            decoding_paused: Arc::new(AtomicBool::new(false)),
            decode_gate: Arc::new(RwLock::new(())),
            thumbnail_progress: ThumbnailBackgroundProgress::default(),
            late_reviews: Arc::default(),
            developed: DevelopedRenders::default(),
            focus: LibraryFocus::default(),
            saved_edits_gpu: None,
            scanning: false,
            catalog_ready: false,
            status,
            reported: Vec::new(),
            usage_clock: 0,
            thumbnail_workers,
            automatic_thumbnail_workers,
            hdd_mode,
            sort_order,
            view,
            search_query: String::new(),
            photo_filter: LibraryPhotoFilter::default(),
            stack_raw_companions,
            raw_companions: RawCompanions::default(),
            selection: LibrarySelection::default(),
            grid_anchor: GridAnchor::default(),
            reviews: ReviewWriter::default(),
            image_clipboard: None,
            adjustment_clipboard: None,
            chosen_copy_selection: None,
            asset_transfer: None,
            moved_open_photo: None,
            open_photo_to_move: None,
            taken_away: None,
            lists_equipment: false,
            merge: None,
            merge_dialog: None,
            merge_choices: HashMap::new(),
            raw_import: None,
            folder_operation: None,
            folder_clipboard: None,
            folder_name_dialog: None,
            folder_delete_confirmation: None,
            folder_move_confirmation: None,
            delete_confirmation: None,
            permanent_delete_confirmation: None,
            raw_name_dialog: None,
            select_by_list: None,
            export_dialog: None,
            adjustment_copy_dialog: None,
            adjustment_paste_dialog: None,
            batch_edit_dialog: None,
            ai_mask_refresh_prompt: None,
        }
    }

    pub(crate) fn status(&self) -> &str {
        &self.status
    }

    pub(crate) fn set_status(&mut self, status: impl Into<String>) {
        self.status = status.into();
    }

    /// Sets the status to what an action did, or why it did nothing, and has
    /// it shown over every tab.
    pub(super) fn report(&mut self, status: impl Into<String>) {
        self.status = status.into();
        self.reported.push(self.status.clone());
    }

    /// The photo closed because a paste moved its file, where it is now.
    pub(crate) fn take_moved_open_photo(&mut self) -> Option<PhotoToReopen> {
        self.moved_open_photo.take()
    }

    /// The open photo whose last edits the running paste waits for.
    pub(crate) fn open_photo_to_move(&self) -> Option<&SidecarTarget> {
        self.open_photo_to_move.as_ref().map(|moving| &moving.photo)
    }

    pub(crate) fn answer_open_photo_to_move(&mut self, answer: OpenPhotoMove) {
        if let Some(moving) = self.open_photo_to_move.take() {
            let _ = moving.answer.send(answer);
        }
    }

    /// Whether the running file action moves or deletes the file of `photo`.
    pub(crate) fn takes_away(&self, photo: &SidecarTarget) -> bool {
        match &self.taken_away {
            Some(TakenAway::Photos(photos)) => {
                self.asset_transfer.is_some() && photos.iter().any(|moved| moved.same_file(photo))
            }
            Some(TakenAway::Folder(folder)) => {
                self.folder_operation.is_some()
                    && matches!(photo, SidecarTarget::Desktop(photo) if photo.path().starts_with(folder))
            }
            None => false,
        }
    }

    pub(crate) fn take_reported(&mut self) -> Vec<String> {
        std::mem::take(&mut self.reported)
    }

    pub(crate) fn has_copied_adjustments(&self) -> bool {
        self.adjustment_clipboard.is_some()
    }

    pub(crate) fn install_adjustment_clipboard(
        &mut self,
        edits: crate::sidecar::EditState,
        selection: crate::sidecar::EditSelection,
    ) {
        self.adjustment_clipboard = Some(AdjustmentClipboard { edits, selection });
    }

    /// Opens the dialog that chooses which of `edits`, the settings of
    /// `asset`, to copy. It starts with the last choice made there, or with
    /// `default` before the first.
    pub(crate) fn open_adjustment_copy_dialog(
        &mut self,
        asset: LibraryAsset,
        edits: crate::sidecar::EditState,
        default: crate::sidecar::EditSelection,
    ) {
        self.adjustment_copy_dialog = Some(LibraryAdjustmentCopyDialog {
            asset,
            edits: Box::new(edits),
            selection: self.chosen_copy_selection.unwrap_or(default),
        });
    }

    /// Opens the dialog that chooses what to change on `assets`, with the
    /// choices in `edit`.
    pub(crate) fn open_batch_edit_dialog(
        &mut self,
        assets: Vec<LibraryAsset>,
        edit: crate::sidecar::BatchEdit,
    ) {
        self.batch_edit_dialog = Some(LibraryBatchEditDialog {
            assets,
            edit,
            rename: None,
        });
    }

    /// Whether a dialog asks which adjustments to copy, how to paste them, or
    /// what to change on the selected photos.
    pub(crate) fn asks_about_adjustments(&self) -> bool {
        self.adjustment_copy_dialog.is_some()
            || self.adjustment_paste_dialog.is_some()
            || self.batch_edit_dialog.is_some()
    }

    /// Closes the dialog Android's Back closes before it leaves the
    /// selection.
    pub(crate) fn dismiss_selection_dialog(&mut self) -> bool {
        self.adjustment_copy_dialog.take().is_some()
            || self.adjustment_paste_dialog.take().is_some()
            || self.select_by_list.take().is_some()
            || self.batch_edit_dialog.take().is_some()
            || self
                .merge_dialog
                .take_if(|dialog| !dialog.awaits_consent())
                .is_some()
    }

    pub(crate) fn transient_dialog_open(&self) -> bool {
        let common = self.delete_confirmation.is_some()
            || self.permanent_delete_confirmation.is_some()
            || self.raw_name_dialog.is_some()
            || self.select_by_list.is_some()
            || self.export_dialog.is_some()
            || self.asks_about_adjustments()
            || self.ai_mask_refresh_prompt.is_some()
            || self.merge_dialog.is_some();
        common
            || self.folder_name_dialog.is_some()
            || self.folder_delete_confirmation.is_some()
            || self.folder_move_confirmation.is_some()
            || self.media.folder_name_dialog.is_some()
            || self.media.link_dialog
            || self.media.unlink_dialog.is_some()
    }

    pub(crate) fn local_mutation_in_progress(&self) -> bool {
        self.file_action_running() || self.merge.is_some()
    }

    pub(crate) fn search_query_mut(&mut self) -> &mut String {
        &mut self.search_query
    }

    pub(crate) fn clear_search(&mut self) {
        self.search_query.clear();
    }

    pub(crate) fn search_active(&self) -> bool {
        !library_search_terms(&self.search_query).is_empty()
    }

    /// Shows every photo of the folder again.
    pub(crate) fn clear_search_and_filters(&mut self) {
        self.clear_search();
        self.photo_filter = LibraryPhotoFilter::default();
    }

    /// Whether the folder has photos, which the search and filters may hide.
    pub(crate) fn has_photos(&self) -> bool {
        !self.entries.is_empty()
    }

    /// Entry indices the grid and the filmstrip show, ascending.
    pub(crate) fn visible_entry_indices(&self) -> Vec<usize> {
        let terms = library_search_terms(&self.search_query);
        self.entries
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| self.shows_entry(entry, &terms).then_some(index))
            .collect()
    }

    /// Whether the search for `terms` and the filters show `entry`.
    fn shows_entry(&self, entry: &LibraryEntry, terms: &[String]) -> bool {
        library_filename_matches(&entry.lowercase_name, terms)
            && self
                .photo_filter
                .matches(&entry.asset.metadata, entry.focus.verdict())
            && !self.hides_raw_companion(&entry.asset.id)
    }

    /// Whether the grid and the filmstrip show `photo`.
    pub(crate) fn shows_photo(&self, photo: &LibraryAssetId) -> bool {
        let terms = library_search_terms(&self.search_query);
        self.filmstrip_index(photo)
            .is_some_and(|index| self.shows_entry(&self.entries[index], &terms))
    }

    /// Entry indices of the photos that the filters may show, or whose camera
    /// and lens join the list on screen, once the thumbnail workers have read
    /// them in this scan.
    pub(super) fn unread_entry_indices(&self) -> Vec<usize> {
        // Nobody reads them without the workers.
        if !(self.photo_filter.active() || self.lists_equipment) || self.request_sender.is_none() {
            return Vec::new();
        }
        let terms = library_search_terms(&self.search_query);
        let filters_wait = |entry: &LibraryEntry| {
            self.photo_filter.waits_for(&entry.asset.metadata)
                && library_filename_matches(&entry.lowercase_name, &terms)
                && !self.hides_raw_companion(&entry.asset.id)
        };
        let unread = |entry: &LibraryEntry| {
            entry.thumbnail_loads_received == 0
                && (filters_wait(entry) || self.lists_equipment && entry.equipment_unread())
        };
        self.entries
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| unread(entry).then_some(index))
            .collect()
    }

    /// Whether the filters wait for the focus of photos not checked yet.
    pub(crate) fn filters_wait_for_focus(&self) -> bool {
        self.photo_filter.possibly_soft() && self.focus_progress(false).is_some()
    }

    /// The cameras or lenses the photos name, for their filter to offer;
    /// `None` when some name none.
    pub(super) fn equipment_names(&self, equipment: Equipment) -> BTreeSet<Option<String>> {
        let names: BTreeSet<_> = self
            .entries
            .iter()
            .map(|entry| equipment.of(&entry.asset.metadata))
            .collect();
        names.into_iter().cloned().collect()
    }

    /// Whether [`Self::equipment_names`] may still grow, as the workers have
    /// not read every photo yet.
    pub(super) fn equipment_unread(&self) -> bool {
        let unread =
            |entry: &LibraryEntry| entry.thumbnail_loads_received == 0 && entry.equipment_unread();
        self.request_sender.is_some() && self.entries.iter().any(unread)
    }

    /// Notes whether the cameras or lenses are on screen, whose photos the
    /// filmstrip then reads ([`Self::read_for_filters`]).
    pub(super) fn set_lists_equipment(&mut self, lists: bool, context: &egui::Context) {
        if std::mem::replace(&mut self.lists_equipment, lists) != lists {
            context.request_repaint();
        }
    }

    /// Where `photo` is in the grid's order, before the photos change that
    /// `changes` tells; `None` when the library does not have it.
    pub(crate) fn place_of(
        &self,
        photo: &LibraryAssetId,
        changes: impl Fn(&LibraryAsset) -> bool,
    ) -> Option<PhotoPlace> {
        let index = self.filmstrip_index(photo)?;
        let visible = self.visible_entry_indices();
        let (before, after) = match visible.binary_search(&index) {
            Ok(position) => (position, position + 1),
            Err(position) => (position, position),
        };
        let nearest = |photos: &mut dyn Iterator<Item = &usize>| {
            let mut nearest = Vec::new();
            for &index in photos {
                let asset = &self.entries[index].asset;
                nearest.push(asset.clone());
                if !changes(asset) {
                    break;
                }
            }
            nearest
        };
        Some(PhotoPlace {
            photo: photo.clone(),
            shown: before != after,
            previous: nearest(&mut visible[..before].iter().rev()),
            next: nearest(&mut visible[after..].iter()),
        })
    }

    /// The photo to go on to from the one at `place` once the reviews have
    /// changed: the next one with `advance`, and the nearest one still shown,
    /// rather one after it, when the filters hide the photo now.
    pub(crate) fn photo_after_review(
        &self,
        place: PhotoPlace,
        advance: bool,
    ) -> Option<LibraryAsset> {
        let hidden = place.shown && !self.shows_photo(&place.photo);
        if !advance && !hidden {
            return None;
        }
        let shown = |photos: Vec<LibraryAsset>| {
            photos.into_iter().find(|asset| self.shows_photo(&asset.id))
        };
        shown(place.next).or_else(|| shown(place.previous).filter(|_| hidden))
    }

    pub(crate) fn filmstrip_item_aspect(&self, index: usize) -> f32 {
        self.entries
            .get(index)
            .and_then(|entry| entry.layout_size.or(entry.thumbnail_size))
            .and_then(|[width, height]| {
                (width > 0 && height > 0).then_some(width as f32 / height as f32)
            })
            .filter(|aspect| aspect.is_finite() && *aspect > 0.0)
            .unwrap_or(1.5)
    }

    pub(crate) fn filmstrip_item(&self, index: usize) -> Option<FilmstripItem> {
        let entry = self.entries.get(index)?;
        Some(FilmstripItem {
            asset: entry.asset.clone(),
            texture: entry.texture.clone(),
            thumbnail_size: entry.thumbnail_size,
            developed_thumbnail_pending: entry.edits.is_stale(),
        })
    }

    pub(crate) fn filmstrip_index(&self, asset: &LibraryAssetId) -> Option<usize> {
        self.entry_indices.get(asset).copied()
    }

    /// Photos in the folder, counting each stacked RAW+JPEG pair once.
    pub(super) fn photo_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|entry| !self.hides_raw_companion(&entry.asset.id))
            .count()
    }

    pub(crate) fn stacks_raw_companions(&self) -> bool {
        self.stack_raw_companions
    }

    pub(crate) fn set_stack_raw_companions(&mut self, stack: bool) -> bool {
        if self.stack_raw_companions == stack {
            return false;
        }
        self.stack_raw_companions = stack;
        self.retain_visible_selection(&self.visible_entry_indices());
        true
    }

    pub(super) fn hides_raw_companion(&self, asset: &LibraryAssetId) -> bool {
        self.stack_raw_companions && self.raw_companions.is_companion(asset)
    }

    /// The JPEGs hidden behind the RAWs among `assets`.
    pub(super) fn hidden_companions_of(&self, assets: &[LibraryAsset]) -> Vec<LibraryAsset> {
        let photos: HashSet<_> = assets.iter().map(pair_key).collect();
        self.entries
            .iter()
            .map(|entry| &entry.asset)
            .filter(|asset| {
                self.hides_raw_companion(&asset.id) && photos.contains(&pair_key(asset))
            })
            .cloned()
            .collect()
    }

    /// The names ([`pair_key`]) of the photos other than `files`, each with the
    /// file name of one that has it.
    pub(super) fn names_of_others(
        &self,
        files: &[LibraryAsset],
    ) -> HashMap<(String, String), String> {
        let files: HashSet<_> = files
            .iter()
            .map(|asset| LibraryAssetId::from(&asset.locator.with_copy(None)))
            .collect();
        self.entries
            .iter()
            .map(|entry| &entry.asset)
            .filter(|asset| !files.contains(&LibraryAssetId::from(&asset.locator.with_copy(None))))
            .map(|asset| (pair_key(asset), asset.locator.file_name().into_owned()))
            .collect()
    }

    /// Rendered formats stacked under the RAW `asset`, for its hover details.
    pub(super) fn stacked_formats(
        &self,
        asset: &LibraryAssetId,
    ) -> &[crate::pipeline::RenderedImageFormat] {
        if self.stack_raw_companions {
            self.raw_companions.paired_formats(asset)
        } else {
            &[]
        }
    }

    /// The manual worker limit, kept while the count is automatic.
    pub(crate) fn thumbnail_worker_count(&self) -> usize {
        self.thumbnail_workers
    }

    pub(crate) fn automatic_thumbnail_workers(&self) -> bool {
        self.automatic_thumbnail_workers
    }

    /// Workers the next indexing pass starts.
    pub(crate) fn active_thumbnail_worker_count(&self) -> usize {
        active_thumbnail_worker_count(self.automatic_thumbnail_workers, self.thumbnail_workers)
    }

    /// Whether a folder scan is running; thumbnails load after it finishes.
    pub(crate) fn is_scanning(&self) -> bool {
        self.scanning
    }

    /// Gives the library the editor's GPU device for rendering saved edits.
    pub(crate) fn set_saved_edits_gpu(&mut self, gpu: crate::app::SavedEditsGpu) {
        self.saved_edits_gpu = Some(gpu);
    }

    pub(crate) fn saved_edits_gpu(&self) -> Option<&crate::app::SavedEditsGpu> {
        self.saved_edits_gpu.as_ref()
    }

    /// The ratings being read, or after them the previews loading, or after
    /// those the saved edits rendering, or at last the photos being read for
    /// their focus.
    pub(crate) fn thumbnail_background_progress(&self) -> Option<ThumbnailProgress> {
        let paused = self.decoding_paused.load(Ordering::Acquire);
        self.late_reviews
            .progress()
            .or_else(|| self.thumbnail_progress.snapshot(paused))
            .or_else(|| self.developed_render_progress(paused))
            .or_else(|| self.focus_progress(paused))
    }

    pub(crate) fn view(&self) -> LibraryView {
        self.view
    }

    /// Returns whether the view changed. Showing or leaving out subfolders
    /// scans the folder again; the grid keeps its photos until that arrives.
    pub(crate) fn set_view(&mut self, view: LibraryView, context: &egui::Context) -> bool {
        if self.view == view {
            return false;
        }
        let rescan = self.view.include_subfolders != view.include_subfolders;
        self.view = view;
        if rescan && self.location.is_some() {
            self.rescan(context);
        }
        true
    }

    pub(crate) fn sort_order(&self) -> LibrarySortOrder {
        self.sort_order
    }

    pub(crate) fn set_sort_order(&mut self, sort_order: LibrarySortOrder) -> bool {
        if self.sort_order == sort_order {
            return false;
        }
        self.sort_order = sort_order;
        self.sort_entries();
        true
    }

    /// Empties the grid for another folder until its scan arrives.
    pub(super) fn reset_folder_contents(&mut self) {
        self.entries.clear();
        self.entry_indices.clear();
        self.reset_selection();
        self.close_quick_preview();
        self.catalog_ready = false;
    }

    fn sorts_by_review(&self) -> bool {
        matches!(
            self.sort_order.key,
            LibrarySortKey::Rating | LibrarySortKey::Flag
        )
    }

    fn sorts_by_edit_state(&self) -> bool {
        self.sort_order.key == LibrarySortKey::Edits
    }

    /// The photo's review as the library shows it.
    pub(crate) fn review_of(
        &self,
        asset_id: &LibraryAssetId,
    ) -> Option<crate::sidecar::PhotoReview> {
        let index = *self.entry_indices.get(asset_id)?;
        Some(self.entries[index].review())
    }

    /// Whether the photo's rating is still to be read.
    pub(crate) fn review_unread(&self, asset_id: &LibraryAssetId) -> bool {
        self.entry_indices
            .get(asset_id)
            .is_some_and(|index| self.entries[*index].asset.metadata.review_unread)
    }

    /// Shows `review` for the photo; returns whether that changed the order
    /// the grid sorts by.
    pub(super) fn show_review(
        &mut self,
        asset_id: &LibraryAssetId,
        review: crate::sidecar::PhotoReview,
    ) -> bool {
        let Some(index) = self.entry_indices.get(asset_id).copied() else {
            return false;
        };
        let metadata = &mut self.entries[index].asset.metadata;
        let changed = metadata.review != review;
        metadata.review = review;
        metadata.review_unread = false;
        changed && self.sorts_by_review()
    }

    /// Shows whether the photo's saved edits differ from its start; returns
    /// whether that changed the order the grid sorts by.
    pub(super) fn show_edit_state(&mut self, asset_id: &LibraryAssetId, edited: bool) -> bool {
        let Some(index) = self.entry_indices.get(asset_id).copied() else {
            return false;
        };
        let metadata = &mut self.entries[index].asset.metadata;
        let changed = metadata.edited != edited;
        metadata.edited = edited;
        changed && self.sorts_by_edit_state()
    }

    /// Shows whether the photo's saved edits now differ from its start,
    /// re-sorting when needed.
    pub(crate) fn show_saved_edit_state(&mut self, asset_id: &LibraryAssetId, edited: bool) {
        if self.show_edit_state(asset_id, edited) {
            self.sort_entries();
        }
    }

    /// Shows a review saved outside the library, re-sorting when needed.
    pub(crate) fn show_saved_review(
        &mut self,
        asset_id: &LibraryAssetId,
        review: crate::sidecar::PhotoReview,
    ) {
        if self.show_review(asset_id, review) {
            self.sort_entries();
        }
    }

    pub(super) fn sort_entries(&mut self) {
        let sort_order = self.sort_order;
        self.entries
            .sort_by(|left, right| compare_library_entries(left, right, sort_order));
        self.rebuild_entry_indices();
    }

    pub(super) fn rebuild_entry_indices(&mut self) {
        self.entry_indices = self
            .entries
            .iter()
            .enumerate()
            .map(|(index, entry)| (entry.asset.id.clone(), index))
            .collect();
        self.raw_companions = RawCompanions::index(self.entries.iter().map(|entry| &entry.asset));
    }

    pub(crate) fn set_thumbnail_worker_count(&mut self, workers: usize, context: &egui::Context) {
        let workers = workers.clamp(1, maximum_thumbnail_worker_count());
        if self.thumbnail_workers == workers {
            return;
        }
        let previous_active = self.active_thumbnail_worker_count();
        self.thumbnail_workers = workers;
        self.restart_if_active_workers_changed(previous_active, context);
    }

    pub(crate) fn set_automatic_thumbnail_workers(
        &mut self,
        automatic: bool,
        context: &egui::Context,
    ) {
        if self.automatic_thumbnail_workers == automatic {
            return;
        }
        let previous_active = self.active_thumbnail_worker_count();
        self.automatic_thumbnail_workers = automatic;
        self.restart_if_active_workers_changed(previous_active, context);
    }

    fn restart_if_active_workers_changed(
        &mut self,
        previous_active: usize,
        context: &egui::Context,
    ) {
        let active = self.active_thumbnail_worker_count();
        if active == previous_active {
            return;
        }
        apply_rendered_thumbnail_limit(active);
        if self.location.is_some() {
            self.refresh(context);
        }
    }

    pub(crate) fn prepare_for_develop(&mut self) {
        self.decoding_paused.store(true, Ordering::Release);
        // Its photo renders again when the library is shown.
        self.developed.cancel();
        self.pause_focus_work();
        if self.platform.caps().constrained_memory() {
            self.evict_textures_to_limit(ANDROID_DEVELOP_TEXTURE_CACHE_LIMIT);
        }
    }

    pub(crate) fn decode_gate(&self) -> Arc<RwLock<()>> {
        Arc::clone(&self.decode_gate)
    }

    pub(crate) fn prepare_for_thumbnail_cache_clear(&mut self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        self.developed.cancel();
        self.event_receiver = None;
        self.request_sender = None;
        self.thumbnail_progress = ThumbnailBackgroundProgress::default();
        self.late_reviews = Arc::default();
        self.scanning = false;
        self.usage_clock = 0;
        for entry in &mut self.entries {
            entry.texture = None;
            entry.resident_thumbnail = None;
            entry.texture_is_resident = false;
            entry.thumbnail_size = None;
            entry.thumbnail_error = None;
            entry.thumbnail_failures = 0;
            entry.thumbnail_retry_after = None;
            entry.thumbnail_queued = false;
            entry.thumbnail_loads_received = 0;
            entry.edits = ThumbnailEdits::Unedited;
            entry.shows_render = false;
            entry.last_used = 0;
        }
        self.forget_focus();
    }

    pub(super) fn resume_thumbnail_decoding(&self) {
        self.decoding_paused.store(false, Ordering::Release);
    }
}

pub(super) fn library_search_terms(query: &str) -> Vec<String> {
    query
        .split(',')
        .map(str::trim)
        .filter(|term| !term.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// Whether a file name, in lower case, matches one of the `terms` of a search.
fn library_filename_matches(lowercase_name: &str, terms: &[String]) -> bool {
    terms.is_empty() || terms.iter().any(|term| lowercase_name.contains(term))
}
