//! When a screen's tutorial starts and ends, when feature popups may show,
//! and what the user's answers change. What they show is `ui::guide`'s.
//!
//! A tutorial starts the first time its screen has settled with nothing in
//! front of it, or at once from a panel's "Show tutorial". A dialog that
//! opens over it stacks above it, and the tutorial waits under it on its
//! page; it closes when its screen goes.
//!
//! A screen can have a follow-up besides its own tutorial, about what shows
//! on it, such as a People mask. It waits for a screen that has shown no
//! tutorial since it opened, so it never comes right after another. A
//! screen's own may, where the user opened what it is about, such as Refine
//! or a first mask; only the selected mask's waits too once Refine's has
//! shown.
//!
//! A picker's slides show over it the first time it opens, and again from its
//! info button, on platforms that have them.

use super::*;
use crate::i18n::tr;
use crate::ui::guide::overlay::{self, TourMotion, TourView};
use crate::ui::guide::paging::{GuideEvent, Paging};
use crate::ui::guide::slides::{self, Deck, SlidesMotion, SlidesView};
use crate::ui::guide::tour::{Device, Page, Tour};
use crate::ui::guide::{anchors, popup, PopupState};
use std::collections::BTreeSet;

/// How long a screen stays as it is before its tutorial starts, in seconds,
/// so a tutorial waits for a screen still opening and skips one passed
/// through.
const SETTLE_SECONDS: f64 = 0.5;
/// How long a tutorial waits after the last input where the user may be in the
/// middle of something, in seconds, so it does not open between two strokes or
/// two photos picked.
const PAUSE_SECONDS: f64 = 2.5;
/// Windows narrower than this, in points, get one spot to a tutorial's
/// page, as phones do.
const NARROW_WIDTH: f32 = 600.0;

/// The tutorial and popup choices saved in settings.
#[derive(Debug)]
pub(crate) struct GuidePreferences {
    pub(crate) tutorials_enabled: bool,
    /// Keys of the tutorials already shown. Kept as strings, so keys written
    /// by other versions survive a save.
    pub(crate) seen: BTreeSet<String>,
    pub(crate) popups_enabled: bool,
}

/// The tutorial shown or about to start, and the feature popup.
#[derive(Default)]
pub(crate) struct GuideState {
    stage: Stage,
    popup: PopupState,
    /// The screen that showed a tutorial or slides since it opened.
    shown_on: Option<(AppTab, SidebarTab)>,
}

impl GuideState {
    /// Whether a tutorial or slides show.
    pub(crate) fn tour_open(&self) -> bool {
        self.shown().is_some() || self.slides_open()
    }

    /// Whether slides show, which are in front of the picker they explain.
    pub(crate) fn slides_open(&self) -> bool {
        matches!(self.stage, Stage::Slides(_))
    }

    fn shown(&self) -> Option<&ActiveTour> {
        match &self.stage {
            Stage::Shown(active) => Some(active),
            _ => None,
        }
    }

    fn shown_mut(&mut self) -> Option<&mut ActiveTour> {
        match &mut self.stage {
            Stage::Shown(active) => Some(active),
            _ => None,
        }
    }
}

/// How far the screen's tutorial has got.
#[derive(Default)]
enum Stage {
    /// None is due, or something is in its way.
    #[default]
    Idle,
    /// The screen's tutorial waits for the screen to settle, since the input
    /// time given.
    Settling {
        tour: Tour,
        since: f64,
    },
    /// "Show tutorial" asked for it in the pass given. It starts once nothing
    /// is in front of its screen and its views have marked what it points at
    /// for a whole pass.
    Requested {
        tour: Tour,
        pass: u64,
    },
    Shown(Box<ActiveTour>),
    Slides(Box<ActiveSlides>),
}

/// A picker's slides on screen.
struct ActiveSlides {
    deck: Deck,
    /// The user asked for them.
    asked: bool,
    page: usize,
    /// Closed by the user: they fade out.
    closing: bool,
    motion: SlidesMotion,
}

/// A tutorial on screen.
struct ActiveTour {
    tour: Tour,
    /// What its pages were made for; they are made again when it changes.
    device: Device,
    pages: Vec<Page>,
    page: usize,
    /// Closed by the user or because its screen went: it fades out.
    closing: bool,
    motion: TourMotion,
}

impl ActiveTour {
    /// `tour` on its first page that shows; `None` where none does.
    fn open(ctx: &egui::Context, tour: Tour, device: Device) -> Option<Self> {
        let pages = tour.pages(device);
        let page = pages.iter().position(|page| page_shows(ctx, page))?;
        Some(Self {
            tour,
            device,
            pages,
            page,
            closing: false,
            motion: TourMotion::default(),
        })
    }

    /// Makes the pages again for `device` if it changed, staying on the page
    /// about the same thing.
    fn adapt(&mut self, device: Device) {
        if device == self.device {
            return;
        }
        let first = self.pages[self.page].first().map(|spot| spot.anchor);
        self.pages = self.tour.pages(device);
        self.device = device;
        self.page = self
            .pages
            .iter()
            .position(|page| page.iter().any(|spot| Some(spot.anchor) == first))
            .unwrap_or(0);
    }

    /// The pages before the one shown that show, nearest last.
    fn before<'a>(&'a self, ctx: &'a egui::Context) -> impl DoubleEndedIterator<Item = usize> + 'a {
        (0..self.page).filter(|&page| page_shows(ctx, &self.pages[page]))
    }

    /// The pages after the one shown that show, nearest first.
    fn after<'a>(&'a self, ctx: &'a egui::Context) -> impl Iterator<Item = usize> + 'a {
        (self.page + 1..self.pages.len()).filter(|&page| page_shows(ctx, &self.pages[page]))
    }
}

/// Whether a view drew something `page` points at.
fn page_shows(ctx: &egui::Context, page: &Page) -> bool {
    page.iter().any(|spot| anchors::marked(ctx, spot.anchor))
}

impl CalibRawApp {
    /// Before any view draws: whether views mark what tutorials point at,
    /// which of it should be scrolled into view, and whether controls offer
    /// feature popups.
    pub(in crate::app) fn begin_guide_frame(&mut self, ctx: &egui::Context) {
        let tour = self.ui.guide.shown();
        let marking = match self.ui.guide.stage {
            Stage::Shown(_) | Stage::Requested { .. } => true,
            Stage::Slides(_) => false,
            Stage::Idle | Stage::Settling { .. } => self.due_tours().next().is_some(),
        };
        let wanted = tour
            .filter(|tour| !tour.closing)
            .into_iter()
            .flat_map(|tour| &tour.pages[tour.page])
            .map(|spot| spot.anchor);
        anchors::begin_frame(ctx, marking, wanted);
        popup::set_enabled(
            ctx,
            self.preferences.guide.popups_enabled
                && !moduwu_design::Metrics::of(ctx).touch_layout
                && !self.ui.guide.tour_open(),
        );
        slides::set_enabled(ctx, self.caps().picker_slides);
    }

    /// After every view and dialog: starts the screen's tutorial when it
    /// may, shows the tutorial or the feature popup and applies the answers.
    pub(in crate::app) fn show_guide(&mut self, ctx: &egui::Context) {
        let in_front = self.dialog_open(ctx)
            || self.adjusting_photos()
            || other_modal_open(ctx)
            || crate::ui::photo_flight::arriving(ctx);
        self.follow_screen(ctx);
        self.open_slides(ctx);
        let screen = Some((self.ui.active_tab, self.ui.sidebar_tab));
        if self.ui.guide.shown_on != screen {
            self.ui.guide.shown_on = None;
        }
        if !self.ui.guide.tour_open() {
            self.ui.guide.stage = self.next_stage(ctx, in_front);
            if self.ui.guide.tour_open() {
                self.ui.guide.shown_on = screen;
                self.ui.guide.popup.clear();
                ctx.request_repaint();
            }
        }
        self.show_tour(ctx, in_front);
        self.show_slides(ctx, in_front);
        let allowed = !self.ui.guide.tour_open() && !in_front;
        popup::show(ctx, &mut self.ui.guide.popup, allowed);
    }

    /// The screen's own tutorial, if it has one.
    fn screen_tour(&self) -> Option<Tour> {
        match self.ui.active_tab {
            AppTab::Library if self.library.quick_preview_open() => Some(Tour::QuickPreview),
            AppTab::Library => Some(Tour::Library),
            AppTab::Develop => match self.ui.sidebar_tab {
                SidebarTab::Adjustments => Some(Tour::Edit),
                SidebarTab::Presets => Some(Tour::Presets),
                SidebarTab::Crop => Some(Tour::Crop),
                SidebarTab::Masks if self.masks.stack.masks.is_empty() => Some(Tour::Masks),
                SidebarTab::Masks if self.masks.subject_refinement_active => Some(Tour::Refine),
                SidebarTab::Masks => Some(Tour::MaskEdit),
                SidebarTab::Inpainting => Some(Tour::Retouch),
                SidebarTab::Export => Some(Tour::Export),
                // Docked, it shows in the left panel, beside a screen of its own.
                SidebarTab::History => Some(Tour::History),
                SidebarTab::Info => None,
            },
            AppTab::Settings => None,
        }
    }

    /// The tutorials about what shows on the screen besides its own, first
    /// choice first.
    fn follow_ups(&self) -> impl Iterator<Item = Tour> {
        let library = self.ui.active_tab == AppTab::Library && !self.library.quick_preview_open();
        // A running merge or file action turns the selection's buttons off.
        let selection = library
            && self.library.selected_count() >= 2
            && !self.library.local_mutation_in_progress();
        let focus_crops = library && self.library.view().focus_crops;
        // Who picked Manual or placed a source knows how.
        let source = self.retouch_paints() && self.inpaint.source_mode == RetouchSourceMode::Auto;
        let develop = self.ui.active_tab == AppTab::Develop;
        let masks = develop && self.ui.sidebar_tab == SidebarTab::Masks;
        let history = develop
            && self.develop_ui.side_panel_open
            && self.develop_ui.side_panel_tab == SidePanelTab::History;
        [
            selection.then_some(Tour::Selection),
            focus_crops.then_some(Tour::FocusCrops),
            source.then_some(Tour::RetouchSource),
            self.feathered_brush_painted().then_some(Tour::Brush),
            masks.then(|| self.ai_mask_tour()).flatten(),
            history.then_some(Tour::History),
        ]
        .into_iter()
        .flatten()
    }

    /// The tutorial about the selected AI mask, once it is made.
    fn ai_mask_tour(&self) -> Option<Tour> {
        let mask = self.masks.stack.selected_mask()?;
        let component = self.masks.stack.selected_component()?;
        if !component.geometry.is_initialized() {
            return None;
        }
        match component.kind {
            // Not for who has refined.
            MaskKind::Subject | MaskKind::Background => {
                let refined = !self.masks.stack.subject_refinement.is_empty();
                (!refined && !self.tour_seen(Tour::Refine)).then_some(Tour::SubjectMask)
            }
            MaskKind::Person => Some(Tour::PeopleMask),
            // Who has added a component knows how, and the People tutorial has
            // said it.
            MaskKind::Sky | MaskKind::Object => {
                let fixed = mask.components.len() > 1;
                (!fixed && !self.tour_seen(Tour::PeopleMask)).then_some(Tour::AiMaskFix)
            }
            _ => None,
        }
    }

    /// The tutorials the screen starts by itself, first choice first: its own
    /// the first time, or else its follow-ups, unless the screen has shown one
    /// since it opened.
    fn due_tours(&self) -> impl Iterator<Item = Tour> + '_ {
        let own = self.screen_tour();
        let shown = self.ui.guide.shown_on.is_some();
        let own_due = own.filter(|&own| self.offers_tour(own));
        // Refine's Done leads back to the selected mask, whose own would come
        // right after Refine's.
        let after_refine = own == Some(Tour::MaskEdit) && shown && self.tour_seen(Tour::Refine);
        let follow_ups = own.is_some() && own_due.is_none() && !shown;
        own_due
            .filter(|_| !after_refine)
            .into_iter()
            .chain(
                self.follow_ups().filter(move |&tour| {
                    follow_ups && (tour != Tour::History || self.photo_unused())
                }),
            )
            .filter(|&tour| self.offers_tour(tour))
    }

    /// Whether a click on the photo does nothing special and no hovered choice
    /// is previewed on it. History shows beside every tool, and its tutorial
    /// waits for such a moment.
    fn photo_unused(&self) -> bool {
        matches!(
            self.ui.sidebar_tab,
            SidebarTab::Adjustments | SidebarTab::Presets | SidebarTab::Export
        ) && self.develop_ui.area_picker.is_none()
            && !self.develop_ui.point_color.picker_active
            && self.previewed_preset().is_none()
            && self.luts.hover.shown().is_none()
    }

    /// Whether the screen shows what its tutorial is about: Develop's photo
    /// with its panel open, not in full screen or comparing.
    fn screen_ready(&self) -> bool {
        match self.ui.active_tab {
            AppTab::Library => true,
            AppTab::Develop => {
                self.develop.loaded_raw.is_some()
                    && self.develop_ui.sidebar_open
                    && !self.masks.awaits_draw()
                    && !self.full_screen()
                    && !self.compare.is_on()
            }
            AppTab::Settings => false,
        }
    }

    fn offers_tour(&self, tour: Tour) -> bool {
        self.preferences.guide.tutorials_enabled && !self.tour_seen(tour)
    }

    fn tour_seen(&self, tour: Tour) -> bool {
        self.preferences.guide.seen.contains(tour.key())
    }

    /// What a tutorial's wording depends on, this frame.
    fn guide_device(&self, ctx: &egui::Context) -> Device {
        let metrics = moduwu_design::Metrics::of(ctx);
        let overlay = crate::ui::layout::DevelopArrangement::current(self.caps(), ctx)
            == crate::ui::layout::DevelopArrangement::Overlay;
        Device {
            touch: metrics.touch_layout,
            overlay,
            sheet: overlay
                && ScreenLayout::from_size(ctx.content_rect().size()) == ScreenLayout::Vertical,
            narrow: metrics.phone_layout || ctx.content_rect().width() < NARROW_WIDTH,
        }
    }

    /// The user is not in the middle of something: no task, menu or popup,
    /// no press of the pointer or of a key that moves, opens or closes, no
    /// typing, and nothing typed, scrolled or zoomed this frame.
    fn user_idle(&self, ctx: &egui::Context) -> bool {
        // egui names a key by what it types, so one pressed with Shift and let
        // go without it counts as held on: only keys Shift does not rename.
        const KEYS: [egui::Key; 11] = [
            egui::Key::ArrowLeft,
            egui::Key::ArrowRight,
            egui::Key::ArrowUp,
            egui::Key::ArrowDown,
            egui::Key::PageUp,
            egui::Key::PageDown,
            egui::Key::Home,
            egui::Key::End,
            egui::Key::Space,
            egui::Key::Enter,
            egui::Key::Escape,
        ];
        !self.android_foreground_task_active()
            && !egui::Popup::is_any_open(ctx)
            && !moduwu_design::menu_sheet_open(ctx)
            && !ctx.egui_wants_keyboard_input()
            && !ctx.input(|input| {
                input.pointer.any_down()
                    || input.any_touches()
                    || KEYS.into_iter().any(|key| input.key_down(key))
                    || input.events.iter().any(|event| {
                        use egui::Event::{Key, MouseWheel, Zoom};
                        matches!(event, Key { .. } | MouseWheel { .. } | Zoom(_))
                    })
            })
    }

    /// What a tutorial not shown yet does this frame. One asked for starts at
    /// once; the one due starts once the screen has settled with nothing
    /// `in_front` of it. Either opens on its first page that shows.
    fn next_stage(&self, ctx: &egui::Context, in_front: bool) -> Stage {
        let Some(own) = self.screen_tour().filter(|_| self.screen_ready()) else {
            return Stage::Idle;
        };
        let clear = !in_front && self.user_idle(ctx);
        let tour = match self.ui.guide.stage {
            Stage::Requested { tour, pass } if tour == own => {
                // Views mark only once a tutorial is asked for, and those
                // drawn after this one only in the next pass: one asked for
                // waits for a whole pass of marks.
                let marked = ctx.cumulative_pass_nr() >= pass + 2;
                if clear && !marked {
                    ctx.request_repaint();
                }
                if !clear || !marked {
                    return Stage::Requested { tour, pass };
                }
                tour
            }
            ref stage => {
                let mut due = self.due_tours().filter(|_| clear);
                let Some(tour) = due.find(|&tour| self.tour_may_start(ctx, tour)) else {
                    return Stage::Idle;
                };
                // Input restarts the wait, as the user is not idle then.
                let now = ctx.input(|input| input.time);
                let since = match *stage {
                    Stage::Settling {
                        tour: settling,
                        since,
                    } if settling == tour => since,
                    _ => now,
                };
                // The user may be painting or picking photos, but Refine that
                // was just opened has no strokes to wait for.
                let refining = !self.masks.stack.subject_refinement.is_empty();
                let busy =
                    tour != own || own == Tour::MaskEdit || (own == Tour::Refine && refining);
                let settle = if busy { PAUSE_SECONDS } else { SETTLE_SECONDS };
                let left = settle - (now - since);
                if left > 0.0 {
                    ctx.request_repaint_after(Duration::from_secs_f64(left));
                    return Stage::Settling { tour, since };
                }
                tour
            }
        };
        ActiveTour::open(ctx, tour, self.guide_device(ctx))
            .map_or(Stage::Idle, |active| Stage::Shown(Box::new(active)))
    }

    /// Whether the tutorial due finds what it is about: one about the grid or
    /// a mask's controls waits for them.
    fn tour_may_start(&self, ctx: &egui::Context, tour: Tour) -> bool {
        match tour.needs() {
            [] => tour
                .pages(self.guide_device(ctx))
                .iter()
                .any(|page| page_shows(ctx, page)),
            needs => needs.iter().any(|&anchor| anchors::marked(ctx, anchor)),
        }
    }

    /// Keeps the shown tutorial with its screen: it closes when the screen
    /// goes, takes the wording of a rotated or resized screen, and leaves a
    /// page none of whose things show any more.
    fn follow_screen(&mut self, ctx: &egui::Context) {
        let mut tours = self.screen_tour().into_iter().chain(self.follow_ups());
        let stays = self.screen_ready()
            && (self.ui.guide.shown()).is_some_and(|active| tours.any(|tour| tour == active.tour));
        let device = self.guide_device(ctx);
        let Some(active) = self.ui.guide.shown_mut().filter(|active| !active.closing) else {
            return;
        };
        if !stays {
            self.close_tour();
            return;
        }
        active.adapt(device);
        if page_shows(ctx, &active.pages[active.page]) {
            return;
        }
        let nearest = active
            .after(ctx)
            .next()
            .or_else(|| active.before(ctx).next_back());
        match nearest {
            Some(page) => active.page = page,
            None => self.close_tour(),
        }
    }

    /// The part of the window clear of system bars and the keyboard.
    pub(in crate::app) fn unobscured_area(&self, ctx: &egui::Context) -> egui::Rect {
        let [left, top, right, _] = self
            .platform
            .system_bar_insets_points(ctx.pixels_per_point());
        // The bars count from the window's edges: egui's content rect already
        // leaves them out on iOS, but not on Android.
        let window = ctx.viewport_rect();
        let unobscured = moduwu_design::unobscured_content_rect(ctx);
        egui::Rect::from_min_max(
            unobscured.min.max(window.min + egui::vec2(left, top)),
            unobscured.max.min(window.max - egui::vec2(right, 0.0)),
        )
    }

    /// Draws the tutorial, paused while something is `in_front` of it.
    fn show_tour(&mut self, ctx: &egui::Context, in_front: bool) {
        let safe = self.unobscured_area(ctx);
        let click_turns = self.caps().is_desktop();
        let Some(active) = self.ui.guide.shown_mut() else {
            return;
        };
        let position = active.before(ctx).count();
        let view = TourView {
            page: active.page,
            spots: &active.pages[active.page],
            paging: Paging {
                position,
                count: position + 1 + active.after(ctx).count(),
                takes_input: !active.closing && !in_front,
                can_disable: true,
                click_turns,
            },
            closing: active.closing,
            safe,
        };
        let Some(event) = overlay::show(ctx, &view, &mut active.motion) else {
            return;
        };
        match event {
            GuideEvent::Next => {
                let next = active.after(ctx).next();
                match next {
                    Some(page) => active.page = page,
                    None => self.close_tour(),
                }
            }
            GuideEvent::Back => {
                let back = active.before(ctx).next_back();
                active.page = back.unwrap_or(active.page);
            }
            GuideEvent::Close => self.close_tour(),
            GuideEvent::DisableTutorials => self.disable_tutorials(),
            GuideEvent::Finished => self.ui.guide.stage = Stage::Idle,
        }
    }

    /// Opens the slides a picker asked for: those the user asked for, or the
    /// picker's own the first time it opens.
    fn open_slides(&mut self, ctx: &egui::Context) {
        let Some(slides::Request { deck, asked }) = slides::take_request(ctx) else {
            return;
        };
        let guide = &self.preferences.guide;
        let due = guide.tutorials_enabled && !guide.seen.contains(deck.key);
        if self.ui.guide.tour_open() || !(asked || due) {
            return;
        }
        self.ui.guide.stage = Stage::Slides(Box::new(ActiveSlides {
            deck,
            asked,
            page: 0,
            closing: false,
            motion: SlidesMotion::default(),
        }));
        self.ui.guide.shown_on = Some((self.ui.active_tab, self.ui.sidebar_tab));
    }

    /// Draws the slides, paused while something is `in_front` of them.
    fn show_slides(&mut self, ctx: &egui::Context, in_front: bool) {
        let safe = self.unobscured_area(ctx);
        let click_turns = self.caps().is_desktop();
        let Stage::Slides(active) = &mut self.ui.guide.stage else {
            return;
        };
        let count = active.deck.slides.len();
        let view = SlidesView {
            slides: &active.deck.slides,
            paging: Paging {
                position: active.page,
                count,
                takes_input: !active.closing && !in_front,
                can_disable: !active.asked,
                click_turns,
            },
            closing: active.closing,
            safe,
        };
        match slides::show(ctx, &view, &mut active.motion) {
            None => {}
            Some(GuideEvent::Next) if active.page + 1 < count => active.page += 1,
            Some(GuideEvent::Back) => active.page = active.page.saturating_sub(1),
            Some(GuideEvent::Next | GuideEvent::Close) => self.close_tour(),
            Some(GuideEvent::DisableTutorials) => self.disable_tutorials(),
            Some(GuideEvent::Finished) => self.ui.guide.stage = Stage::Idle,
        }
    }

    /// Closes what shows and offers no more tutorials.
    fn disable_tutorials(&mut self) {
        self.preferences.guide.tutorials_enabled = false;
        self.close_tour();
    }

    /// Closes the shown tutorial or slides, which fade out, and keeps them
    /// from starting again by themselves.
    pub(in crate::app) fn close_tour(&mut self) {
        let key = match &mut self.ui.guide.stage {
            Stage::Shown(active) if !active.closing => {
                active.closing = true;
                active.tour.key()
            }
            Stage::Slides(active) if !active.closing => {
                active.closing = true;
                active.deck.key
            }
            _ => return,
        };
        self.preferences.guide.seen.insert(key.to_owned());
        self.save_guide_preferences();
        self.egui_ctx.request_repaint();
    }

    /// Whether the screen shown has a tutorial for "Show tutorial" to start.
    pub(crate) fn tutorial_available(&self) -> bool {
        self.screen_tour().is_some()
    }

    /// Starts the screen's tutorial, as "Show tutorial" asks: in the next
    /// frame, once the menu that asked has closed.
    pub(crate) fn show_tutorial(&mut self) {
        let Some(tour) = self.screen_tour().filter(|_| !self.ui.guide.tour_open()) else {
            return;
        };
        let pass = self.egui_ctx.cumulative_pass_nr();
        self.ui.guide.stage = Stage::Requested { tour, pass };
        self.egui_ctx.request_repaint();
    }

    pub(crate) fn set_tutorials_enabled(&mut self, enabled: bool) {
        if self.preferences.guide.tutorials_enabled != enabled {
            self.preferences.guide.tutorials_enabled = enabled;
            self.save_guide_preferences();
        }
    }

    pub(crate) fn set_feature_popups_enabled(&mut self, enabled: bool) {
        if self.preferences.guide.popups_enabled != enabled {
            self.preferences.guide.popups_enabled = enabled;
            self.save_guide_preferences();
        }
    }

    /// Shows every tutorial again the next time its screen opens.
    pub(crate) fn reset_seen_tutorials(&mut self) {
        if !self.preferences.guide.seen.is_empty() {
            self.preferences.guide.seen.clear();
            self.save_guide_preferences();
        }
    }

    fn save_guide_preferences(&mut self) {
        if !self.persist_performance_settings() {
            self.report_error(
                ErrorKind::Settings,
                tr("CalibRaw could not save your tutorial preferences."),
            );
        }
    }
}

/// Whether a modal other than the tutorial's and the slides' was on top in the
/// last frame, such as a progress dialog.
fn other_modal_open(ctx: &egui::Context) -> bool {
    let own = [overlay::layer(), slides::layer()];
    ctx.memory(|memory| memory.top_modal_layer())
        .is_some_and(|layer| !own.contains(&layer))
}
