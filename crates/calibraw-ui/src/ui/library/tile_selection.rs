//! Selecting photos on their thumbnails, the same in the grid and the
//! filmstrip: the check circle, clicks with Ctrl (Command) or Shift, any click
//! while selecting and, on touch screens, a long press, which starts a drag
//! that selects the photos up to the finger.

use super::*;
use moduwu_design::TouchHold;

/// How close to an end of its scroll area a selecting drag scrolls it, and
/// how fast at the very end, in points per second.
const DRAG_SCROLL_EDGE: f32 = 56.0;
const DRAG_SCROLL_SPEED: f32 = 900.0;

/// The view whose thumbnails select.
#[derive(Clone, Copy, PartialEq, Eq)]
enum TileView {
    /// Rows that scroll down. Its clicks also move the active photo.
    Grid,
    /// One row that scrolls sideways. It marks the open photo and leaves the
    /// grid's active one alone.
    Filmstrip,
}

impl TileView {
    /// The axis the view scrolls along: 0 is x, 1 is y.
    const fn axis(self) -> usize {
        match self {
            Self::Grid => 1,
            Self::Filmstrip => 0,
        }
    }
}

/// One frame of selecting on the thumbnails of the grid or the filmstrip.
pub(crate) struct TileSelection {
    view: TileView,
    /// Every thumbnail shows its check circle, and a click adds or removes
    /// the photo.
    selecting: bool,
    check: CheckSize,
    /// Where a Shift range starts while browsing.
    range_start: Option<LibraryAssetId>,
    /// A finger selects the photos it is dragged over.
    dragging: bool,
    /// Right-click opens a thumbnail's menu. On touch devices a long press
    /// selects, and the selection's bar has the menu.
    menus: bool,
    /// Pointing at a thumbnail shows its check circle. Touch shows no hover;
    /// its press must not grow a check under the finger.
    pointer_hovers: bool,
    hold: TouchHold,
    pointer: Option<egui::Pos2>,
    /// The photo under the finger of such a drag.
    drag_target: Option<LibraryAssetId>,
}

impl TileSelection {
    pub(super) fn in_grid(ctx: &egui::Context, app: &CalibRawApp) -> Self {
        Self {
            check: CheckSize::grid(ctx),
            range_start: app.library.active_asset_id().cloned(),
            ..Self::begin(ctx, app, TileView::Grid)
        }
    }

    /// In the filmstrip, where the photo Develop shows is `open`.
    pub(crate) fn in_filmstrip(
        ctx: &egui::Context,
        app: &CalibRawApp,
        open: Option<LibraryAssetId>,
    ) -> Self {
        Self {
            range_start: open,
            ..Self::begin(ctx, app, TileView::Filmstrip)
        }
    }

    fn begin(ctx: &egui::Context, app: &CalibRawApp, view: TileView) -> Self {
        let (touched, pointer) =
            ctx.input(|input| (input.any_touches(), input.pointer.interact_pos()));
        let hold = moduwu_design::touch_hold(ctx);
        let desktop = app.caps().is_desktop();
        Self {
            view,
            selecting: app.library.is_selecting(),
            check: CheckSize::FILMSTRIP,
            range_start: None,
            dragging: app.library.drag_selecting(),
            // egui opens menus on its own, longer hold; a long press that
            // selected has done its job.
            menus: desktop && !hold.suppress_tap,
            pointer_hovers: desktop && !touched,
            hold,
            pointer,
            drag_target: None,
        }
    }

    pub(crate) fn selecting(&self) -> bool {
        self.selecting
    }

    /// Whether a pointer, not a finger, is over the thumbnail at `rect`, also
    /// on its check circle.
    pub(crate) fn hovers(&self, ui: &Ui, rect: egui::Rect) -> bool {
        self.pointer_hovers && ui.rect_contains_pointer(rect)
    }

    pub(super) fn pointer_hovers(&self) -> bool {
        self.pointer_hovers
    }

    /// What scrolls the area around the thumbnails: not the finger that
    /// selects.
    pub(crate) fn scroll_source(&self) -> egui::scroll_area::ScrollSource {
        let mut source = egui::scroll_area::ScrollSource::default();
        if self.dragging {
            source.drag = egui::scroll_area::DragScroll::Never;
        }
        source
    }

    /// Where the thumbnail at `rect` shows its check circle, if it does, which
    /// badges keep clear of. Browsing, a thumbnail too small for a click on
    /// its middle to miss the check has none: that click opens the photo.
    pub(crate) fn check_rect(&self, ui: &Ui, rect: egui::Rect) -> Option<egui::Rect> {
        let offers_check =
            self.hovers(ui, rect) && !self.check.hit_rect(rect).contains(rect.center());
        (self.selecting || offers_check).then(|| self.check.circle(rect))
    }

    /// Shows the check circle of the entry at `index` on its thumbnail at
    /// `rect`, and selects as its clicks, those of the thumbnail's `response`
    /// or a long press ask. `visible` are the entries shown. The `response`
    /// then has the check's clicks too, for [`Self::menu`]. Returns whether a
    /// click opens the photo instead of selecting.
    pub(crate) fn interact(
        &mut self,
        ui: &mut Ui,
        library: &mut LibraryState,
        index: usize,
        rect: egui::Rect,
        response: &mut egui::Response,
        visible: &[usize],
    ) -> bool {
        let entry = &library.entries[index];
        let asset_id = entry.asset.id.clone();
        let tile_clicked = response.clicked();
        let mut check_clicked = false;
        if self.check_rect(ui, rect).is_some() {
            let selected = library.is_selected(&asset_id);
            let check = thumbnail_check_circle(ui, entry, rect, selected, self.check);
            check_clicked = check.clicked();
            *response = response.union(check);
        }
        if self.dragging && self.finger_on(ui, rect) {
            self.drag_target = Some(asset_id.clone());
        }
        // Only where the thumbnail shows: a panel, a dialog or the tutorial
        // can cover part of it.
        let long_pressed = self.hold.long_press_at.is_some_and(|origin| {
            rect.intersect(ui.clip_rect()).contains(origin)
                && ui.ctx().layer_id_at(origin) == Some(ui.layer_id())
        });
        // Lifting a finger after a long press is no tap: the long press
        // already selected.
        let tapped = !self.hold.suppress_tap && (check_clicked || tile_clicked);
        let modifiers = ui.input(|input| input.modifiers);
        if long_pressed {
            library.begin_drag_selection(&asset_id);
        } else if !tapped {
            return false;
        } else if modifiers.shift && !check_clicked {
            library.select_range_to(&asset_id, self.range_start.as_ref(), visible);
        } else if check_clicked || modifiers.command || modifiers.ctrl || self.selecting {
            library.toggle_selected(&asset_id);
        } else {
            return true;
        }
        self.follow(library, &asset_id);
        false
    }

    /// Whether the finger of a selecting drag is on the thumbnail at `rect`.
    /// The filmstrip's is low, and a finger dragged along it drifts off.
    fn finger_on(&self, ui: &Ui, rect: egui::Rect) -> bool {
        let Some(pointer) = self.pointer else {
            return false;
        };
        match self.view {
            TileView::Grid => rect.contains(pointer),
            TileView::Filmstrip => {
                let shown = ui.clip_rect().x_range();
                rect.x_range().contains(shown.clamp(pointer.x))
            }
        }
    }

    /// The grid's active photo follows what was selected.
    fn follow(&self, library: &mut LibraryState, asset_id: &LibraryAssetId) {
        if self.view == TileView::Grid {
            library.set_active(asset_id);
        }
    }

    /// Right-click on the thumbnail of the entry at `index`, where that opens
    /// a menu. While selecting, the menu applies to the selection, which a
    /// right-clicked photo joins; otherwise to that photo. `more` adds rows to
    /// the menu of one photo.
    pub(crate) fn menu(
        &self,
        app: &mut CalibRawApp,
        response: &egui::Response,
        index: usize,
        more: impl FnOnce(&mut Ui, &CalibRawApp),
    ) -> Option<LibraryAction> {
        if !self.menus {
            return None;
        }
        if response.secondary_clicked() && app.library.is_selecting() {
            let id = app.library.entries[index].asset.id.clone();
            if !app.library.is_selected(&id) {
                app.library.add_to_selection(&id);
                self.follow(&mut app.library, &id);
            }
        }
        let mut action = None;
        moduwu_design::context_menu(response, |ui| {
            let anchor = &app.library.entries[index].asset;
            let assets = if app.library.is_selecting() {
                app.library.selected_assets()
            } else {
                vec![anchor.clone()]
            };
            action = photo_actions_menu(ui, app, &assets, Some(anchor));
            if assets.len() == 1 {
                more(ui, app);
            }
        });
        action
    }

    /// Ends the frame inside the scroll area around the thumbnails: a drag
    /// selects up to the finger and scrolls the area near its ends.
    pub(crate) fn finish(self, ui: &mut Ui, library: &mut LibraryState, visible: &[usize]) {
        if !self.dragging {
            return;
        }
        if let Some(target) = &self.drag_target {
            library.drag_selection_to(target, visible);
            self.follow(library, target);
        }
        if let Some(pointer) = self.pointer {
            scroll_near_ends(ui, pointer, self.view.axis());
        }
        if !ui.input(|input| input.pointer.any_down()) {
            library.end_drag_selection();
        }
    }
}

/// Scrolls the area along `axis` while a selecting drag holds the finger near
/// one of its ends, faster the closer it is.
fn scroll_near_ends(ui: &mut Ui, pointer: egui::Pos2, axis: usize) {
    let shown = ui.clip_rect();
    let toward_start = (shown.min[axis] + DRAG_SCROLL_EDGE - pointer[axis]) / DRAG_SCROLL_EDGE;
    let toward_end = (pointer[axis] - (shown.max[axis] - DRAG_SCROLL_EDGE)) / DRAG_SCROLL_EDGE;
    // Positive moves the content on, showing what is before.
    let direction = if toward_start > 0.0 {
        toward_start.min(1.0)
    } else if toward_end > 0.0 {
        -toward_end.min(1.0)
    } else {
        return;
    };
    let mut step = egui::Vec2::ZERO;
    step[axis] = direction * DRAG_SCROLL_SPEED * ui.input(|input| input.stable_dt);
    ui.scroll_with_delta(step);
    ui.ctx().request_repaint();
}
