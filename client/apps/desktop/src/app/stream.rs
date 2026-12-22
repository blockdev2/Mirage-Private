//! Watching participants' screen streams, up to two at once: the "AO VIVO"
//! badge on their tile, the views that take the participants' area, and their
//! states. Frames come from the embedded bridge's in-process slots (one per
//! stream), never the socket.

use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, FontId, Layout, Rect, Sense, Stroke,
    UiBuilder,
};
use ts6_bridge::stream_media::frame::frames;
use ts6_bridge::stream_media::{stream_audio, MAX_STREAM_VOLUME, MAX_WATCH};

use super::peer::volume_slider;
use super::App;
use crate::protocol::{ClientInfo, Command, StreamState};
use crate::strings::Strings;
use crate::theme::{self, icon};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum WatchState {
    Connecting,
    Playing,
    Failed(&'static str),
}

pub(super) struct Watching {
    pub client: u16,
    pub state: WatchState,
    /// The stream fills the whole window.
    pub fullscreen: bool,
    /// The stream is shown in its own window instead of the main one.
    pub popped: bool,
    /// The fullscreen state last sent to the separate window.
    popped_fullscreen: bool,
    texture: Option<egui::TextureHandle>,
    /// Sequence of the last frame shown.
    seen: u64,
    /// The bridge's slot this stream plays in, once it says so. Our own share
    /// has none.
    slot: Option<usize>,
}

impl Watching {
    fn new(client: u16, state: WatchState) -> Self {
        Self {
            client,
            state,
            fullscreen: false,
            popped: false,
            popped_fullscreen: false,
            texture: None,
            seen: 0,
            slot: None,
        }
    }
}

/// The user-facing text for a failure code from the bridge.
pub(super) fn failure_text(t: &Strings, reason: Option<&str>) -> &'static str {
    match reason {
        Some("refused") => t.stream_refused,
        Some("unsupported") => t.stream_unsupported,
        Some("network") => t.stream_network,
        Some("no_decoder") => t.stream_no_decoder,
        Some("no_picture") => "A transmissão conectou, mas a primeira imagem não chegou.",
        _ => t.stream_timeout,
    }
}

/// Repaints the window whenever the bridge publishes a frame.
pub(super) fn install_waker(ctx: &egui::Context) {
    for slot in 0..MAX_WATCH {
        let ctx = ctx.clone();
        frames(slot).set_waker(Box::new(move || ctx.request_repaint()));
    }
}

/// Height of the participants strip under the stream.
const STRIP_HEIGHT: f32 = 96.0;
const STRIP_GAP: f32 = 12.0;

/// The stage height for the room. Focus moves the strip's height into the
/// stage, so the block above the controls keeps its height and the chat does
/// not move, even when the room is shorter than the strip plus a minimum stage.
fn stage_height(room: f32, focus: bool) -> f32 {
    let strip = STRIP_HEIGHT + STRIP_GAP;
    let normal = (room - strip).max(STRIP_HEIGHT);
    if focus {
        normal + strip
    } else {
        normal
    }
}

/// Where each of `count` streams goes in `area`: side by side or one above the
/// other, whichever gives the bigger 16:9 pictures.
fn tiles(area: Rect, count: usize) -> Vec<Rect> {
    if count < 2 {
        return vec![area];
    }
    let picture_width = |room: egui::Vec2| room.x.min(room.y * 16.0 / 9.0);
    let side = vec2((area.width() - STRIP_GAP) / 2.0, area.height());
    let stacked = vec2(area.width(), (area.height() - STRIP_GAP) / 2.0);
    let (size, step) = if picture_width(side) >= picture_width(stacked) {
        (side, vec2(side.x + STRIP_GAP, 0.0))
    } else {
        (stacked, vec2(0.0, stacked.y + STRIP_GAP))
    };
    (0..count)
        .map(|index| Rect::from_min_size(area.min + step * index as f32, size))
        .collect()
}

/// The focus button only exists in the main window, outside fullscreen.
fn focus_control_visible(popped: bool, fullscreen: bool) -> bool {
    !popped && !fullscreen
}

impl App {
    /// Whether one of the stream views shows our own share.
    pub(super) fn watching_self(&self) -> bool {
        let own = self.snapshot.as_ref().map(|s| s.own_client_id);
        self.watching.iter().any(|w| Some(w.client) == own)
    }

    fn watched_mut(&mut self, client: u16) -> Option<&mut Watching> {
        self.watching.iter_mut().find(|w| w.client == client)
    }

    pub(super) fn watch_stream(&mut self, client: u16) {
        if self.watching.iter().any(|w| w.client == client) {
            return;
        }
        // Full: the newest view gives way. It is stopped first, so the bridge
        // frees the same slot the view is leaving.
        if self.watching.len() >= MAX_WATCH {
            if let Some(last) = self.watching.last().map(|w| w.client) {
                self.stop_watching(last);
            }
        }
        if self.snapshot.as_ref().map(|s| s.own_client_id) == Some(client) {
            // Our own share: shown from the screen copy, nothing to join.
            self.watching
                .push(Watching::new(client, WatchState::Playing));
            return;
        }
        self.watching
            .push(Watching::new(client, WatchState::Connecting));
        self.send(Command::WatchStream { client });
    }

    pub(super) fn stop_watching(&mut self, client: u16) {
        let own = self.snapshot.as_ref().map(|s| s.own_client_id) == Some(client);
        let before = self.watching.len();
        self.watching.retain(|w| w.client != client);
        if self.watching.len() != before && !own {
            self.send(Command::StopWatching { client });
        }
        if self.watching.is_empty() {
            self.stream_focus = false;
        }
    }

    pub(super) fn on_stream_state(&mut self, update: StreamState) {
        let t = self.t;
        let Some(watching) = self.watched_mut(update.client) else {
            return;
        };
        watching.slot = Some(update.slot.min(MAX_WATCH - 1));
        match update.state.as_str() {
            "connecting" => watching.state = WatchState::Connecting,
            "playing" => watching.state = WatchState::Playing,
            "ended" => {
                self.watching.retain(|w| w.client != update.client);
                if self.watching.is_empty() {
                    self.stream_focus = false;
                }
                self.chat_notice = Some(t.stream_ended);
            }
            "failed" => {
                watching.state = WatchState::Failed(failure_text(t, update.reason.as_deref()));
            }
            _ => {}
        }
    }

    /// Closes the views of people who left our channel; the bridge ends their
    /// streams on its own side.
    pub(super) fn check_watched(&mut self) {
        if self.watching.is_empty() {
            return;
        }
        let present = |client: u16| {
            self.snapshot.as_ref().is_some_and(|snapshot| {
                let own = snapshot
                    .clients
                    .iter()
                    .find(|c| c.is_self)
                    .map(|c| c.channel_id);
                snapshot
                    .clients
                    .iter()
                    .any(|c| c.id == client && Some(c.channel_id) == own)
            })
        };
        let gone: Vec<u16> = self
            .watching
            .iter()
            .map(|w| w.client)
            .filter(|&client| !present(client))
            .collect();
        for client in gone {
            self.stop_watching(client);
        }
    }

    /// The streams above a strip of small participant tiles; focus hides the
    /// strip and gives its room to the streams.
    pub(super) fn watching_area(
        &mut self,
        ui: &mut egui::Ui,
        participants: &[&ClientInfo],
        room: f32,
    ) {
        let focus = self.stream_focus;
        // The heights below add up to `room` exactly.
        ui.spacing_mut().item_spacing.y = 0.0;
        let width = ui.available_width();
        let (stage, _) =
            ui.allocate_exact_size(vec2(width, stage_height(room, focus)), Sense::hover());
        // Collected first: a view can close itself while being drawn.
        let views: Vec<(u16, bool)> = self.watching.iter().map(|w| (w.client, w.popped)).collect();
        for ((client, popped), area) in views.iter().zip(tiles(stage, views.len())) {
            if *popped {
                self.popped_placeholder(ui, area, *client);
            } else {
                self.stream_stage(ui, area, *client);
            }
        }
        if !focus {
            ui.add_space(STRIP_GAP);
            self.participant_strip(ui, participants, STRIP_HEIGHT);
        }
    }

    /// Where the stream was, while it is in its own window.
    fn popped_placeholder(&mut self, ui: &mut egui::Ui, stage: Rect, client: u16) {
        let t = self.t;
        let painter = ui.painter();
        painter.rect_filled(stage, CornerRadius::same(8), theme::SURFACE);
        painter.rect_stroke(
            stage,
            CornerRadius::same(8),
            Stroke::new(1.0, theme::BORDER_SOFT),
            egui::StrokeKind::Inside,
        );
        painter.text(
            stage.center() - vec2(0.0, 30.0),
            Align2::CENTER_CENTER,
            icon::ARROW_SQUARE_OUT,
            FontId::new(28.0, theme::icons()),
            theme::TEXT_3,
        );
        painter.text(
            stage.center(),
            Align2::CENTER_CENTER,
            t.stream_popped,
            FontId::new(14.0, theme::medium()),
            theme::TEXT_2,
        );
        let button = Rect::from_center_size(stage.center() + vec2(0.0, 40.0), vec2(170.0, 40.0));
        let mut child = ui.new_child(
            UiBuilder::new()
                .max_rect(button)
                .id_salt(("stream-popped", client)),
        );
        if theme::button(
            &mut child,
            t.stream_pop_in,
            None,
            theme::Tone::Secondary,
            170.0,
        )
        .clicked()
        {
            if let Some(watching) = self.watched_mut(client) {
                watching.popped = false;
            }
        }
    }

    /// Each popped-out stream in a window of its own. Closing that window
    /// brings the stream back into the main one.
    pub(super) fn stream_popout(&mut self, ctx: &egui::Context) {
        let popped: Vec<u16> = self
            .watching
            .iter()
            .filter(|w| w.popped)
            .map(|w| w.client)
            .collect();
        for client in popped {
            let title = self
                .client_name(client)
                .map(|name| format!("{name} · Mirage"))
                .unwrap_or_else(|| "Mirage".to_string());
            ctx.show_viewport_immediate(
                egui::ViewportId::from_hash_of(("mirage-stream-window", client)),
                egui::ViewportBuilder::default()
                    .with_title(title)
                    .with_inner_size([1280.0, 760.0])
                    .with_min_inner_size([480.0, 300.0]),
                |ctx, _class| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE.fill(Color32::from_rgb(8, 9, 11)))
                        .show(ctx, |ui| {
                            let stage = ui.max_rect();
                            self.stream_stage(ui, stage, client);
                        });
                    let closed = ctx.input(|i| i.viewport().close_requested());
                    if let Some(watching) = self.watched_mut(client) {
                        if closed {
                            watching.popped = false;
                            watching.fullscreen = false;
                        } else if watching.fullscreen != watching.popped_fullscreen {
                            watching.popped_fullscreen = watching.fullscreen;
                            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(
                                watching.fullscreen,
                            ));
                        }
                    }
                },
            );
        }
    }

    /// The stream that fills the main window, if one does.
    pub(super) fn fullscreen_stream(&self) -> Option<u16> {
        self.watching
            .iter()
            .find(|w| w.fullscreen && !w.popped)
            .map(|w| w.client)
    }

    /// Puts the window in or out of fullscreen to match the stream views.
    pub(super) fn sync_stream_fullscreen(&mut self, ctx: &egui::Context) {
        let wanted = self.fullscreen_stream().is_some();
        if wanted != self.window_fullscreen {
            self.window_fullscreen = wanted;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(wanted));
        }
    }

    fn client_name(&self, client: u16) -> Option<String> {
        self.snapshot
            .as_ref()?
            .clients
            .iter()
            .find(|c| c.id == client)
            .map(|c| c.name.clone())
    }

    fn toggle_fullscreen(&mut self, client: u16) {
        let Some(on) = self
            .watching
            .iter()
            .find(|w| w.client == client)
            .map(|w| !w.fullscreen)
        else {
            return;
        };
        if on {
            self.stream_focus = false;
        }
        for watching in &mut self.watching {
            if watching.client == client {
                watching.fullscreen = on;
            } else if !watching.popped {
                watching.fullscreen = false;
            }
        }
    }

    pub(super) fn stream_stage(&mut self, ui: &mut egui::Ui, stage: Rect, client: u16) {
        let t = self.t;
        let name = self.client_name(client).unwrap_or_default();
        let own = self.snapshot.as_ref().map(|s| s.own_client_id) == Some(client);
        let own_picture = if own {
            let pixels = stage.size() * ui.ctx().pixels_per_point();
            self.stream_previews
                .own_share(ui.ctx(), self.share_source, pixels)
        } else {
            None
        };
        let focused = self.stream_focus;
        let Some(watching) = self.watched_mut(client) else {
            return;
        };
        if own {
            watching.texture = own_picture;
        } else if let Some((sequence, frame)) = watching
            .slot
            .and_then(|slot| frames(slot).take_latest(watching.seen))
        {
            watching.seen = sequence;
            // Decoded video is opaque, so premultiplied is the same picture
            // without the per-pixel unmultiply.
            let image = egui::ColorImage::from_rgba_premultiplied(
                [frame.width as usize, frame.height as usize],
                &frame.rgba,
            );
            match &mut watching.texture {
                Some(texture) => texture.set(image, egui::TextureOptions::LINEAR),
                None => {
                    watching.texture = Some(ui.ctx().load_texture(
                        "stream",
                        image,
                        egui::TextureOptions::LINEAR,
                    ))
                }
            }
        }

        // With a picture the stage is just the picture, floating on the page
        // (no black bars); the overlays follow its corners.
        let picture = match (watching.state, &watching.texture) {
            (WatchState::Failed(_), _) | (_, None) => None,
            (_, Some(texture)) => {
                // Contain: the whole screen, never distorted.
                let size = texture.size_vec2();
                let scale = (stage.width() / size.x).min(stage.height() / size.y);
                Some(Rect::from_center_size(stage.center(), size * scale))
            }
        };
        let stage = picture.unwrap_or(stage);
        let fullscreen = watching.fullscreen;
        let popped = watching.popped;
        let state = watching.state;
        let texture = watching.texture.clone();
        // Only a stream that plays through us has a volume.
        let sink = watching.slot.filter(|_| !own).map(stream_audio);
        let focus_control = focus_control_visible(popped, fullscreen);
        let mut controls_width = 8.0 + 36.0;
        if focus_control {
            controls_width += 44.0;
        }
        if sink.is_some() {
            controls_width += 44.0;
        }
        // Two streams side by side can be narrow: the slider goes first.
        let slider = sink.is_some() && stage.width() >= controls_width + 112.0 + 16.0;
        if slider {
            controls_width += 112.0;
        }
        let bar = Rect::from_min_size(
            stage.right_bottom() - vec2(8.0 + controls_width, 8.0 + 40.0),
            vec2(controls_width, 40.0),
        );
        let painter = ui.painter().with_clip_rect(stage);
        if picture.is_none() {
            painter.rect_filled(stage, CornerRadius::same(8), Color32::from_rgb(8, 9, 11));
        }
        match (state, &texture) {
            (WatchState::Failed(text), _) => {
                painter.text(
                    stage.center() - vec2(0.0, 12.0),
                    Align2::CENTER_CENTER,
                    icon::SHARE_SCREEN,
                    FontId::new(32.0, theme::icons()),
                    theme::TEXT_3,
                );
                painter.text(
                    stage.center() + vec2(0.0, 24.0),
                    Align2::CENTER_CENTER,
                    text,
                    FontId::new(14.0, theme::medium()),
                    theme::TEXT_2,
                );
            }
            (_, Some(texture)) => {
                egui::Image::new((texture.id(), stage.size()))
                    .corner_radius(8)
                    .paint_at(ui, stage);
            }
            (_, None) => {
                let spin = ui.input(|i| i.time) as f32 * 4.0;
                let center = stage.center() - vec2(0.0, 12.0);
                for dot in 0..8 {
                    let angle = spin + dot as f32 * std::f32::consts::TAU / 8.0;
                    let alpha = (dot as f32 + 1.0) / 8.0;
                    painter.circle_filled(
                        center + vec2(angle.cos(), angle.sin()) * 14.0,
                        3.0,
                        theme::TEXT_2.gamma_multiply(alpha),
                    );
                }
                painter.text(
                    stage.center() + vec2(0.0, 24.0),
                    Align2::CENTER_CENTER,
                    t.stream_connecting,
                    FontId::new(14.0, theme::medium()),
                    theme::TEXT_2,
                );
                ui.ctx().request_repaint();
            }
        }

        // Double click toggles fullscreen; Esc leaves it. Registered before the
        // buttons so they win where they overlap.
        let stage_id = ui.scope_id().with(("stream-stage", client));
        let stage_response = ui.interact(stage, stage_id, Sense::click());
        let mut toggle_fullscreen = stage_response.double_clicked();
        if fullscreen && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            toggle_fullscreen = true;
        }
        // Like a video player: the overlay shows while the pointer moves over the
        // stage (or something is pressed) and fades out after a short idle.
        const IDLE_HIDE: f64 = 2.5;
        let idle_id = ui.scope_id().with(("stream-idle", client));
        let now = ui.input(|i| i.time);
        let over = ui.rect_contains_pointer(stage) || ui.rect_contains_pointer(bar);
        if over && ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO || i.pointer.any_down()) {
            ui.data_mut(|d| d.insert_temp(idle_id, now));
        }
        let last_active = ui.data(|d| d.get_temp::<f64>(idle_id)).unwrap_or(f64::MIN);
        let idle_left = last_active + IDLE_HIDE - now;
        let show = picture.is_none() || (over && idle_left > 0.0);
        if show && idle_left > 0.0 {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f64(idle_left));
        }
        let opacity = ui.ctx().animate_bool(idle_id.with("fade"), show);
        if opacity <= 0.0 {
            if over {
                ui.ctx().set_cursor_icon(egui::CursorIcon::None);
            }
            if toggle_fullscreen {
                self.toggle_fullscreen(client);
            }
            return;
        }
        let mut painter = painter;
        painter.multiply_opacity(opacity);

        // Who is live, top-left.
        let badge = live_badge(&painter, stage.left_top() + vec2(12.0, 12.0), t.live_badge);
        let title = theme::fit_text(
            &painter,
            &name,
            FontId::new(13.0, theme::semibold()),
            Color32::WHITE,
            stage.right() - badge.right() - 104.0,
        );
        painter.galley(
            pos2(badge.right() + 8.0, badge.center().y - title.size().y / 2.0),
            title,
            Color32::WHITE,
        );

        // Close, top-right.
        let close = Rect::from_min_size(stage.right_top() + vec2(-44.0, 8.0), vec2(36.0, 36.0));
        painter.rect(
            close,
            CornerRadius::same(8),
            Color32::from_black_alpha(140),
            Stroke::NONE,
            egui::StrokeKind::Inside,
        );
        let mut tools = ui.new_child(
            UiBuilder::new()
                .max_rect(close)
                .id_salt(("stream-close", client)),
        );
        tools.multiply_opacity(opacity);
        if theme::glyph_button(&mut tools, icon::X, t.stop_watching, 36.0, 0.0).clicked() {
            self.stop_watching(client);
            return;
        }
        let pop = close.translate(vec2(-44.0, 0.0));
        painter.rect(
            pop,
            CornerRadius::same(8),
            Color32::from_black_alpha(140),
            Stroke::NONE,
            egui::StrokeKind::Inside,
        );
        let pop_label = if popped {
            t.stream_pop_in
        } else {
            t.stream_pop_out
        };
        let mut pop_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(pop)
                .id_salt(("stream-pop", client)),
        );
        pop_ui.multiply_opacity(opacity);
        if theme::glyph_button(&mut pop_ui, icon::ARROW_SQUARE_OUT, pop_label, 36.0, 0.0).clicked()
        {
            if let Some(watching) = self.watched_mut(client) {
                watching.popped = !watching.popped;
                watching.fullscreen = false;
            }
            self.stream_focus = false;
            return;
        }

        // Volume, mute, focus and fullscreen, bottom-right.
        painter.rect(
            bar,
            CornerRadius::same(8),
            Color32::from_black_alpha(140),
            Stroke::NONE,
            egui::StrokeKind::Inside,
        );
        let mut controls = ui.new_child(
            UiBuilder::new()
                .max_rect(bar.shrink2(vec2(4.0, 2.0)))
                .id_salt(("stream-controls", client))
                .layout(Layout::left_to_right(Align::Center)),
        );
        controls.multiply_opacity(opacity);
        if let Some(sink) = sink {
            let (muted, mut volume) = (sink.muted(), sink.volume());
            let glyph = if muted || volume <= 0.0 {
                icon::SPEAKER_SLASH
            } else if volume < 0.5 {
                icon::SPEAKER_LOW
            } else {
                icon::SPEAKER
            };
            let label = if muted {
                t.stream_unmute
            } else {
                t.stream_mute
            };
            if theme::glyph_button(&mut controls, glyph, label, 36.0, 0.0).clicked() {
                sink.set_muted(!muted);
            }
            if slider {
                controls.allocate_ui(vec2(104.0, 36.0), |ui| {
                    ui.centered_and_justified(|ui| {
                        if volume_slider(ui, &mut volume, MAX_STREAM_VOLUME) {
                            sink.set_volume(volume);
                            sink.set_muted(false);
                        }
                    })
                    .response
                    .on_hover_text(t.stream_volume);
                });
            }
        }
        if focus_control {
            let label = if focused {
                t.stream_focus_exit
            } else {
                t.stream_focus_enter
            };
            if focus_button(&mut controls, focused, label)
                .on_hover_text(label)
                .clicked()
            {
                self.stream_focus = !focused;
                ui.ctx().request_repaint();
            }
        }
        let label = if fullscreen {
            t.fullscreen_exit
        } else {
            t.fullscreen_enter
        };
        if fullscreen_button(&mut controls, fullscreen, label)
            .on_hover_text(label)
            .clicked()
        {
            toggle_fullscreen = true;
        }
        if toggle_fullscreen {
            self.toggle_fullscreen(client);
        }
    }
}

/// A screen outline with an up chevron to expand the stream, down to restore.
fn focus_button(ui: &mut egui::Ui, active: bool, label: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, active, label));
    let hot = response.hovered() || response.has_focus();
    let ink = if active && !hot {
        theme::ACCENT
    } else if hot {
        Color32::WHITE
    } else {
        theme::TEXT_3
    };
    let painter = ui.painter();
    let screen = Rect::from_center_size(rect.center() - vec2(0.0, 1.0), vec2(22.0, 16.0));
    painter.rect_stroke(
        screen,
        CornerRadius::same(3),
        Stroke::new(1.4, ink),
        egui::StrokeKind::Inside,
    );
    let stroke = Stroke::new(1.6, ink);
    let tip = if active { 3.0 } else { -3.0 };
    let shoulder = -tip * 0.6;
    let center = screen.center();
    painter.line_segment(
        [center + vec2(-4.0, shoulder), center + vec2(0.0, tip)],
        stroke,
    );
    painter.line_segment(
        [center + vec2(4.0, shoulder), center + vec2(0.0, tip)],
        stroke,
    );
    if response.has_focus() {
        theme::focus_ring(painter, rect);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Four corner brackets: pointing outward to enter fullscreen, inward to leave.
fn fullscreen_button(ui: &mut egui::Ui, leave: bool, label: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let ink = if response.hovered() || response.has_focus() {
        Color32::WHITE
    } else {
        theme::TEXT_3
    };
    let stroke = Stroke::new(1.6, ink);
    let (edge, arm) = if leave { (3.0, 5.0) } else { (8.0, 5.0) };
    // Entering: brackets sit at the outer corners with arms toward the center.
    // Leaving: brackets sit near the center with arms pointing out.
    let direction = if leave { 1.0 } else { -1.0 };
    for (sx, sy) in [(-1.0f32, -1.0f32), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        let corner = rect.center() + vec2(sx * edge, sy * edge);
        let horizontal = corner + vec2(sx * arm * direction, 0.0);
        let vertical = corner + vec2(0.0, sy * arm * direction);
        ui.painter().line_segment([corner, horizontal], stroke);
        ui.painter().line_segment([corner, vertical], stroke);
    }
    response
}

/// The red "AO VIVO" pill; returns its rect.
pub(super) fn live_badge(painter: &egui::Painter, at: egui::Pos2, text: &str) -> Rect {
    let galley = painter.layout_no_wrap(
        text.to_string(),
        FontId::new(10.5, theme::semibold()),
        Color32::WHITE,
    );
    let rect = Rect::from_min_size(at, galley.size() + vec2(12.0, 6.0));
    painter.rect_filled(rect, CornerRadius::same(4), theme::DANGER);
    painter.galley(rect.min + vec2(6.0, 3.0), galley, Color32::WHITE);
    rect
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::strings::PT;

    #[test]
    fn focus_gives_the_participant_strip_to_the_stage() {
        assert_eq!(stage_height(500.0, false), 392.0);
        assert_eq!(stage_height(500.0, true), 500.0);
        for room in [80.0, 100.0, 200.0, 204.0, 300.0, 500.0] {
            assert_eq!(
                stage_height(room, false) + STRIP_HEIGHT + STRIP_GAP,
                stage_height(room, true),
                "focus must keep the block above the controls at the same height for {room}"
            );
        }
        assert_eq!(stage_height(80.0, true), 204.0);
    }

    #[test]
    fn two_streams_go_wherever_their_pictures_are_bigger() {
        let wide = Rect::from_min_size(pos2(0.0, 0.0), vec2(1600.0, 600.0));
        let side = tiles(wide, 2);
        assert_eq!(side[0].size(), vec2(794.0, 600.0));
        assert_eq!(side[1].min, pos2(806.0, 0.0));
        let tall = Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 900.0));
        let stacked = tiles(tall, 2);
        assert_eq!(stacked[0].size(), vec2(600.0, 444.0));
        assert_eq!(stacked[1].min, pos2(0.0, 456.0));
        assert_eq!(tiles(wide, 1), vec![wide]);
    }

    #[test]
    fn the_focus_button_is_hidden_in_fullscreen_and_popout() {
        assert!(focus_control_visible(false, false));
        assert!(!focus_control_visible(true, false));
        assert!(!focus_control_visible(false, true));
        assert!(!focus_control_visible(true, true));
    }

    #[test]
    fn focus_labels_are_distinct_and_in_portuguese() {
        assert_eq!(PT.stream_focus_enter, "Expandir transmissão");
        assert_eq!(PT.stream_focus_exit, "Mostrar participantes");
    }

    #[test]
    fn every_failure_code_has_its_own_text() {
        let t = &PT;
        let texts: Vec<&str> = [
            "refused",
            "timeout",
            "unsupported",
            "network",
            "no_decoder",
            "no_picture",
        ]
        .into_iter()
        .map(|code| failure_text(t, Some(code)))
        .collect();
        let mut unique = texts.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), texts.len());
        assert_eq!(
            failure_text(t, Some("network")),
            "Não foi possível conectar à transmissão (rede bloqueada?)."
        );
    }
}
