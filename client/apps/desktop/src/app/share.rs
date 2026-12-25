//! Sharing our own screen: the button under the participants, the picker
//! dialog (screens and windows with live previews, quality, sound), the panel
//! the button opens while sharing, and the state the bridge reports back.

use super::App;
use crate::protocol::{Command, ShareState};
use crate::strings::Strings;
use crate::theme::{self, icon};
use egui::{pos2, vec2, Align2, Color32, CornerRadius, FontId, Rect, Sense, Stroke};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

/// Where our own share stands, as far as the bridge has told us.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Sharing {
    Starting,
    Live { viewers: usize },
}

/// What a share captures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Source {
    Monitor(usize),
    Window(i64),
}

/// One screen or window in the picker.
pub(super) struct Choice {
    pub source: Source,
    pub title: String,
    pub detail: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Tab {
    Screens,
    Windows,
}

/// The open picker dialog.
pub(super) struct Picker {
    /// When the screens and windows were last listed.
    listed_at: std::time::Instant,
    tab: Tab,
    monitors: Vec<Choice>,
    windows: Vec<Choice>,
    selected: Option<Source>,
    previews: Previews,
}

/// Bridge names of the quality presets, in the order of `share_quality_levels`.
pub(super) const QUALITIES: [&str; 6] = ["light", "standard", "high", "max", "source", "custom"];
/// "Personalizado": the values come from `share_custom`.
pub(super) const CUSTOM_QUALITY: usize = 5;
/// "standard": what a share used before there was a choice.
pub(super) const DEFAULT_QUALITY: usize = 1;

/// Longest window title shown, in characters; the rest is cut with an ellipsis.
const WINDOW_TITLE_MAX: usize = 44;
/// Picker thumbnails are taken again this often while they are on screen.
const PREVIEW_EVERY: Duration = Duration::from_secs(2);
/// Preview pictures are at most this big (they are drawn smaller).
const PREVIEW_SIZE: (u32, u32) = (384, 216);
/// The dialog's two columns: what can be shared, and how. Together with the
/// margins they fit the app's smallest window (1000 x 640).
const PICKER_WIDTH: f32 = 600.0;
const PICKER_SIDE_WIDTH: f32 = 280.0;
const PICKER_SIDE_MARGIN: f32 = 14.0;
const PICKER_HEIGHT: f32 = 580.0;
/// The side column without its preview.
const PICKER_SIDE_REST: f32 = 400.0;
const LIVE_PANEL_WIDTH: f32 = 320.0;
/// Cards per row: screens are few and worth a bigger picture.
const SCREEN_COLUMNS: usize = 2;
const WINDOW_COLUMNS: usize = 3;
const CARD_GAP: f32 = 12.0;
/// Title and detail under a card's picture.
const CARD_TEXT_HEIGHT: f32 = 52.0;
/// Room left between the dialog and the window's edges.
const WINDOW_MARGIN: f32 = 16.0;
/// The grid never gets shorter than this, however small the window.
const GRID_MIN_HEIGHT: f32 = 180.0;
/// Height of the custom quality rows under the grid.
const CUSTOM_HEIGHT: f32 = 236.0;

/// Small still pictures of sources, taken on a helper thread so a slow
/// window never stalls the interface.
pub(super) struct Previews {
    textures: HashMap<Source, egui::TextureHandle>,
    pending: Option<Receiver<(Source, egui::ColorImage)>>,
    /// The sources of the newest round: a different list is taken at once.
    asked: Vec<Source>,
    taken_at: Option<Instant>,
    every: Duration,
    size: (u32, u32),
}

impl Default for Previews {
    fn default() -> Self {
        Self {
            textures: HashMap::new(),
            pending: None,
            asked: Vec::new(),
            taken_at: None,
            every: PREVIEW_EVERY,
            size: PREVIEW_SIZE,
        }
    }
}

/// The share panel's live preview: twice its width, about 15 per second. It is
/// a copy of the screen, not the encoded stream (no decoder needed).
const PANEL_PREVIEW_EVERY: Duration = Duration::from_millis(66);
const PANEL_PREVIEW_SIZE: (u32, u32) = (640, 360);
/// The stage is large, so its picture is taken at the pixels it covers, never
/// more than this (nor than the source itself).
const STAGE_PREVIEW_EVERY: Duration = Duration::from_millis(66);
const STAGE_PREVIEW_MOST: (u32, u32) = (2560, 1440);
/// Stage sizes are rounded up to this, so resizing does not churn textures.
const STAGE_PREVIEW_STEP: u32 = 64;

/// The picture to take for a stage covering `pixels` of the display.
fn stage_preview_size(pixels: egui::Vec2) -> (u32, u32) {
    let round = |length: f32, most: u32| {
        (length.max(1.0) as u32)
            .next_multiple_of(STAGE_PREVIEW_STEP)
            .min(most)
    };
    (
        round(pixels.x, STAGE_PREVIEW_MOST.0),
        round(pixels.y, STAGE_PREVIEW_MOST.1),
    )
}

impl Previews {
    pub(super) fn live() -> Self {
        Self {
            every: PANEL_PREVIEW_EVERY,
            size: PANEL_PREVIEW_SIZE,
            ..Self::default()
        }
    }

    /// The stage's own-share view: as sharp as the space it is drawn in.
    pub(super) fn stage() -> Self {
        Self {
            every: STAGE_PREVIEW_EVERY,
            ..Self::default()
        }
    }

    /// The newest picture of our own running share, refreshed as it is used.
    pub(super) fn own_share(
        &mut self,
        ctx: &egui::Context,
        source: Option<Source>,
        pixels: egui::Vec2,
    ) -> Option<egui::TextureHandle> {
        self.size = stage_preview_size(pixels);
        self.refresh(ctx, source.into_iter().collect());
        source.and_then(|s| self.get(s).cloned())
    }

    /// Picks up finished pictures and starts the next round when due.
    fn refresh(&mut self, ctx: &egui::Context, sources: Vec<Source>) {
        while let Some(pending) = &self.pending {
            match pending.try_recv() {
                Ok((source, image)) => match self.textures.get_mut(&source) {
                    Some(texture) => texture.set(image, egui::TextureOptions::LINEAR),
                    None => {
                        let name = format!("share-preview-{source:?}");
                        let texture = ctx.load_texture(name, image, egui::TextureOptions::LINEAR);
                        self.textures.insert(source, texture);
                    }
                },
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => self.pending = None,
            }
        }
        let due =
            self.asked != sources || self.taken_at.is_none_or(|at| at.elapsed() >= self.every);
        if self.pending.is_none() && due && !sources.is_empty() {
            self.taken_at = Some(Instant::now());
            self.asked.clone_from(&sources);
            self.pending = take_previews(ctx.clone(), sources, self.size);
        }
        ctx.request_repaint_after(self.every.min(Duration::from_millis(250)));
    }

    fn get(&self, source: Source) -> Option<&egui::TextureHandle> {
        self.textures.get(&source)
    }
}

#[cfg(windows)]
fn take_previews(
    ctx: egui::Context,
    sources: Vec<Source>,
    max: (u32, u32),
) -> Option<Receiver<(Source, egui::ColorImage)>> {
    use ts6_bridge::share_media::{thumbnail, CaptureSource};
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("share-previews".into())
        .spawn(move || {
            // Each picture goes out as soon as it is taken, so one slow window
            // does not leave every card blank.
            for source in sources {
                let capture = match source {
                    Source::Monitor(index) => CaptureSource::Monitor(Some(index)),
                    Source::Window(id) => CaptureSource::Window(id),
                };
                let Some(picture) = thumbnail(capture, max.0, max.1) else {
                    continue;
                };
                let size = [picture.width as usize, picture.height as usize];
                let image = egui::ColorImage::from_rgba_unmultiplied(size, &picture.rgba);
                if sender.send((source, image)).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        })
        .ok()?;
    Some(receiver)
}

#[cfg(not(windows))]
fn take_previews(
    _ctx: egui::Context,
    _sources: Vec<Source>,
    _max: (u32, u32),
) -> Option<Receiver<(Source, egui::ColorImage)>> {
    None
}

/// "Title", shortened when long.
pub(super) fn window_title(title: &str) -> String {
    let title = title.trim();
    let mut shown: String = title.chars().take(WINDOW_TITLE_MAX).collect();
    if title.chars().count() > WINDOW_TITLE_MAX {
        shown.push('…');
    }
    shown
}

/// The program a window belongs to: "notepad" for "notepad.exe".
pub(super) fn window_detail(process: &str) -> String {
    match process.rsplit_once('.') {
        Some((name, extension)) if extension.eq_ignore_ascii_case("exe") => name.to_owned(),
        _ => process.to_owned(),
    }
}

/// "1920×1080 (principal)".
pub(super) fn monitor_detail(t: &Strings, width: u32, height: u32, primary: bool) -> String {
    let mut detail = format!("{width}×{height}");
    if primary {
        detail.push(' ');
        detail.push_str(t.share_primary);
    }
    detail
}

/// The short name of a quality level ("Padrão" of "Padrão · 720p …").
fn quality_name(label: &str) -> &str {
    label.split(" · ").next().unwrap_or(label)
}

/// What a level means: the part after its name.
fn quality_detail(label: &str) -> &str {
    label.split_once(" · ").map_or(label, |(_, rest)| rest)
}

/// The level names as shown in one row of segments.
fn quality_names(t: &Strings) -> Vec<&'static str> {
    t.share_quality_levels
        .iter()
        .map(|label| quality_name(label))
        .collect()
}

/// The user-facing text for a failure code from the bridge.
pub(super) fn failure_text(t: &Strings, reason: Option<&str>) -> &'static str {
    match reason {
        Some("unsupported") => t.share_unsupported,
        Some("timeout") => t.share_timeout,
        Some("offline") => t.share_offline,
        Some("busy") => t.share_busy,
        _ => t.share_capture,
    }
}

#[cfg(windows)]
fn list_sources(t: &Strings) -> (Vec<Choice>, Vec<Choice>) {
    let monitors = ts6_bridge::share_media::monitors()
        .into_iter()
        .map(|m| Choice {
            source: Source::Monitor(m.index),
            title: m.name.clone(),
            detail: monitor_detail(t, m.width, m.height, m.primary),
        })
        .collect();
    let windows = ts6_bridge::share_media::windows()
        .into_iter()
        .map(|w| Choice {
            source: Source::Window(w.id),
            title: window_title(&w.title),
            detail: window_detail(&w.process),
        })
        .collect();
    (monitors, windows)
}

#[cfg(not(windows))]
fn list_sources(_t: &Strings) -> (Vec<Choice>, Vec<Choice>) {
    (Vec::new(), Vec::new())
}

impl Picker {
    fn open(t: &Strings, current: Option<Source>) -> Self {
        // Monitors and windows change (docks, cables, apps): list them anew.
        let (monitors, windows) = list_sources(t);
        let tab = match current {
            Some(Source::Window(_)) => Tab::Windows,
            _ => Tab::Screens,
        };
        let primary = monitors
            .iter()
            .find(|c| c.detail.ends_with(t.share_primary))
            .or(monitors.first())
            .map(|c| c.source);
        Self {
            tab,
            monitors,
            windows,
            selected: current.or(primary),
            previews: Previews::default(),
            listed_at: std::time::Instant::now(),
        }
    }

    fn shown(&self) -> &[Choice] {
        match self.tab {
            Tab::Screens => &self.monitors,
            Tab::Windows => &self.windows,
        }
    }

    fn selected_choice(&self) -> Option<&Choice> {
        self.shown()
            .iter()
            .find(|choice| Some(choice.source) == self.selected)
    }

    fn start_source(&self) -> Option<Source> {
        self.selected_choice().map(|choice| choice.source)
    }
}

/// A segment of a tab or option row: the app's selected look, not a color.
fn segment(ui: &mut egui::Ui, label: &str, selected: bool) -> egui::Response {
    let font = FontId::new(13.0, theme::medium());
    let color = if selected { theme::TEXT } else { theme::TEXT_2 };
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, color);
    let (rect, response) = ui.allocate_exact_size(galley.size() + vec2(24.0, 14.0), Sense::click());
    response
        .widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, selected, label));
    let fill = if selected {
        theme::ACCENT_SOFT
    } else if response.hovered() {
        theme::SURFACE_HOVER
    } else {
        Color32::TRANSPARENT
    };
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(6), fill);
    if selected {
        painter.rect_stroke(
            rect,
            CornerRadius::same(6),
            Stroke::new(1.0, theme::BORDER),
            egui::StrokeKind::Inside,
        );
    }
    painter.galley(rect.center() - galley.size() / 2.0, galley, color);
    if response.has_focus() {
        theme::focus_ring(painter, rect);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn pill_galley(painter: &egui::Painter, text: &str) -> std::sync::Arc<egui::Galley> {
    painter.layout_no_wrap(
        text.to_owned(),
        FontId::new(11.5, theme::bold()),
        Color32::WHITE,
    )
}

fn pill_size(painter: &egui::Painter, text: &str) -> egui::Vec2 {
    pill_galley(painter, text).size() + vec2(16.0, 8.0)
}

/// A small label drawn over the preview, like the live badges of the cards.
fn overlay_pill(painter: &egui::Painter, at: egui::Pos2, text: &str, fill: Color32) {
    let galley = pill_galley(painter, text);
    let rect = Rect::from_min_size(at, galley.size() + vec2(16.0, 8.0));
    painter.rect_filled(rect, CornerRadius::same(4), fill);
    painter.galley(rect.center() - galley.size() / 2.0, galley, Color32::WHITE);
}

/// One row of equal options on a shared track; returns a newly picked index.
fn segmented(
    ui: &mut egui::Ui,
    width: f32,
    labels: &[&str],
    selected: usize,
    hint: &str,
) -> Option<usize> {
    let (track, _) = ui.allocate_exact_size(vec2(width, 34.0), Sense::hover());
    ui.painter()
        .rect_filled(track, CornerRadius::same(7), theme::BG);
    ui.painter().rect_stroke(
        track,
        CornerRadius::same(7),
        Stroke::new(1.0, theme::BORDER_SOFT),
        egui::StrokeKind::Inside,
    );
    let inner = track.shrink(3.0);
    let step = inner.width() / labels.len().max(1) as f32;
    let mut picked = None;
    for (index, label) in labels.iter().enumerate() {
        let rect = Rect::from_min_size(
            pos2(inner.left() + step * index as f32, inner.top()),
            vec2(step, inner.height()),
        );
        let is_selected = index == selected;
        let response = ui.interact(rect, ui.scope_id().with(("segment", index)), Sense::click());
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::RadioButton, true, is_selected, *label)
        });
        let painter = ui.painter();
        if is_selected {
            painter.rect_filled(rect, CornerRadius::same(5), theme::ACCENT_SOFT);
            painter.rect_stroke(
                rect,
                CornerRadius::same(5),
                Stroke::new(1.0, theme::BORDER),
                egui::StrokeKind::Inside,
            );
        } else if response.hovered() {
            painter.rect_filled(rect, CornerRadius::same(5), theme::SURFACE_RAISED);
        }
        let (color, family) = if is_selected {
            (theme::TEXT, theme::semibold())
        } else {
            (theme::TEXT_2, theme::medium())
        };
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            *label,
            FontId::new(13.0, family),
            color,
        );
        if response.has_focus() {
            theme::focus_ring(painter, rect);
        }
        let mut response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        if !hint.is_empty() {
            response = response.on_hover_text(hint);
        }
        if response.clicked() && !is_selected {
            picked = Some(index);
        }
    }
    picked
}

/// The quality levels, two to a row, so every name fits the side column.
fn quality_grid(ui: &mut egui::Ui, names: &[&str], selected: &mut usize) {
    let width = ui.available_width();
    for (row, pair) in names.chunks(2).enumerate() {
        let (track, _) = ui.allocate_exact_size(vec2(width, 30.0), Sense::hover());
        let half = (width - 6.0) / 2.0;
        for (column, name) in pair.iter().enumerate() {
            let index = row * 2 + column;
            let rect = Rect::from_min_size(
                track.min + vec2((half + 6.0) * column as f32, 0.0),
                vec2(half, track.height()),
            );
            let is_selected = index == *selected;
            let response =
                ui.interact(rect, ui.scope_id().with(("quality", index)), Sense::click());
            response.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::RadioButton, true, is_selected, *name)
            });
            let fill = if is_selected {
                theme::ACCENT_SOFT
            } else if response.hovered() {
                theme::SURFACE_HOVER
            } else {
                theme::SURFACE
            };
            let painter = ui.painter();
            painter.rect_filled(rect, CornerRadius::same(6), fill);
            painter.rect_stroke(
                rect,
                CornerRadius::same(6),
                Stroke::new(
                    1.0,
                    if is_selected {
                        theme::ACCENT
                    } else {
                        theme::BORDER
                    },
                ),
                egui::StrokeKind::Inside,
            );
            let (color, family) = if is_selected {
                (theme::TEXT, theme::semibold())
            } else {
                (theme::TEXT_2, theme::medium())
            };
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                *name,
                FontId::new(13.0, family),
                color,
            );
            if response.has_focus() {
                theme::focus_ring(painter, rect);
            }
            if response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                *selected = index;
            }
        }
    }
}

/// The row's name, left-aligned in a fixed column so the options line up.
fn row_label(ui: &mut egui::Ui, label: &str) {
    ui.allocate_ui_with_layout(
        vec2(110.0, 28.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_min_size(vec2(110.0, 28.0));
            ui.label(egui::RichText::new(label).color(theme::TEXT_2));
        },
    );
}

/// A hairline between rows of the custom quality, in the faintest border.
fn row_divider(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 9.0), Sense::hover());
    let y = rect.center().y.round() + 0.5;
    ui.painter().line_segment(
        [pos2(rect.left(), y), pos2(rect.right(), y)],
        Stroke::new(1.0, theme::BORDER_SOFT),
    );
}

/// One labelled row of options for the custom quality.
fn option_row<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    label: &str,
    options: &[(T, String)],
    value: &mut T,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        row_label(ui, label);
        ui.spacing_mut().item_spacing.x = 4.0;
        for (option, text) in options {
            if segment(ui, text, *value == *option).clicked() && *value != *option {
                *value = *option;
                changed = true;
            }
        }
    });
    changed
}

/// The "Personalizado" settings: resolution, frame rate, bitrate and the
/// shared sound's bitrate. Returns (picture changed, sound changed).
fn custom_rows(
    ui: &mut egui::Ui,
    t: &Strings,
    custom: &mut crate::store::CustomShare,
) -> (bool, bool) {
    use crate::store::{SHARE_FPS, SHARE_HEIGHTS, SHARE_KBPS_MAX, SHARE_KBPS_MIN, SHARE_KBPS_STEP};
    let heights: Vec<(u32, String)> = SHARE_HEIGHTS
        .iter()
        .map(|&h| {
            (
                h,
                if h == 0 {
                    t.share_custom_native.to_string()
                } else {
                    h.to_string()
                },
            )
        })
        .collect();
    let fps: Vec<(u32, String)> = SHARE_FPS.iter().map(|&f| (f, f.to_string())).collect();
    let mut video = option_row(ui, t.share_custom_resolution, &heights, &mut custom.height);
    row_divider(ui);
    video |= option_row(ui, t.share_custom_fps, &fps, &mut custom.fps);
    row_divider(ui);
    ui.horizontal(|ui| {
        row_label(ui, t.share_custom_bitrate);
        ui.spacing_mut().item_spacing.x = 4.0;
        let kbps = &mut custom.bitrate_kbps;
        if segment(ui, "\u{2212}", false).clicked() && *kbps > SHARE_KBPS_MIN {
            *kbps = kbps.saturating_sub(SHARE_KBPS_STEP).max(SHARE_KBPS_MIN);
            video = true;
        }
        let drag = ui.add(
            egui::DragValue::new(kbps)
                .range(SHARE_KBPS_MIN..=SHARE_KBPS_MAX)
                .speed(50.0)
                .suffix(" kbps"),
        );
        // A drag would rebuild the encoder at every step: only when it ends.
        video |= drag.drag_stopped() || (drag.changed() && !drag.dragged());
        if segment(ui, "+", false).clicked() && *kbps < SHARE_KBPS_MAX {
            *kbps = (*kbps + SHARE_KBPS_STEP).min(SHARE_KBPS_MAX);
            video = true;
        }
    });
    let audio_options: Vec<(u32, String)> = crate::store::SHARE_SOUND_KBPS
        .iter()
        .map(|&k| (k, k.to_string()))
        .collect();
    row_divider(ui);
    let audio = option_row(
        ui,
        t.share_custom_audio,
        &audio_options,
        &mut custom.sound_kbps,
    );
    (video, audio)
}

/// A picture fitted (letterboxed) inside `area`, or a placeholder glyph.
fn paint_preview(
    painter: &egui::Painter,
    area: Rect,
    texture: Option<&egui::TextureHandle>,
    glyph: &str,
) {
    painter.rect_filled(area, CornerRadius::same(6), theme::BG);
    match texture {
        Some(texture) => {
            let size = texture.size_vec2();
            let scale = (area.width() / size.x).min(area.height() / size.y);
            let rect = Rect::from_center_size(area.center(), size * scale);
            painter.image(
                texture.id(),
                rect,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        None => {
            painter.text(
                area.center(),
                Align2::CENTER_CENTER,
                glyph,
                FontId::new(26.0, theme::icons()),
                theme::TEXT_3,
            );
        }
    }
}

/// One card of the grid: preview on top, title and detail under it.
fn source_card(
    ui: &mut egui::Ui,
    choice: &Choice,
    width: f32,
    selected: bool,
    texture: Option<&egui::TextureHandle>,
) -> egui::Response {
    let preview_height = width * 9.0 / 16.0;
    let (rect, response) = ui.allocate_exact_size(
        vec2(width, preview_height + CARD_TEXT_HEIGHT),
        Sense::click(),
    );
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::RadioButton, true, selected, &choice.title)
    });
    let fill = if selected {
        theme::ACCENT_SOFT
    } else if response.hovered() {
        theme::SURFACE_HOVER
    } else {
        theme::SURFACE_RAISED
    };
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(8), fill);
    let stroke = if selected {
        Stroke::new(2.0, theme::ACCENT)
    } else {
        Stroke::new(1.0, theme::BORDER)
    };
    painter.rect_stroke(
        rect,
        CornerRadius::same(8),
        stroke,
        egui::StrokeKind::Inside,
    );
    let inner = rect.shrink(6.0);
    let preview = Rect::from_min_size(inner.min, vec2(inner.width(), preview_height - 6.0));
    paint_preview(painter, preview, texture, icon::SHARE_SCREEN);
    if selected {
        let center = preview.right_top() + vec2(-14.0, 14.0);
        painter.circle_filled(center, 10.0, theme::ACCENT);
        painter.text(
            center,
            Align2::CENTER_CENTER,
            icon::CHECK,
            FontId::new(13.0, theme::icons()),
            theme::BG,
        );
    }
    let text_width = inner.width() - 4.0;
    let title = theme::fit_text(
        painter,
        &choice.title,
        FontId::new(13.0, theme::medium()),
        theme::TEXT,
        text_width,
    );
    let detail = theme::fit_text(
        painter,
        &choice.detail,
        FontId::new(12.0, egui::FontFamily::Proportional),
        theme::TEXT_3,
        text_width,
    );
    let text_top = preview.bottom() + 8.0;
    painter.galley(pos2(inner.left() + 2.0, text_top), title, theme::TEXT);
    painter.galley(
        pos2(inner.left() + 2.0, text_top + 19.0),
        detail,
        theme::TEXT_3,
    );
    if response.has_focus() {
        theme::focus_ring(painter, rect);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn card_width(available: f32, columns: usize) -> f32 {
    (available - CARD_GAP * (columns as f32 - 1.0)) / columns as f32
}

/// The cards of the open tab, scrolling inside a fixed height. A click selects;
/// returns the source of a double click, which shares it at once.
fn source_grid(ui: &mut egui::Ui, t: &Strings, picker: &mut Picker, height: f32) -> Option<Source> {
    let mut start = None;
    let columns = match picker.tab {
        Tab::Screens => SCREEN_COLUMNS,
        Tab::Windows => WINDOW_COLUMNS,
    };
    let width = card_width(ui.available_width().min(PICKER_WIDTH), columns);
    egui::ScrollArea::vertical()
        .id_salt(columns)
        .min_scrolled_height(height)
        .max_height(height)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = CARD_GAP;
            let shown = picker.shown();
            if shown.is_empty() {
                let empty = match picker.tab {
                    Tab::Screens => t.share_no_monitor,
                    Tab::Windows => t.share_no_window,
                };
                ui.add_space(height / 2.0 - 16.0);
                ui.vertical_centered(|ui| {
                    ui.label(egui::RichText::new(empty).color(theme::TEXT_3))
                });
            }
            let mut clicked = None;
            for row in shown.chunks(columns) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = CARD_GAP;
                    for choice in row {
                        let selected = picker.selected == Some(choice.source);
                        let texture = picker.previews.get(choice.source);
                        let response = source_card(ui, choice, width, selected, texture);
                        if response.double_clicked() {
                            start = Some(choice.source);
                        } else if response.clicked() {
                            clicked = Some(choice.source);
                        }
                    }
                });
            }
            if clicked.is_some() {
                picker.selected = clicked;
            }
        });
    start
}

impl App {
    /// Applies a report from the bridge about our own share.
    pub(super) fn on_share_state(&mut self, update: ShareState) {
        let t = self.t;
        // Our share ended (not just restarting): close the view of it.
        let ended = matches!(update.state.as_str(), "stopped" | "failed");
        if ended && self.share_restart.is_none() && self.watching_self() {
            if let Some(own) = self.snapshot.as_ref().map(|s| s.own_client_id) {
                self.stop_watching(own);
            }
        }
        match update.state.as_str() {
            "starting" => self.sharing = Some(Sharing::Starting),
            "live" => {
                self.sharing = Some(Sharing::Live {
                    viewers: update.viewers,
                })
            }
            "stopped" => {
                if let Some(source) = self.share_restart.take() {
                    // We stopped to change the source or the quality.
                    self.send_share_start(source);
                } else if self.sharing.take().is_some() {
                    // Stopped by us clears the state first; reaching here with
                    // a share still on means the server or a disconnect ended it.
                    self.toast(t.share_ended, false);
                }
            }
            "failed" => {
                self.sharing = None;
                self.share_restart = None;
                self.toast(failure_text(t, update.reason.as_deref()), true);
            }
            _ => {}
        }
    }

    pub(super) fn stop_sharing(&mut self) {
        self.share_restart = None;
        if self.sharing.take().is_some() {
            self.send(Command::ShareStop);
        }
    }

    /// The quality and sound choice come back next time Mirage opens.
    fn remember_share_settings(&mut self) {
        let data = &mut self.store.data;
        if data.share_quality != Some(self.share_quality)
            || data.share_audio != self.share_audio
            || data.share_custom != self.share_custom
        {
            data.share_quality = Some(self.share_quality);
            data.share_audio = self.share_audio;
            data.share_custom = self.share_custom;
            self.store.save();
        }
    }

    fn send_share_start(&mut self, source: Source) {
        let (monitor, window) = match source {
            Source::Monitor(index) => (Some(index), None),
            Source::Window(id) => (None, Some(id)),
        };
        self.sharing = Some(Sharing::Starting);
        self.share_source = Some(source);
        self.remember_share_settings();
        self.send(Command::ShareStart {
            monitor,
            window,
            quality: QUALITIES.get(self.share_quality).copied(),
            custom: (self.share_quality == CUSTOM_QUALITY).then_some(self.share_custom),
            audio: self.share_audio,
            sound_kbps: self.share_sound_kbps(),
        });
    }

    /// Starts sharing `source`; a running share is stopped first and the new
    /// one starts once the bridge confirms the stop.
    fn share(&mut self, source: Source) {
        if self.sharing.is_some() {
            self.share_restart = Some(source);
            self.sharing = None;
            self.send(Command::ShareStop);
        } else {
            self.send_share_start(source);
        }
    }

    /// The share button: opens the picker, or, while sharing, a panel with a
    /// preview, the quality and the stop button.
    pub(super) fn share_button(&mut self, ui: &mut egui::Ui, size: f32) {
        let t = self.t;
        let Some(state) = self.sharing else {
            if theme::icon_button(ui, icon::SHARE_SCREEN, t.share_screen, false, size).clicked() {
                self.share_picker = Some(Picker::open(t, self.share_source));
            }
            return;
        };
        let label = match state {
            Sharing::Starting => t.share_starting.to_owned(),
            Sharing::Live { viewers: 0 } => t.share_live.to_owned(),
            Sharing::Live { viewers } => {
                format!("{} ({viewers} {})", t.share_live, t.share_watching)
            }
        };
        let response = theme::icon_button_live(ui, icon::SHARE_SCREEN, &label, size);
        let mut action = None;
        egui::Popup::from_toggle_button_response(&response)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| action = self.live_panel(ui, state));
        match action {
            Some(LiveAction::Stop) => {
                self.stop_sharing();
                egui::Popup::close_all(ui.ctx());
            }
            Some(LiveAction::Change) => {
                self.share_picker = Some(Picker::open(t, self.share_source));
                egui::Popup::close_all(ui.ctx());
            }
            Some(LiveAction::Quality) => {
                self.remember_share_settings();
                if let Some(quality) = QUALITIES.get(self.share_quality) {
                    let custom =
                        (self.share_quality == CUSTOM_QUALITY).then_some(self.share_custom);
                    let sound_kbps = self.share_sound_kbps();
                    self.send(Command::ShareQuality {
                        quality,
                        custom,
                        sound_kbps,
                    });
                }
            }
            None => {}
        }
    }

    /// The shared sound's bitrate: the custom choice, or the bridge default.
    fn share_sound_kbps(&self) -> Option<u32> {
        (self.share_quality == CUSTOM_QUALITY).then_some(self.share_custom.sound_kbps)
    }

    fn live_panel(&mut self, ui: &mut egui::Ui, state: Sharing) -> Option<LiveAction> {
        let t = self.t;
        let mut action = None;
        let width = LIVE_PANEL_WIDTH;
        ui.set_width(width);
        ui.spacing_mut().item_spacing.y = 0.0;
        let sources: Vec<Source> = self.share_source.into_iter().collect();
        self.share_previews.refresh(ui.ctx(), sources);

        // The picture leads: what viewers see, with the live state on it.
        let (area, _) = ui.allocate_exact_size(vec2(width, width * 9.0 / 16.0), Sense::hover());
        let texture = self.share_source.and_then(|s| self.share_previews.get(s));
        let painter = ui.painter();
        paint_preview(painter, area, texture, icon::SHARE_SCREEN);
        let (badge, badge_fill) = match state {
            Sharing::Starting => (t.share_starting_short, theme::SURFACE_HOVER),
            Sharing::Live { .. } => (t.share_live_badge, theme::DANGER),
        };
        overlay_pill(
            painter,
            area.left_top() + vec2(10.0, 10.0),
            badge,
            badge_fill,
        );
        if let Sharing::Live { viewers } = state {
            let text = format!("{viewers} {}", t.share_watching);
            let size = pill_size(painter, &text);
            let at = area.right_bottom() - size - vec2(10.0, 10.0);
            overlay_pill(painter, at, &text, Color32::from_black_alpha(170));
        }

        ui.add_space(12.0);
        let title = if self.share_source_title.is_empty() {
            t.share_screen
        } else {
            self.share_source_title.as_str()
        };
        let galley = theme::fit_text(
            ui.painter(),
            title,
            FontId::new(15.0, theme::semibold()),
            theme::TEXT,
            width,
        );
        let (rect, _) = ui.allocate_exact_size(vec2(width, galley.size().y), Sense::hover());
        ui.painter().galley(rect.min, galley, theme::TEXT);

        ui.add_space(16.0);
        theme::section_label(ui, t.share_quality);
        ui.add_space(6.0);
        let mut names = quality_names(t);
        // The panel is narrow: the long name of the custom level does not fit.
        if let Some(name) = names.get_mut(CUSTOM_QUALITY) {
            *name = t.voice_bitrate_custom;
        }
        if let Some(index) = segmented(
            ui,
            width,
            &names,
            self.share_quality,
            t.share_quality_restart,
        ) {
            self.share_quality = index;
            action = Some(LiveAction::Quality);
        }
        ui.add_space(6.0);
        if let Some(label) = t.share_quality_levels.get(self.share_quality) {
            ui.label(
                egui::RichText::new(quality_detail(label))
                    .color(theme::TEXT_3)
                    .size(12.0),
            );
        }
        if self.share_quality == CUSTOM_QUALITY {
            ui.add_space(10.0);
            ui.spacing_mut().item_spacing.y = 8.0;
            let (video, audio) = custom_rows(ui, t, &mut self.share_custom);
            if video || audio {
                action = Some(LiveAction::Quality);
            }
        }

        ui.add_space(16.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let half = (width - 8.0) / 2.0;
            if theme::button(ui, t.share_change, None, theme::Tone::Secondary, half).clicked() {
                action = Some(LiveAction::Change);
            }
            if theme::button(ui, t.share_stop_short, None, theme::Tone::Danger, half)
                .on_hover_text(t.share_stop)
                .clicked()
            {
                action = Some(LiveAction::Stop);
            }
        });
        action
    }

    /// The picker dialog, while it is open.
    pub(super) fn share_picker_window(&mut self, ctx: &egui::Context) {
        let t = self.t;
        let Some(picker) = self.share_picker.as_mut() else {
            return;
        };
        // Windows open and close while the dialog is up.
        const RELIST: std::time::Duration = std::time::Duration::from_secs(3);
        if picker.listed_at.elapsed() >= RELIST {
            (picker.monitors, picker.windows) = list_sources(t);
            picker.listed_at = std::time::Instant::now();
        }
        ctx.request_repaint_after(RELIST);
        let sources: Vec<Source> = picker.shown().iter().map(|c| c.source).collect();
        picker.previews.refresh(ctx, sources);
        // Both tabs share one height, so switching does not move the dialog.
        // 40 is the frame's margin above and below.
        let height = (ctx.content_rect().height() - WINDOW_MARGIN - 40.0).min(PICKER_HEIGHT);
        let width = PICKER_WIDTH
            .min(ctx.content_rect().width() - PICKER_SIDE_WIDTH - 120.0)
            .max(320.0);
        let mut close = false;
        let mut start = None;
        let modal = egui::Modal::new(egui::Id::unique("share-picker"))
            .frame(
                theme::card()
                    .fill(theme::SURFACE)
                    .inner_margin(egui::Margin::same(20)),
            )
            .show(ctx, |ui| {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 16.0;
                    ui.allocate_ui_with_layout(
                        vec2(width, height),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_min_size(vec2(width, height));
                            ui.set_max_width(width);
                            let top = ui.cursor().top();
                            ui.label(
                                egui::RichText::new(t.share_screen)
                                    .font(FontId::new(18.0, theme::semibold()))
                                    .color(theme::TEXT),
                            );
                            ui.add_space(12.0);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                for (tab, label, count) in [
                                    (Tab::Screens, t.share_screens, picker.monitors.len()),
                                    (Tab::Windows, t.share_windows, picker.windows.len()),
                                ] {
                                    let label = format!("{label}  {count}");
                                    if segment(ui, &label, picker.tab == tab).clicked() {
                                        picker.tab = tab;
                                    }
                                }
                            });
                            ui.add_space(12.0);
                            let custom = self.share_quality == CUSTOM_QUALITY;
                            let below = if custom { CUSTOM_HEIGHT + 10.0 } else { 0.0 };
                            let used = ui.cursor().top() - top;
                            let grid = (height - used - below).max(GRID_MIN_HEIGHT);
                            if let Some(source) = source_grid(ui, t, picker, grid) {
                                start = Some(source);
                            }
                            if custom {
                                ui.add_space(10.0);
                                egui::ScrollArea::vertical()
                                    .id_salt("share-custom")
                                    .max_height((height - used - grid - 10.0).max(90.0))
                                    .show(ui, |ui| custom_rows(ui, t, &mut self.share_custom));
                            }
                        },
                    );
                    egui::Frame::new()
                        .fill(theme::SIDEBAR)
                        .stroke(Stroke::new(1.0, theme::BORDER_SOFT))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(egui::Margin::same(PICKER_SIDE_MARGIN as i8))
                        .show(ui, |ui| {
                            ui.vertical(|ui| {
                                let inner = height - 2.0 * PICKER_SIDE_MARGIN - 2.0;
                                ui.set_width(PICKER_SIDE_WIDTH);
                                ui.set_min_height(inner);
                                // What will be shared, as large as the column allows.
                                let preview_height = (inner - PICKER_SIDE_REST)
                                    .clamp(90.0, PICKER_SIDE_WIDTH * 9.0 / 16.0);
                                let (preview, _) = ui.allocate_exact_size(
                                    vec2(PICKER_SIDE_WIDTH, preview_height),
                                    Sense::hover(),
                                );
                                let choice = picker.selected_choice();
                                let texture = choice.and_then(|c| picker.previews.get(c.source));
                                paint_preview(ui.painter(), preview, texture, icon::SHARE_SCREEN);
                                let (title, detail) = match choice {
                                    Some(choice) => (choice.title.as_str(), choice.detail.as_str()),
                                    None if picker.tab == Tab::Screens => (t.share_pick_screen, ""),
                                    None => (t.share_pick_window, ""),
                                };
                                ui.add_space(4.0);
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(title)
                                            .font(FontId::new(14.0, theme::semibold()))
                                            .color(theme::TEXT),
                                    )
                                    .truncate(),
                                );
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(detail).size(12.0).color(theme::TEXT_3),
                                    )
                                    .truncate(),
                                );

                                ui.add_space(10.0);
                                ui.label(egui::RichText::new(t.share_quality).color(theme::TEXT_2));
                                quality_grid(ui, &quality_names(t), &mut self.share_quality);
                                // Two lines are kept, so picking a level moves nothing.
                                let meaning = t
                                    .share_quality_levels
                                    .get(self.share_quality)
                                    .map_or("", |label| quality_detail(label));
                                ui.allocate_ui(vec2(PICKER_SIDE_WIDTH, 32.0), |ui| {
                                    ui.set_min_size(vec2(PICKER_SIDE_WIDTH, 32.0));
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(meaning)
                                                .size(12.0)
                                                .color(theme::TEXT_3),
                                        )
                                        .wrap(),
                                    );
                                });

                                let (label, hint) = match picker.tab {
                                    Tab::Screens => (t.share_audio, t.share_audio_hint),
                                    _ => (t.share_window_audio, t.share_window_audio_hint),
                                };
                                ui.horizontal(|ui| {
                                    theme::toggle(ui, &mut self.share_audio, label)
                                        .on_hover_text(hint);
                                    ui.label(egui::RichText::new(label).color(theme::TEXT_2))
                                        .on_hover_text(hint);
                                });

                                // The two answers sit at the foot of the column.
                                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                                    if theme::button(
                                        ui,
                                        t.cancel,
                                        None,
                                        theme::Tone::Secondary,
                                        PICKER_SIDE_WIDTH,
                                    )
                                    .clicked()
                                    {
                                        close = true;
                                    }
                                    let go = ui
                                        .add_enabled_ui(picker.start_source().is_some(), |ui| {
                                            theme::button(
                                                ui,
                                                t.share_start,
                                                None,
                                                theme::Tone::Primary,
                                                PICKER_SIDE_WIDTH,
                                            )
                                        })
                                        .inner;
                                    if go.clicked() {
                                        start = picker.start_source();
                                    }
                                });
                            });
                        });
                });
            });
        if modal.should_close() {
            close = true;
        }
        // Enter starts what is selected, unless a number is being typed.
        if start.is_none()
            && ctx.memory(|m| m.focused()).is_none()
            && ctx.input(|i| i.key_pressed(egui::Key::Enter))
        {
            start = picker.start_source();
        }
        if let Some(source) = start {
            if let Some(picker) = self.share_picker.take() {
                self.share_source_title = picker
                    .monitors
                    .iter()
                    .chain(&picker.windows)
                    .find(|c| c.source == source)
                    .map(|c| c.title.clone())
                    .unwrap_or_default();
            }
            self.share(source);
        } else if close {
            self.share_picker = None;
        }
    }
}

enum LiveAction {
    Stop,
    Change,
    Quality,
}

#[cfg(test)]
mod tests {
    #[test]
    fn sharing_requires_a_source_in_the_current_tab() {
        let source = super::Source::Monitor(0);
        let mut picker = super::Picker {
            listed_at: std::time::Instant::now(),
            tab: super::Tab::Screens,
            monitors: vec![super::Choice {
                source,
                title: "Test monitor".into(),
                detail: String::new(),
            }],
            windows: Vec::new(),
            selected: Some(source),
            previews: super::Previews::default(),
        };
        assert_eq!(picker.start_source(), Some(source));
        picker.tab = super::Tab::Windows;
        assert_eq!(picker.start_source(), None);
        picker.tab = super::Tab::Screens;
        picker.monitors.clear();
        assert_eq!(picker.start_source(), None);
    }
    use super::*;
    use crate::strings::PT;

    #[test]
    fn quality_names_match_the_bridge_and_the_labels() {
        assert_eq!(QUALITIES.len(), PT.share_quality_levels.len());
        assert_eq!(QUALITIES[DEFAULT_QUALITY], "standard");
        let mut unique = QUALITIES.to_vec();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), QUALITIES.len());
        let names: Vec<&str> = PT
            .share_quality_levels
            .iter()
            .map(|l| quality_name(l))
            .collect();
        assert_eq!(
            names,
            [
                "Leve",
                "Padrão",
                "Alta",
                "Máxima",
                "Original",
                "Personalizado"
            ]
        );
    }

    #[test]
    fn window_titles_are_cut_and_details_keep_the_app_and_size() {
        assert_eq!(window_title(" Notas "), "Notas");
        assert_eq!(window_detail("notepad.exe"), "notepad");
        assert_eq!(window_detail("Explorer.EXE"), "Explorer");
        assert_eq!(window_detail("HTTP Toolkit.exe"), "HTTP Toolkit");
        assert_eq!(window_detail(""), "");
        let long = "á".repeat(60);
        let title = window_title(&long);
        assert!(title.starts_with(&"á".repeat(44)));
        assert!(title.ends_with('…'));
        assert!(!title.contains(&"á".repeat(45)));
    }

    #[test]
    fn the_stage_preview_matches_the_pixels_it_covers() {
        use super::stage_preview_size;
        assert_eq!(stage_preview_size(egui::vec2(1500.0, 844.0)), (1536, 896));
        assert_eq!(stage_preview_size(egui::vec2(4000.0, 2000.0)), (2560, 1440));
        assert_eq!(stage_preview_size(egui::vec2(0.0, 0.0)), (64, 64));
    }

    #[test]
    fn each_preview_shows_as_soon_as_it_is_taken() {
        let ctx = egui::Context::default();
        let (sender, receiver) = std::sync::mpsc::channel();
        let mut previews = Previews {
            pending: Some(receiver),
            ..Previews::default()
        };
        let image = egui::ColorImage::filled([2, 2], Color32::WHITE);
        sender.send((Source::Window(1), image)).unwrap();
        // The helper thread is still working on the next one.
        previews.refresh(&ctx, Vec::new());
        assert!(previews.get(Source::Window(1)).is_some());
        assert!(previews.pending.is_some());
        drop(sender);
        previews.refresh(&ctx, Vec::new());
        assert!(previews.pending.is_none());
    }

    #[test]
    fn every_failure_code_has_its_own_text() {
        let texts: Vec<&str> = ["unsupported", "timeout", "offline", "busy", "capture"]
            .into_iter()
            .map(|code| failure_text(&PT, Some(code)))
            .collect();
        let mut unique = texts.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), texts.len());
        // An unknown code is still a capture problem, never a blank notice.
        assert_eq!(failure_text(&PT, Some("new")), PT.share_capture);
        assert_eq!(failure_text(&PT, None), PT.share_capture);
    }

    #[test]
    fn monitor_details_name_size_and_primary() {
        assert_eq!(
            monitor_detail(&PT, 3840, 2160, true),
            "3840×2160 (principal)"
        );
        assert_eq!(monitor_detail(&PT, 1920, 1080, false), "1920×1080");
    }
}
