//! Ratings and flags: applying a change to photos and saving it.

use super::error_dialogs::ErrorKind;
use super::CalibRawApp;
use crate::i18n::tr;
use crate::sidecar::{OpenPhotoReview, PhotoReview, SidecarTarget};
use crate::ui::library::{
    FinishedReviewSaves, LibraryAsset, LibraryAssetId, ReviewChange, ReviewFeedback, ReviewSave,
};

impl CalibRawApp {
    /// Whether a change to the review of `assets` has to wait, and says so: a
    /// media-library photo among them is loading. Its save would rewrite the
    /// sidecar whole while the photo opens with the edits it held before, and
    /// one of the two would be lost.
    pub(crate) fn review_waits_for_open(&mut self, assets: &[LibraryAsset]) -> bool {
        let loading = self
            .develop
            .running_load
            .as_ref()
            .map(|load| load.target())
            .filter(|target| matches!(target, SidecarTarget::Android(_)))
            .map(LibraryAssetId::from);
        let waits = loading.is_some_and(|loading| assets.iter().any(|asset| asset.id == loading));
        if waits {
            self.announce(tr("Wait for the current photo to finish opening.").to_owned());
        }
        waits
    }

    /// Applies `change` to each photo. The open photo changes through its
    /// document, so its next save keeps the review; the others are saved in
    /// the background. Returns the result when there is one photo.
    pub(crate) fn review_photos(
        &mut self,
        assets: Vec<LibraryAsset>,
        change: ReviewChange,
    ) -> Option<PhotoReview> {
        let single = assets.len() == 1;
        let mut result = None;
        let mut saves = Vec::with_capacity(assets.len());
        for asset in assets {
            let current = self.library_asset_is_current(&asset);
            result = if current {
                self.develop.review = change.apply(self.develop.review);
                Some(self.develop.review)
            } else if matches!(change, ReviewChange::StepRating(_))
                && self.library.review_unread(&asset.id)
            {
                // The step starts from the rating the saver reads.
                None
            } else {
                self.library
                    .review_of(&asset.id)
                    .map(|review| change.apply(review))
            };
            // A media-library document is saved whole, review included.
            if current && matches!(asset.locator, SidecarTarget::Android(_)) {
                self.library
                    .show_saved_review(&asset.id, self.develop.review);
                self.queue_review_sidecar_save();
            } else {
                saves.push(ReviewSave {
                    open: current.then(|| OpenPhotoReview {
                        editing_time_ms: self.raw_editing_time_ms(),
                        snapshots: self.persistence.snapshots.stored().clone(),
                    }),
                    asset,
                    change: change.settled_by(result),
                });
            }
        }
        if let Err(error) = self.library.save_reviews(saves, &self.egui_ctx) {
            self.report_error(ErrorKind::PhotoReview, error);
        }
        result.filter(|_| single)
    }

    /// [`Self::review_photos`] for a rating or flag key, confirmed briefly
    /// on screen because the key gives no other sign of what it did. Returns
    /// whether it changed any photo.
    pub(crate) fn review_photos_from_keyboard(
        &mut self,
        assets: Vec<LibraryAsset>,
        change: ReviewChange,
    ) -> bool {
        let count = assets.len();
        if count == 0 || self.review_waits_for_open(&assets) {
            return false;
        }
        let result = self.review_photos(assets, change);
        let now = self.egui_ctx.input(|input| input.time);
        self.ui.review_feedback = Some(ReviewFeedback::new(change, count, result, now));
        true
    }

    /// Lets queued ratings reach their sidecars before the app closes; no
    /// dialog can show any more, so failures are logged.
    pub(in crate::app) fn finish_library_review_saves_on_exit(&mut self) {
        let deadline = review_save_deadline();
        for failure in self.library.finish_review_saves(None, deadline).failures {
            log::error!("{}: {failure}", ErrorKind::PhotoReview.title());
        }
    }

    /// Lets queued ratings reach their sidecars before something else reads
    /// or writes them: a media-library rating rewrites the whole sidecar, so
    /// a paste or an opened document racing it would lose one of the two.
    pub(crate) fn settle_library_review_saves(&mut self) {
        if self.library.review_saves_pending() {
            let finished = self
                .library
                .finish_review_saves(None, review_save_deadline());
            self.take_finished_review_saves(finished);
        }
    }

    /// [`Self::settle_library_review_saves`] for the ratings of one photo.
    pub(in crate::app) fn settle_review_save_of(&mut self, photo: &LibraryAssetId) {
        if self.library.review_save_pending(photo) {
            let finished = self
                .library
                .finish_review_saves(Some(photo), review_save_deadline());
            self.take_finished_review_saves(finished);
        }
    }

    pub(in crate::app) fn poll_library_review_saves(&mut self) {
        let finished = self.library.poll_review_saves();
        self.take_finished_review_saves(finished);
    }

    /// The open folder photo shows the review its sidecar holds now, and one
    /// that is loading keeps it for when it has opened, as the load may have
    /// read the sidecar before the save.
    fn take_finished_review_saves(&mut self, finished: FinishedReviewSaves) {
        for (photo, review) in finished.reviews {
            match (
                &mut self.develop.running_load,
                &self.persistence.sidecar_target,
            ) {
                (Some(load), _) => load.note_saved_review(&photo, review),
                (None, Some(open @ SidecarTarget::Desktop(_)))
                    if LibraryAssetId::from(open) == photo =>
                {
                    self.develop.review = review;
                }
                _ => {}
            }
        }
        if !finished.failures.is_empty() {
            self.report_error(ErrorKind::PhotoReview, finished.failures.join("\n"));
        }
    }
}

/// How long the app waits for queued ratings before going on without them.
fn review_save_deadline() -> std::time::Instant {
    std::time::Instant::now() + std::time::Duration::from_secs(2)
}
