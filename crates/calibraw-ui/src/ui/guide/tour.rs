//! What each tutorial says: its pages, and on each page the things it points
//! at with a title and a sentence or two about each. Every gesture named here
//! is the one the view it points at handles.

use super::anchors::Anchor;
use crate::i18n::tr;

/// A screen's tutorial.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tour {
    Library,
    /// Quick preview, in place of the library's grid.
    QuickPreview,
    Edit,
    Presets,
    Crop,
    /// The Masks panel of a photo without masks, which offers every kind.
    Masks,
    /// The Masks panel with a mask selected.
    MaskEdit,
    /// Refining a Subject or Background mask.
    Refine,
    /// A Subject or Background mask not refined yet.
    SubjectMask,
    PeopleMask,
    /// A Sky or Object mask, which has no Refine.
    AiMaskFix,
    /// A brush with a feather that has painted, in Masks or Retouch.
    Brush,
    /// Several photos selected in the library.
    Selection,
    /// Clone or Heal picked, with the source found by CalibRaw.
    RetouchSource,
    /// The edit history, in Develop's left panel or its tool sheet.
    History,
    /// The library's grid with Focus crops on.
    FocusCrops,
    Retouch,
    Export,
}

/// What a tutorial's wording and pages depend on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Device {
    /// Touch is the main input: taps and long presses, and nothing to rest a
    /// pointer on.
    pub(crate) touch: bool,
    /// Develop's tools are drawn over the photo
    /// (`DevelopArrangement::Overlay`).
    pub(crate) overlay: bool,
    /// Portrait's sheet, whose Edit sections are tabs.
    pub(crate) sheet: bool,
    /// A phone or a narrow window: each page points at one thing, as two
    /// and their cards do not fit beside each other.
    pub(crate) narrow: bool,
}

/// One thing a page points at, and what it says about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Spot {
    pub(crate) anchor: Anchor,
    pub(crate) title: &'static str,
    pub(crate) body: &'static str,
}

/// The most a page points at; a narrow screen's pages point at one.
pub(crate) const MAX_SPOTS: usize = 3;

pub(crate) type Page = Vec<Spot>;

const fn spot(anchor: Anchor, title: &'static str, body: &'static str) -> Spot {
    Spot {
        anchor,
        title,
        body,
    }
}

impl Tour {
    /// Saved in settings once the tutorial was shown; never change an
    /// existing key.
    pub(crate) const fn key(self) -> &'static str {
        match self {
            Self::Library => "library",
            Self::QuickPreview => "quick_preview",
            Self::Edit => "edit",
            Self::Presets => "presets",
            Self::Crop => "crop",
            Self::Masks => "masks",
            Self::MaskEdit => "mask_edit",
            Self::Refine => "refine",
            Self::SubjectMask => "subject_mask",
            Self::PeopleMask => "people_mask",
            Self::AiMaskFix => "ai_mask_fix",
            Self::Brush => "brush",
            Self::Selection => "selection",
            Self::RetouchSource => "retouch_source",
            Self::History => "history",
            Self::FocusCrops => "focus_crops",
            Self::Retouch => "retouch",
            Self::Export => "export",
        }
    }

    /// What a view must show, one of these, for the tutorial to start: what
    /// it is mostly about. One with none starts once anything it points at
    /// shows.
    pub(crate) const fn needs(self) -> &'static [Anchor] {
        match self {
            Self::Library => &[Anchor::LibraryGrid],
            Self::QuickPreview => &[Anchor::QuickPreviewPhoto],
            Self::Masks => &[Anchor::MaskKinds],
            Self::MaskEdit => &[Anchor::MaskAdjustments],
            Self::Refine => &[Anchor::RefineTools],
            Self::SubjectMask => &[Anchor::RefineButton],
            // Once people are found: one person has no chips, and a device may
            // offer no parts.
            Self::PeopleMask => &[Anchor::PeopleChips, Anchor::PeopleParts],
            Self::Selection => &[Anchor::SelectByList],
            Self::RetouchSource => &[Anchor::RetouchSource],
            Self::History => &[Anchor::HistorySteps],
            Self::FocusCrops => &[Anchor::LibraryGrid],
            _ => &[],
        }
    }

    /// The tutorial's pages on `device`: up to [`MAX_SPOTS`] things each,
    /// or one each on a narrow screen.
    pub(crate) fn pages(self, device: Device) -> Vec<Page> {
        let pages = self.full_pages(device);
        if device.narrow {
            pages.into_iter().flatten().map(|spot| vec![spot]).collect()
        } else {
            pages
        }
    }

    fn full_pages(self, device: Device) -> Vec<Page> {
        let Device {
            touch,
            overlay,
            sheet,
            ..
        } = device;
        // Clicks with a pointer, taps on touch.
        let pick = |pointer: &'static str, touch_text: &'static str| {
            if touch {
                touch_text
            } else {
                pointer
            }
        };
        // For the masks without Refine.
        let fix_selection = || {
            spot(
                Anchor::MaskCombine,
                tr("Fix the selection"),
                tr("Subtract with Brush paints out what doesn't belong, Add with Brush paints in what is missing."),
            )
        };
        match self {
            Self::Library => vec![
                vec![
                    spot(
                        Anchor::LibraryFolders,
                        tr("Folders"),
                        tr("Pick a folder here to show its photos."),
                    ),
                    spot(
                        Anchor::LibraryGrid,
                        tr("Photos"),
                        pick(
                            tr("Click a photo to open it in Develop. Shift-click selects a run of photos, Ctrl-click (Command-click on macOS) adds or removes one."),
                            tr("Tap a photo to open it in Develop. Touch and hold one to start selecting."),
                        ),
                    ),
                ],
                vec![
                    spot(
                        Anchor::LibraryFind,
                        tr("Find and sort"),
                        tr("Search by filename, and sort or filter your photos by rating, flag or edits."),
                    ),
                    spot(
                        Anchor::AppTabs,
                        tr("Library and Develop"),
                        tr("Switch between browsing your photos and editing one."),
                    ),
                ],
                // The library shows one of the two.
                vec![
                    spot(
                        Anchor::LibraryQuickPreview,
                        tr("Quick preview"),
                        pick(
                            tr("See one photo at a time with its details, and check its sharpness: a box marks where the camera focused. Click the photo to see it at 100%."),
                            tr("See one photo at a time with its details, and check its sharpness: a box marks where the camera focused. Swipe for the next photo, or tap one to see it at 100%."),
                        ),
                    ),
                    spot(
                        Anchor::LibraryQuickPreviewMenu,
                        tr("Quick preview"),
                        tr("Pick Quick preview in this menu to see one photo at a time with its details, and check its sharpness: a box marks where the camera focused. Swipe for the next photo, or tap one to see it at 100%."),
                    ),
                ],
            ],
            Self::QuickPreview => {
                let mut pages = vec![vec![
                    spot(
                        Anchor::QuickPreviewPhoto,
                        tr("Look closer"),
                        pick(
                            tr("Click a spot to see it at 100% and drag to look around. Click again for the whole photo. Your edits don't show here."),
                            tr("Swipe for the next photo. Tap a spot to see it at 100% and drag to look around. Tap again for the whole photo. Your edits don't show here."),
                        ),
                    ),
                    spot(
                        Anchor::QuickPreviewFocus,
                        tr("Focus"),
                        tr("Green outlines mark what is sharp, the box where the camera focused."),
                    ),
                ]];
                if !touch {
                    pages.push(vec![
                        spot(
                            Anchor::QuickPreviewNext,
                            tr("Keyboard"),
                            tr("The arrow keys go through the photos, Space shows the focus point at 100%, Enter opens Develop and Esc closes Quick preview."),
                        ),
                        spot(
                            Anchor::QuickPreviewRating,
                            tr("Rate as you go"),
                            tr("Hold Shift with a rating, flag or label key to go on to the next photo."),
                        ),
                    ]);
                }
                pages.push(vec![
                    spot(
                        Anchor::QuickPreviewInset,
                        tr("Focus point"),
                        tr("Opens the photo at 100% where the camera focused."),
                    ),
                    spot(
                        Anchor::QuickPreviewTitle,
                        tr("Bursts"),
                        tr("A mark before the name shows the sharpest photo of a burst, and photos that may be soft."),
                    ),
                ]);
                pages
            }
            Self::Edit => vec![
                vec![
                    spot(
                        Anchor::ToolNavigation,
                        tr("Tools"),
                        tr("Switch between Edit, Presets, Crop, Masks and Retouch."),
                    ),
                    spot(
                        Anchor::Photo,
                        tr("Your photo"),
                        pick(
                            tr("Turn the mouse wheel or pinch to zoom, and drag to pan. Double-click switches between fit and 100%."),
                            tr("Pinch to zoom and drag to pan. Touch and hold to see the original."),
                        ),
                    ),
                ],
                vec![
                    spot(
                        Anchor::Histogram,
                        tr("Histogram"),
                        // Portrait screens give the plot's corners up to its
                        // menu.
                        if touch || sheet {
                            tr("Shows how your photo's tones spread from dark to bright.")
                        } else {
                            tr("Shows how your photo's tones spread from dark to bright. Click its top corners to mark clipped shadows and highlights.")
                        },
                    ),
                    spot(
                        Anchor::Adjustments,
                        tr("Adjustments"),
                        match (sheet, touch) {
                            (true, true) => tr("Pick a section here to show its sliders. Double-tap a slider to reset it."),
                            (true, false) => tr("Pick a section here to show its sliders. Double-click a slider to reset it."),
                            (false, true) => tr("Tap a section's title to open it, then drag its sliders. Double-tap a slider to reset it."),
                            (false, false) => tr("Click a section's title to open it, then drag its sliders. Double-click a slider to reset it."),
                        },
                    ),
                ],
                vec![
                    spot(
                        Anchor::AddEffect,
                        tr("Effects"),
                        tr("Add effects such as Glow or Grain to the whole photo."),
                    ),
                    spot(
                        Anchor::History,
                        tr("Undo and redo"),
                        tr("Step back and forward through your edits."),
                    ),
                ],
                vec![
                    spot(
                        Anchor::Compare,
                        tr("Compare"),
                        match (overlay, touch) {
                            (true, true) => tr("Tap to compare your edit with the original. Touch and hold to pick Full view, Split view or Side by side."),
                            (true, false) => tr("Click to compare your edit with the original. Right-click to pick Full view, Split view or Side by side."),
                            (false, true) => tr("Tap to compare your edit with the original. The arrow beside it picks Full view, Split view or Side by side."),
                            (false, false) => tr("Click to compare your edit with the original. The arrow beside it picks Full view, Split view or Side by side."),
                        },
                    ),
                    spot(
                        Anchor::ExportButton,
                        tr("Export"),
                        tr("Opens the Export panel, where you save the finished photo."),
                    ),
                ],
            ],
            Self::Presets => vec![vec![spot(
                Anchor::Presets,
                tr("Presets"),
                pick(
                    tr("Rest the pointer on a preset to preview it, and click it to apply it. New preset saves your current edit as one."),
                    tr("Tap a preset to apply it. New preset saves your current edit as one."),
                ),
            )]],
            Self::Crop => vec![
                vec![
                    spot(
                        Anchor::Photo,
                        tr("Crop frame"),
                        tr("Drag its corners or edges to crop, or drag inside it to move it. To turn the photo, drag outside the frame or drag the angle wheel."),
                    ),
                    spot(
                        Anchor::CropAspect,
                        tr("Aspect ratio"),
                        tr("Pick a ratio to keep the crop's shape while you drag."),
                    ),
                ],
                vec![
                    spot(
                        Anchor::CropStraighten,
                        tr("Straighten"),
                        tr("Auto levels the horizon. With Draw line, drag along an edge that should be level or upright."),
                    ),
                    spot(
                        Anchor::CropTransform,
                        tr("Transform"),
                        tr("Auto makes vertical lines parallel. Guided lets you draw up to four lines along edges that should be straight."),
                    ),
                ],
            ],
            Self::Masks => vec![vec![
                spot(
                    Anchor::MaskKinds,
                    tr("Choose what to select"),
                    tr("Select finds a subject, the sky or people for you. Draw and Range let you shape the area yourself."),
                ),
                spot(
                    Anchor::MaskList,
                    tr("Mask list"),
                    tr("Each mask you make shows here. Select one to adjust its area."),
                ),
            ]],
            Self::MaskEdit => vec![
                vec![spot(
                    Anchor::MaskCombine,
                    tr("Add, Subtract and Intersect"),
                    tr("Add extends the selected mask with another area, Subtract cuts an area out of it, and Intersect keeps only where both overlap. The plus starts a separate mask."),
                )],
                vec![
                    spot(
                        Anchor::MaskMenu,
                        tr("Mask menu"),
                        pick(
                            tr("Right-click a mask to rename, duplicate, copy, export or delete it. The three dots by its name in the panel open the same menu."),
                            tr("Touch and hold a mask to rename, duplicate, copy, export or delete it. The three dots by its name in the panel open the same menu."),
                        ),
                    ),
                    spot(
                        Anchor::MaskAdjustments,
                        tr("Adjust only that area"),
                        tr("These controls change only the selected mask's area."),
                    ),
                ],
            ],
            Self::Refine => vec![
                vec![
                    spot(
                        Anchor::RefineTools,
                        tr("More than a brush"),
                        tr("Object finds the outline of what you paint over. Path, Radial and Linear draw a shape."),
                    ),
                    spot(
                        Anchor::RefineMode,
                        tr("Add or subtract"),
                        tr("Switches between adding to the subject and subtracting from it. A Background mask changes the other way round."),
                    ),
                ],
                vec![
                    spot(
                        Anchor::Photo,
                        tr("Paint on the photo"),
                        pick(
                            tr("Turn the mouse wheel or pinch to zoom in on the edge. Hold Space and drag to move the photo."),
                            tr("Pinch to zoom in on the edge, and drag with two fingers to move the photo."),
                        ),
                    ),
                    spot(
                        Anchor::RefineButton,
                        tr("Done"),
                        tr("Your strokes stay. Press Refine again to add to them or to delete some."),
                    ),
                ],
            ],
            Self::SubjectMask => vec![vec![spot(
                Anchor::RefineButton,
                tr("Refine the edge"),
                tr("Paint in a part the mask missed, or paint out what doesn't belong."),
            )]],
            // The faces have a page of their own: together with the parts they
            // may be higher than the panel, which scrolls to both.
            Self::PeopleMask => vec![
                vec![spot(
                    Anchor::PeopleChips,
                    tr("Pick people"),
                    pick(
                        tr("Click a face here, or the person on the photo, to add them or take them out."),
                        tr("Tap a face here, or the person on the photo, to add them or take them out."),
                    ),
                )],
                vec![
                    spot(
                        Anchor::PeopleParts,
                        tr("Only a part"),
                        tr("Turn on Hair, Clothes or another part to select only that. With several on, Separate masks gives each a mask of its own."),
                    ),
                    fix_selection(),
                ],
            ],
            Self::AiMaskFix => vec![vec![fix_selection()]],
            Self::Brush => {
                let mut page = Vec::new();
                // A finger paints: only a pointer's other button sizes.
                if !touch {
                    page.push(spot(
                        Anchor::Photo,
                        tr("Size the brush on the photo"),
                        tr("Hold the right mouse button and drag: sideways for the size, up or down for the feather."),
                    ));
                }
                page.push(spot(
                    Anchor::BrushValues,
                    tr("Size and feather"),
                    pick(
                        tr("The upper button sets the size, the lower one the feather. Drag it up or down, click it for a slider, or double-click it to reset it."),
                        tr("The upper button sets the size, the lower one the feather. Drag it up or down, tap it for a slider, or double-tap it to reset it."),
                    ),
                ));
                vec![page]
            }
            Self::Selection => {
                let mut more = vec![
                    spot(
                        Anchor::SelectionPresets,
                        tr("Presets"),
                        tr("Under Edits, this menu applies a preset to all of them."),
                    ),
                    spot(
                        Anchor::SelectByList,
                        tr("Select by list"),
                        tr("Paste file names, such as the picks a client sent, to select those photos."),
                    ),
                ];
                if touch {
                    more.push(spot(
                        Anchor::LibraryGrid,
                        tr("Select a run"),
                        tr("Touch and hold a photo, then drag to select the photos on the way."),
                    ));
                }
                vec![
                    // The bar has room for both buttons, or More is where they are.
                    vec![
                        spot(
                            Anchor::SelectionActions,
                            tr("Work on them together"),
                            tr("Batch edit changes settings and file names of all of them. Merge turns them into one photo, such as an HDR or a panorama."),
                        ),
                        spot(
                            Anchor::SelectionMore,
                            tr("Work on them together"),
                            tr("In this menu, Merge turns them into one photo, such as an HDR or a panorama. Batch edit, under Edits, changes settings and file names of all of them."),
                        ),
                    ],
                    more,
                ]
            }
            Self::RetouchSource => {
                let mut page = vec![spot(
                    Anchor::RetouchSource,
                    tr("Source"),
                    pick(
                        tr("Auto finds an area to copy from for each stroke. Next source tries another one."),
                        tr("Auto finds an area to copy from for each stroke. Next source tries another one. To choose it yourself, pick Manual, then Set source on canvas."),
                    ),
                )];
                if !touch {
                    page.push(spot(
                        Anchor::Photo,
                        tr("Choose the source yourself"),
                        tr("Ctrl-click (Command-click on macOS) or right-click the photo where Clone or Heal should copy from."),
                    ));
                }
                vec![page]
            }
            // A page each: many snapshots push the steps out of the panel.
            Self::History => vec![
                vec![spot(
                    Anchor::HistorySteps,
                    tr("History"),
                    pick(
                        tr("Rest the pointer on a step to preview it, and click it to return to it. Right-click one to save it as a snapshot."),
                        tr("Tap a step to return to it. Touch and hold one to save it as a snapshot."),
                    ),
                )],
                vec![spot(
                    Anchor::Snapshots,
                    tr("Snapshots"),
                    pick(
                        tr("The plus saves your edit as it is now. Click a snapshot to return to it."),
                        tr("The plus saves your edit as it is now. Tap a snapshot to return to it."),
                    ),
                )],
            ],
            Self::FocusCrops => vec![
                vec![spot(
                    Anchor::LibraryGrid,
                    tr("Focus crops"),
                    tr("Each photo shows the place where the camera focused, at 100%. A crosshair marks the sharpest of a burst, a drop one that may be soft."),
                )],
                vec![spot(
                    Anchor::LibraryFilter,
                    tr("Find soft photos"),
                    tr("Possibly soft in this menu shows only the photos with a drop."),
                )],
            ],
            Self::Retouch => vec![vec![
                spot(
                    Anchor::RetouchTools,
                    tr("Remove, Clone and Heal"),
                    tr("Remove fills what you select from its surroundings. Clone copies another area over it; Heal also matches its color and light."),
                ),
                spot(
                    Anchor::RetouchBrush,
                    tr("Brush"),
                    tr("Paint over what should go on the photo. Size and opacity apply to the strokes you paint next."),
                ),
            ]],
            Self::Export => vec![
                vec![
                    spot(
                        Anchor::ExportFile,
                        tr("File"),
                        tr("Choose the file format and its quality."),
                    ),
                    spot(
                        Anchor::ExportExtras,
                        tr("Extras"),
                        tr("Add a watermark or a frame, or split the photo into carousel slides."),
                    ),
                ],
                vec![spot(
                    Anchor::ExportAction,
                    tr("Export"),
                    tr("Saves your photo with these settings."),
                )],
            ],
        }
    }
}
