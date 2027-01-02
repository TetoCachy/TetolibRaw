//! Detaching or resetting the open document before library file operations.

use super::*;
use crate::sidecar::SidecarTarget;

impl CalibRawApp {
    /// Closes the open photo when it is a version of the photo file of
    /// `photo`, for a library action on the file, and returns which version
    /// it was.
    pub(crate) fn close_open_version_of(&mut self, photo: &SidecarTarget) -> Option<SidecarTarget> {
        self.close_photo(|open| open.same_file(photo))
    }

    /// The version of the photo file of `photo` that is open or opening.
    pub(crate) fn open_version_of(&self, photo: &SidecarTarget) -> Option<SidecarTarget> {
        let opening = self.develop.running_load.as_ref();
        self.persistence
            .sidecar_target
            .as_ref()
            .or(opening
                .filter(|load| !load.background())
                .map(RunningLoad::target))
            .filter(|open| open.same_file(photo))
            .cloned()
    }

    /// Closes the open photo if it is `photo`, and returns whether it was.
    pub(crate) fn close_if_open(&mut self, photo: &SidecarTarget) -> bool {
        self.close_photo(|open| open == photo).is_some()
    }

    /// Closes the open photo if it `is_meant`, or stops opening it: a load that
    /// finished after the library action would save edits beside files that are
    /// gone. Returns which photo it was.
    pub(crate) fn close_photo(
        &mut self,
        is_meant: impl Fn(&SidecarTarget) -> bool,
    ) -> Option<SidecarTarget> {
        let open = self.persistence.sidecar_target.clone();
        if let Some(open) = open.filter(&is_meant) {
            self.detach_open_photo();
            return Some(open);
        }
        self.stop_opening(is_meant)
    }

    /// Stops opening the photo that opens if it `is_meant`, for a library
    /// action that changes its saved edits, which the load may have read
    /// already. Returns which photo it was, for [`Self::reopen_photo`].
    pub(crate) fn stop_opening(
        &mut self,
        is_meant: impl Fn(&SidecarTarget) -> bool,
    ) -> Option<SidecarTarget> {
        let opening = self
            .develop
            .running_load
            .as_ref()
            // A batch export or a library AI-mask refresh waits for its load.
            .filter(|load| !load.background() && is_meant(load.target()))?
            .target()
            .clone();
        // It opens again at the view it would have had.
        self.preview.pending_view = self.develop.loading_view;
        self.abandon_document_load();
        self.develop_ui.loading_thumbnail.clear();
        self.refresh_status();
        Some(opening)
    }

    /// Stops showing a linked folder; its files stay where they are. An open
    /// photo from it and queued ratings of its photos save first, while
    /// CalibRaw can still write there.
    pub(crate) fn unlink_android_library_folder(&mut self, key: String) {
        // How the Android bridge names a linked folder's photos.
        let photo_prefix = format!("calibraw-tree://{key}/");
        let open_photo_is_there = matches!(
            self.persistence.sidecar_target.as_ref(),
            Some(SidecarTarget::Android(photo)) if photo.raw_uri.starts_with(&photo_prefix)
        );
        if open_photo_is_there {
            self.close_open_photo();
        }
        let platform = std::sync::Arc::clone(&self.platform);
        self.start_library_job(
            LibraryJob::Unlink,
            move || {
                let unlinked = platform.unlink_folder(&key);
                (key, unlinked)
            },
            |app, _, _, (key, unlinked)| {
                if let Err(error) = unlinked {
                    app.report_error(
                        ErrorKind::LinkedFolder,
                        crate::i18n::tr_fmt(
                            "Could not unlink the folder: {error}",
                            &[("error", &error)],
                        ),
                    );
                    return;
                }
                app.library.reload_linked_folders();
                app.library.forget_pinned_linked_folder(&key);
                if app.library.android_root() == key {
                    app.select_android_library_root(String::new());
                }
                app.library.set_status(crate::i18n::tr("Folder unlinked"));
            },
        );
    }

    /// Saves and lets go of the open photo before a library action changes its
    /// files. In the media library its edits are saved before the library job
    /// that follows starts ([`Self::start_library_job`]).
    pub(crate) fn detach_open_photo(&mut self) {
        self.save_open_snapshots();
        if self.caps().has_folders() {
            self.detach_current_sidecar_target_for_library_action();
        } else {
            self.begin_sidecar_open();
        }
    }

    /// Also without a change to save: where the sidecar is gone, only the open
    /// photo still has its snapshots, and a library action would not find them.
    pub(in crate::app) fn save_open_snapshots(&mut self) {
        if !self.snapshots().is_empty() {
            self.commit_edit_history_now();
            self.queue_current_sidecar_save(true);
        }
    }

    fn detach_current_sidecar_target_for_library_action(&mut self) {
        self.flush_sidecar_on_exit();
        let detached_generation = self.persistence.document_generation;
        self.persistence.document_generation = self.persistence.document_generation.wrapping_add(1);
        self.persistence.sidecar_target = None;
        self.persistence.sidecar_saved_revision = None;
        self.persistence.sidecar_failed_revision = None;
        self.persistence.sidecar_autosave_deadline = None;
        self.persistence
            .sidecar_pending
            .retain(|request| request.generation != detached_generation);
    }
}
