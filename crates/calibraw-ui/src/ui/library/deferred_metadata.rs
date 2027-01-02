//! What a library scan did not find in its folders' caches, filled in by the
//! thumbnail workers: display metadata, and in the media library the
//! summaries of sidecars and the XMP reviews that changed.
//!
//! A scan reads only the folder listings and the folder caches, so the
//! catalog appears at once; a desktop folder's also reads the sidecars, and
//! the XMP reviews that changed once the catalog shows
//! ([`DeferredFolderMetadata::read_xmp_reviews`]). A worker reads what is
//! missing from the same open as the embedded preview where it can, and
//! records it here. A scan that includes subfolders keeps one cache per folder
//! its photos are in.

use super::*;
use crate::sidecar::xmp_review::{read_photo_xmp_review, XmpReview, XmpSidecarName};
use crate::sidecar::{load_sidecar_metadata_with, PhotoReview, SidecarSummary};
use crate::ui::capture_format::equipment_name;
use calibraw_core::display_metadata_cache::{FileStamp, FolderDisplayMetadataCache, XmpSources};
use calibraw_core::pipeline::RawDisplayMetadata;
use std::ffi::OsStr;
use std::sync::atomic::AtomicUsize;
use std::sync::{MutexGuard, PoisonError};

/// Entries recorded since the folder caches were last written; bounds the work
/// lost when the app closes during indexing.
const SAVE_INTERVAL: usize = 32;
/// How often the library shows what the pass over unread XMP found.
const REVIEW_PROGRESS_INTERVAL: Duration = Duration::from_millis(100);
/// How often that pass writes the folder caches, which are written whole.
const REVIEW_SAVE_INTERVAL: Duration = Duration::from_secs(5);
/// Lets another thread take the serialized-read gate between two reads.
const SERIALIZED_READ_PAUSE: Duration = Duration::from_millis(1);

/// What the folder listing and its cache say about a photo's sidecar.
#[derive(Clone, Debug)]
pub(in crate::ui::library) enum PhotoSidecar {
    /// The platform lists no sidecars, so the photo's is read to find out.
    Unlisted,
    Absent,
    Summarized(SidecarSummary),
    /// Changed since it was summarised, or never was: read it, then record
    /// its summary with [`DeferredFolderMetadata::record_sidecar`].
    Unread(FileStamp),
}

/// What the folder listing and its cache say about the review a photo's XMP
/// records.
#[derive(Clone, Debug)]
pub(in crate::ui::library) enum PhotoXmp {
    /// Not known: the platform lists no XMP sidecars, or the settings did not
    /// read XMP for the photo when its folder was listed.
    Unknown,
    Read(XmpReview),
    /// What it is read from changed since it was read, or it never was: read
    /// it, then record it with [`DeferredFolderMetadata::record_xmp`].
    Unread(XmpSources),
}

impl PhotoXmp {
    /// The review the photo's XMP records, when it is known.
    pub(in crate::ui::library) fn known(&self) -> Option<XmpReview> {
        match self {
            Self::Read(review) => Some(review.clone()),
            Self::Unknown | Self::Unread(_) => None,
        }
    }

    const fn is_unread(&self) -> bool {
        matches!(self, Self::Unread(_))
    }
}

/// What the listing and its folder's cache say about a media-library photo.
#[derive(Clone, Debug)]
struct ListedPhoto {
    key: CacheKey,
    copy: Option<VirtualCopy>,
    sidecar: PhotoSidecar,
    xmp: PhotoXmp,
}

impl ListedPhoto {
    /// How many of its sidecar and XMP review are left for the workers.
    fn unread(&self) -> usize {
        usize::from(matches!(self.sidecar, PhotoSidecar::Unread(_)))
            + usize::from(self.xmp.is_unread())
    }
}

/// One of the scan's folder caches, returned by
/// [`DeferredFolderMetadata::add_folder`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui::library) struct FolderSlot(usize);

/// Where a photo's cache entries are kept: its folder's cache, under its file
/// name.
#[derive(Clone, Debug)]
struct CacheKey {
    folder: FolderSlot,
    file_name: OsString,
}

/// A desktop photo whose XMP changed since its review was read, or whose
/// review never was.
pub(in crate::ui::library) struct UnreadXmp {
    asset: LibraryAssetId,
    photo: PhotoFile,
    key: CacheKey,
    /// `None` when the photo's version is unknown, so that what is read is
    /// not cached.
    sources: Option<XmpSources>,
    /// What the catalog shows meanwhile.
    shown: PhotoReview,
}

/// A review read after the catalog was sent.
pub(in crate::ui::library) struct LateReview {
    pub(in crate::ui::library) asset: LibraryAssetId,
    /// What the catalog shows until then.
    pub(in crate::ui::library) shown: PhotoReview,
    pub(in crate::ui::library) review: PhotoReview,
}

/// What the scan thread's pass over unread XMP
/// ([`DeferredFolderMetadata::read_xmp_reviews`]) hands the library.
#[derive(Default)]
pub(in crate::ui::library) struct LateReviews {
    total: AtomicUsize,
    read: AtomicUsize,
    found: Mutex<Vec<LateReview>>,
}

impl LateReviews {
    fn found(&self) -> MutexGuard<'_, Vec<LateReview>> {
        // Every update leaves the list consistent, so a poisoned lock is usable.
        self.found.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The reviews found since the last call.
    pub(in crate::ui::library) fn take(&self) -> Vec<LateReview> {
        std::mem::take(&mut *self.found())
    }

    /// The photos read, while some are left.
    pub(in crate::ui::library) fn progress(&self) -> Option<ThumbnailProgress> {
        let total = self.total.load(Ordering::Acquire);
        let completed = self.read.load(Ordering::Acquire);
        (completed < total).then_some(ThumbnailProgress {
            stage: ThumbnailStage::Ratings,
            completed,
            total,
            paused: false,
        })
    }
}

pub(in crate::ui::library) struct DeferredFolderMetadata {
    state: Mutex<DeferredState>,
    /// The platform's sidecar write count before the folder was listed: a
    /// sidecar the app wrote after it is newer than its entry in `sidecars`.
    sidecar_writes_before_listing: u64,
}

struct DeferredState {
    caches: Vec<FolderDisplayMetadataCache>,
    /// Photos whose display metadata is unread, with the stamp that validates
    /// a cache entry; photos without a stamp are read but never cached.
    pending: HashMap<LibraryAssetId, (CacheKey, Option<FileStamp>)>,
    /// Media-library photos' sidecars and XMP reviews. A desktop folder leaves
    /// this empty ([`DeferredFolderMetadata::read_sidecar`]).
    listed: HashMap<LibraryAssetId, ListedPhoto>,
    /// Sidecars and XMP reviews in `listed` left to the workers.
    unread: usize,
    unsaved: usize,
}

impl DeferredFolderMetadata {
    /// Nothing deferred yet, for a listing taken after the platform had made
    /// `sidecar_writes_before_listing` sidecar writes (0 where sidecars are
    /// not listed).
    pub(in crate::ui::library) fn new(sidecar_writes_before_listing: u64) -> Self {
        Self {
            state: Mutex::new(DeferredState {
                caches: Vec::new(),
                pending: HashMap::new(),
                listed: HashMap::new(),
                unread: 0,
                unsaved: 0,
            }),
            sidecar_writes_before_listing,
        }
    }

    /// Takes over the cache of one scanned folder.
    pub(in crate::ui::library) fn add_folder(
        &mut self,
        cache: FolderDisplayMetadataCache,
    ) -> FolderSlot {
        let caches = &mut self.state_mut().caches;
        caches.push(cache);
        FolderSlot(caches.len() - 1)
    }

    /// The cache of `folder`, for the scan's lookups before workers start.
    pub(in crate::ui::library) fn cache_mut(
        &mut self,
        folder: FolderSlot,
    ) -> &mut FolderDisplayMetadataCache {
        &mut self.state_mut().caches[folder.0]
    }

    /// Reads the sidecar of `asset`, a desktop photo called `file_name` in
    /// `folder`, for its review and edit state. What its XMP records comes
    /// from the folder's cache; the photo is returned when that lacks it for
    /// the `sources` the scan found, as an embedded packet takes opening it.
    /// Until it is read, the photo has its review in `shown`, or else its
    /// sidecar's.
    pub(in crate::ui::library) fn read_sidecar(
        &mut self,
        asset: &mut LibraryAsset,
        folder: FolderSlot,
        file_name: &OsStr,
        sources: impl FnOnce(XmpSidecarName) -> Option<XmpSources>,
        shown: &HashMap<LibraryAssetId, PhotoReview>,
    ) -> Option<UnreadXmp> {
        let SidecarTarget::Desktop(photo) = &asset.locator else {
            return None;
        };
        let mut unread = None;
        let sidecar = load_sidecar_metadata_with(photo, |preferred| {
            let sources = sources(preferred);
            let cached =
                sources.and_then(|sources| self.cache_mut(folder).xmp_review(file_name, &sources));
            if cached.is_none() {
                unread = Some(sources);
            }
            cached
        });
        match sidecar {
            Ok(sidecar) => {
                asset.metadata.review = sidecar.review;
                asset.metadata.edited = sidecar.edited;
            }
            Err(error) => {
                log::warn!("Could not read review for {}: {error}", asset.display_path);
            }
        }
        let sources = unread?;
        if let Some(review) = shown.get(&asset.id) {
            asset.metadata.review = *review;
        }
        Some(UnreadXmp {
            asset: asset.id.clone(),
            photo: photo.clone(),
            key: CacheKey {
                folder,
                file_name: file_name.to_owned(),
            },
            sources,
            shown: asset.metadata.review,
        })
    }

    /// Reads the reviews of `unread` and hands `late` those that differ from
    /// what the catalog shows, calling `progressed` now and then. A pass of
    /// its own finds them sooner than the thumbnail workers, which open the
    /// photos too: it reads a few headers of each. What was read is kept for
    /// the next scan, also when `is_cancelled` ends it early.
    pub(in crate::ui::library) fn read_xmp_reviews(
        &self,
        unread: Vec<UnreadXmp>,
        late: &LateReviews,
        decode_gate: &RwLock<()>,
        is_cancelled: impl Fn() -> bool,
        progressed: impl Fn(),
    ) {
        if unread.is_empty() {
            return;
        }
        late.total.store(unread.len(), Ordering::Release);
        let mut last_progress = Instant::now();
        let mut last_save = Instant::now();
        for photo in unread {
            if is_cancelled() {
                break;
            }
            let mut recorded = None;
            // The sidecar is read again, as a rating saved meanwhile counts
            // instead of the XMP.
            let sidecar = load_sidecar_metadata_with(&photo.photo, |preferred| {
                let read = {
                    // An interactive decode runs alone.
                    let _decoding = decode_gate.read().unwrap_or_else(PoisonError::into_inner);
                    calibraw_core::serialized_reads::run(|| {
                        read_photo_xmp_review(photo.photo.path(), preferred)
                    })
                };
                let review = read.review.clone();
                recorded = Some((preferred, read));
                Some(review)
            });
            if let (Some((preferred, read)), Some(sources)) = (recorded, photo.sources) {
                // The settings may have changed since the scan.
                if !read.incomplete && sources.preferred() == preferred {
                    self.lock().caches[photo.key.folder.0].insert_xmp_review(
                        &photo.key.file_name,
                        sources,
                        read.review,
                    );
                }
            }
            // The scan has logged a sidecar that cannot be read.
            if let Some(review) = sidecar.ok().map(|sidecar| sidecar.review) {
                if review != photo.shown {
                    late.found().push(LateReview {
                        asset: photo.asset,
                        shown: photo.shown,
                        review,
                    });
                }
            }
            late.read.fetch_add(1, Ordering::AcqRel);
            if last_progress.elapsed() >= REVIEW_PROGRESS_INTERVAL {
                progressed();
                last_progress = Instant::now();
            }
            if last_save.elapsed() >= REVIEW_SAVE_INTERVAL {
                self.save();
                last_save = Instant::now();
            }
            if calibraw_core::serialized_reads::enabled() {
                // The gate is not fair, and the thumbnail workers wait for it.
                std::thread::sleep(SERIALIZED_READ_PAUSE);
            }
        }
        self.save();
        progressed();
    }

    /// Leaves the display metadata of `asset`, called `file_name` in
    /// `folder`, to the workers.
    pub(in crate::ui::library) fn defer(
        &mut self,
        asset: LibraryAssetId,
        folder: FolderSlot,
        file_name: OsString,
        stamp: Option<FileStamp>,
    ) {
        self.state_mut()
            .pending
            .insert(asset, (CacheKey { folder, file_name }, stamp));
    }

    /// Records what the listing and the cache of `folder` say about the
    /// sidecar and the XMP review of `asset`, whose file is called
    /// `file_name` there.
    pub(in crate::ui::library) fn set_listed(
        &mut self,
        asset: &LibraryAsset,
        folder: FolderSlot,
        file_name: OsString,
        sidecar: PhotoSidecar,
        xmp: PhotoXmp,
    ) {
        let state = self.state_mut();
        let photo = ListedPhoto {
            key: CacheKey { folder, file_name },
            copy: asset.virtual_copy(),
            sidecar,
            xmp,
        };
        state.unread += photo.unread();
        if let Some(previous) = state.listed.insert(asset.id.clone(), photo) {
            state.unread -= previous.unread();
        }
    }

    pub(in crate::ui::library) fn sidecar_writes_before_listing(&self) -> u64 {
        self.sidecar_writes_before_listing
    }

    fn state_mut(&mut self) -> &mut DeferredState {
        // Every update leaves the state consistent, so a poisoned lock is usable.
        self.state.get_mut().unwrap_or_else(PoisonError::into_inner)
    }

    fn lock(&self) -> MutexGuard<'_, DeferredState> {
        // Every update leaves the state consistent, so a poisoned lock is usable.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(in crate::ui::library) fn is_pending(&self, asset: &LibraryAssetId) -> bool {
        self.lock().pending.contains_key(asset)
    }

    /// Records metadata read for a pending photo and returns it for delivery
    /// with the thumbnail. A failed read is not cached and retried next scan.
    pub(in crate::ui::library) fn complete(
        &self,
        asset: &LibraryAssetId,
        metadata: Option<RawDisplayMetadata>,
    ) -> Option<RawDisplayMetadata> {
        let mut state = self.lock();
        let Some((key, stamp)) = state.pending.remove(asset) else {
            return metadata;
        };
        if let (Some(stamp), Some(metadata)) = (stamp, &metadata) {
            state.caches[key.folder.0].insert(&key.file_name, stamp, metadata.clone());
            state.unsaved += 1;
        }
        state.save_when_due();
        metadata
    }

    /// Reads a pending folder photo's metadata on its own, for thumbnails
    /// served from a cache. Returns `None` when the photo is not pending.
    pub(in crate::ui::library) fn read_pending(
        &self,
        asset: &LibraryAssetId,
        path: &Path,
    ) -> Option<RawDisplayMetadata> {
        // The read runs unlocked so other workers are not held up by its I/O.
        if !self.is_pending(asset) {
            return None;
        }
        let metadata =
            calibraw_core::serialized_reads::run(|| load_raw_display_metadata(path)).ok();
        self.complete(asset, metadata)
    }

    pub(in crate::ui::library) fn sidecar(&self, asset: &LibraryAssetId) -> PhotoSidecar {
        self.lock()
            .listed
            .get(asset)
            .map_or(PhotoSidecar::Unlisted, |photo| photo.sidecar.clone())
    }

    pub(in crate::ui::library) fn xmp(&self, asset: &LibraryAssetId) -> PhotoXmp {
        self.lock()
            .listed
            .get(asset)
            .map_or(PhotoXmp::Unknown, |photo| photo.xmp.clone())
    }

    /// Records the summary of an unread sidecar, so it is not read again
    /// while its stamp stays the same.
    pub(in crate::ui::library) fn record_sidecar(
        &self,
        asset: &LibraryAssetId,
        summary: SidecarSummary,
    ) {
        let mut state = self.lock();
        let state = &mut *state;
        let Some(photo) = state.listed.get_mut(asset) else {
            return;
        };
        let PhotoSidecar::Unread(stamp) = photo.sidecar else {
            return;
        };
        state.caches[photo.key.folder.0].insert_sidecar(
            &photo.key.file_name,
            photo.copy,
            stamp,
            summary.clone(),
        );
        photo.sidecar = PhotoSidecar::Summarized(summary);
        state.unread -= 1;
        state.unsaved += 1;
        state.save_when_due();
    }

    /// Records the review an unread XMP records, so it is not read again
    /// while what it is read from stays the same.
    pub(in crate::ui::library) fn record_xmp(&self, asset: &LibraryAssetId, review: XmpReview) {
        let mut state = self.lock();
        let state = &mut *state;
        let Some(photo) = state.listed.get_mut(asset) else {
            return;
        };
        let PhotoXmp::Unread(sources) = photo.xmp else {
            return;
        };
        state.caches[photo.key.folder.0].insert_xmp_review(
            &photo.key.file_name,
            sources,
            review.clone(),
        );
        photo.xmp = PhotoXmp::Read(review);
        state.unread -= 1;
        state.unsaved += 1;
        state.save_when_due();
    }

    /// Writes every folder cache that changed.
    pub(in crate::ui::library) fn save(&self) {
        self.lock().save();
    }
}

impl DeferredState {
    fn save_when_due(&mut self) {
        let complete = self.pending.is_empty() && self.unread == 0;
        if complete || self.unsaved >= SAVE_INTERVAL {
            self.save();
        }
    }

    fn save(&mut self) {
        // A cache that did not change since its last save writes nothing.
        for cache in &mut self.caches {
            if let Err(error) = cache.save() {
                log::warn!("{error}");
            }
        }
        self.unsaved = 0;
    }
}

/// Folds display metadata into the asset; says whether that moves the asset in
/// the newest/oldest order, which needs the library list to be sorted again.
pub(in crate::ui::library) fn apply_display_metadata(
    asset: &mut LibraryAsset,
    metadata: &RawDisplayMetadata,
) -> bool {
    let order_before = asset.date_order_seconds();
    let shown = &mut asset.metadata;
    shown.dimensions_hint = Some(metadata.dimensions);
    shown.iso_speed = metadata.iso_speed;
    shown.shutter_seconds = metadata.shutter_seconds;
    shown.focal_length = metadata.focal_length;
    shown.aperture = metadata.aperture;
    shown.taken_seconds = metadata.taken_seconds;
    shown.camera = equipment_name(&metadata.camera_make, &metadata.camera_model);
    shown.lens = equipment_name(&metadata.lens_make, &metadata.lens_model);
    order_before != asset.date_order_seconds()
}
