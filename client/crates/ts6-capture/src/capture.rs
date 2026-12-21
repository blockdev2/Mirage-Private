//! Monitor capture with Windows Graphics Capture, feeding the GPU encoder.
//!
//! Everything runs inside the capture callback, on the capture thread: copy,
//! scale and convert on the GPU, encode, and push the units into a bounded
//! channel. The callback never blocks on the consumer; when the channel is
//! full the unit is dropped and the next one is forced to be a keyframe so a
//! viewer recovers by itself.
//!
//! Windows Graphics Capture delivers a frame only when the screen changes, so
//! a perfectly still screen produces no new units until something moves.

use crate::config::{fit_size, CaptureConfig, CaptureSource, EncodedUnit};
use crate::convert::Converter;
use crate::encoder::{ContextProtection, H264Encoder, MfRuntime};
use anyhow::{anyhow, Context as _, Result};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows_capture::{
    capture::{CaptureControl, Context, GraphicsCaptureApiHandler},
    frame::Frame,
    graphics_capture_api::{GraphicsCaptureApi, InternalCaptureControl},
    monitor::Monitor,
    settings::{
        ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings,
        MinimumUpdateIntervalSettings, SecondaryWindowSettings, Settings,
    },
    window::Window,
};

/// Keeps the process's COM multithreaded apartment alive.
///
/// Windows Graphics Capture caches WinRT factories in statics. Each capture
/// runs on its own thread, and when the last thread of the multithreaded
/// apartment ends the apartment is torn down: the cached factory then dangles
/// and the next capture crashes inside `GraphicsCaptureApi::is_supported`
/// (access violation on the second to fourth start). One never-released usage
/// count keeps the apartment, and the cached factories, valid.
fn keep_mta_alive() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // SAFETY: no arguments to get wrong; the cookie is deliberately never
        // released, so the apartment lives as long as the process.
        let _ = unsafe { windows::Win32::System::Com::CoIncrementMTAUsage() };
    });
}

/// Encoded units waiting for the consumer.
const QUEUE: usize = 8;

struct Flags {
    config: CaptureConfig,
    /// A new size, rate and bitrate to switch to at the next frame.
    next: Arc<Mutex<Option<CaptureConfig>>>,
    units: SyncSender<EncodedUnit>,
    keyframe: Arc<AtomicBool>,
    /// Ceiling on the bitrate in kbit/s while the path is weak; 0 is none.
    cap_kbps: Arc<AtomicU32>,
    stop: Arc<AtomicBool>,
    failure: Arc<Mutex<Option<String>>>,
}

/// Confines COM objects to the capture thread.
///
/// The capture handler must be `Send` to be handed to Windows Graphics Capture,
/// but the pipeline inside it is created lazily on the first frame and used
/// only from the frame callback, which runs on the capture thread's own
/// dispatcher. It is never moved or shared after that. The apartment is
/// multithreaded and the D3D11 context has multithread protection on.
struct Confined<T>(T);

// SAFETY: see the type's documentation; the value never crosses threads once
// it exists.
unsafe impl<T> Send for Confined<T> {}

/// What exists once the first frame has told us the source size.
struct Pipeline {
    source: (u32, u32),
    converter: Converter,
    encoder: H264Encoder,
    _protection: ContextProtection,
}

struct Handler {
    flags: Flags,
    // Field order is drop order: encoder resources go before Media Foundation.
    pipeline: Option<Confined<Pipeline>>,
    _runtime: MfRuntime,
    started: Instant,
    last: Option<Instant>,
}

impl Handler {
    fn frame(&mut self, frame: &mut Frame) -> Result<()> {
        let next = self
            .flags
            .next
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(next) = next {
            // New quality: rebuild the converter and encoder; the stream
            // goes on, starting again on a keyframe with new parameter sets.
            self.flags.config = next;
            self.pipeline = None;
        }
        let config = self.flags.config;
        let now = Instant::now();
        if !frame_due(self.last, now, config.fps) {
            return Ok(());
        }
        let desc = *frame.desc();
        let source = (desc.Width, desc.Height);
        if self.pipeline.as_ref().is_none_or(|p| p.0.source != source) {
            // First frame, or the monitor changed size: build everything anew.
            self.pipeline = None;
            let target = fit_size(source, (config.max_width, config.max_height));
            let device = frame.device();
            let context = frame.device_context();
            let protection = ContextProtection::enable(context)?;
            let converter = Converter::new(device, context, source, target, config.fps)?;
            let encoder = H264Encoder::new(device, target, config.fps, config.bitrate_kbps)?;
            self.pipeline = Some(Confined(Pipeline {
                source,
                converter,
                encoder,
                _protection: protection,
            }));
        }
        let Some(Confined(pipeline)) = self.pipeline.as_mut() else {
            return Ok(());
        };
        if self.flags.keyframe.swap(false, Ordering::AcqRel) {
            pipeline.encoder.request_keyframe();
        }
        // A rebuilt encoder starts at the quality's bitrate; the cap follows.
        let cap = self.flags.cap_kbps.load(Ordering::Relaxed);
        pipeline.encoder.set_bitrate(match cap {
            0 => config.bitrate_kbps,
            cap => cap.min(config.bitrate_kbps),
        });
        let time = i64::try_from(self.started.elapsed().as_nanos() / 100).unwrap_or(i64::MAX);
        let nv12 = pipeline.converter.convert(frame.as_raw_texture())?;
        let units = pipeline.encoder.encode(nv12, time)?;
        // Pace by capture start, so encoding time does not extend the interval.
        self.last = Some(frame_slot(self.last, now, config.fps));
        for unit in units {
            match self.flags.units.try_send(unit) {
                Ok(()) => {}
                Err(TrySendError::Full(_)) => {
                    // The consumer is behind: skip, and restart on a keyframe.
                    pipeline.encoder.request_keyframe();
                }
                Err(TrySendError::Disconnected(_)) => {
                    self.flags.stop.store(true, Ordering::Release);
                }
            }
        }
        Ok(())
    }
}

impl GraphicsCaptureApiHandler for Handler {
    type Flags = Flags;
    type Error = anyhow::Error;

    fn new(ctx: Context<Self::Flags>) -> Result<Self> {
        Ok(Self {
            flags: ctx.flags,
            pipeline: None,
            _runtime: MfRuntime::start()?,
            started: Instant::now(),
            last: None,
        })
    }

    fn on_frame_arrived(
        &mut self,
        frame: &mut Frame,
        control: InternalCaptureControl,
    ) -> Result<()> {
        if self.flags.stop.load(Ordering::Acquire) {
            control.stop();
            return Ok(());
        }
        if let Err(error) = self.frame(frame) {
            let mut failure = self.flags.failure.lock().unwrap_or_else(|e| e.into_inner());
            *failure = Some(format!("{error:#}"));
            control.stop();
        }
        Ok(())
    }
}

fn frame_due(last: Option<Instant>, now: Instant, fps: u32) -> bool {
    last.is_none_or(|at| now.duration_since(at) >= Duration::from_secs(1) / fps)
}

/// The time the frame taken at `now` counts for: its place on a steady grid,
/// so a frame that came a little late does not make the next one miss its turn
/// (30 fps came out as 24 on a 60 Hz screen). After a pause the grid restarts.
fn frame_slot(last: Option<Instant>, now: Instant, fps: u32) -> Instant {
    let interval = Duration::from_secs(1) / fps;
    match last {
        // At most one interval behind, so a short pause is not made up later.
        Some(at) if now.duration_since(at) < interval * 4 => now
            .checked_sub(interval)
            .map_or(now, |floor| (at + interval).max(floor)),
        _ => now,
    }
}

fn border_settings(show: bool, can_hide: bool) -> DrawBorderSettings {
    if !show && can_hide {
        DrawBorderSettings::WithoutBorder
    } else {
        DrawBorderSettings::Default
    }
}

fn launch<T>(item: T, flags: Flags) -> Result<CaptureControl<Handler, anyhow::Error>>
where
    T: TryInto<windows_capture::settings::GraphicsCaptureItemType> + Send + 'static,
{
    // Some Windows versions support capture but cannot change the privacy
    // border. Use the system default on those versions for the selected source.
    let can_hide =
        !flags.config.border && GraphicsCaptureApi::is_border_settings_supported().unwrap_or(false);
    let settings = Settings::new(
        item,
        CursorCaptureSettings::WithCursor,
        border_settings(flags.config.border, can_hide),
        SecondaryWindowSettings::Default,
        MinimumUpdateIntervalSettings::Default,
        DirtyRegionSettings::Default,
        ColorFormat::Bgra8,
        flags,
    );
    Handler::start_free_threaded(settings)
        .map_err(|error| anyhow!("cannot start the capture: {error}"))
}

/// A running capture. Dropping it stops the capture.
pub struct ScreenCapture {
    control: Option<CaptureControl<Handler, anyhow::Error>>,
    config: CaptureConfig,
    next: Arc<Mutex<Option<CaptureConfig>>>,
    units: Receiver<EncodedUnit>,
    keyframe: Arc<AtomicBool>,
    cap_kbps: Arc<AtomicU32>,
    stop: Arc<AtomicBool>,
    failure: Arc<Mutex<Option<String>>>,
}

impl ScreenCapture {
    /// Starts capturing the configured monitor. The picture of the user's
    /// screen stays in this process: it is encoded and handed to `units`.
    pub fn start(config: CaptureConfig) -> Result<Self> {
        config.validate().map_err(|reason| anyhow!(reason))?;
        keep_mta_alive();
        let (sender, units) = sync_channel(QUEUE);
        let keyframe = Arc::new(AtomicBool::new(true));
        let stop = Arc::new(AtomicBool::new(false));
        let cap_kbps = Arc::new(AtomicU32::new(0));
        let failure = Arc::new(Mutex::new(None));
        let next = Arc::new(Mutex::new(None));
        let flags = Flags {
            config,
            next: Arc::clone(&next),
            units: sender,
            keyframe: Arc::clone(&keyframe),
            cap_kbps: Arc::clone(&cap_kbps),
            stop: Arc::clone(&stop),
            failure: Arc::clone(&failure),
        };
        let control = match config.source {
            CaptureSource::Monitor(index) => {
                let monitor = match index {
                    Some(index) => Monitor::from_index(index + 1),
                    None => Monitor::primary(),
                }
                .map_err(|error| anyhow!("cannot open the monitor: {error}"))?;
                launch(monitor, flags)?
            }
            CaptureSource::Window(handle) => {
                let window = Window::from_raw_hwnd(handle as isize as *mut std::ffi::c_void);
                if !window.is_valid() {
                    return Err(anyhow!("that window cannot be captured (closed or hidden)"));
                }
                launch(window, flags)?
            }
        };
        Ok(Self {
            control: Some(control),
            config,
            next,
            units,
            keyframe,
            cap_kbps,
            stop,
            failure,
        })
    }

    /// Encoded units, oldest first. Use `recv_timeout`: a still screen is quiet.
    pub fn units(&self) -> &Receiver<EncodedUnit> {
        &self.units
    }

    /// Switches size, frame rate and bitrate without stopping: the encoder is
    /// rebuilt at the next frame and the stream continues on a keyframe.
    pub fn set_quality(&mut self, quality: crate::config::Quality) {
        self.config = quality.apply(self.config);
        *self.next.lock().unwrap_or_else(|e| e.into_inner()) = Some(self.config);
    }

    /// Limits the bitrate to `kbps` (0 lifts the limit), applied at the next
    /// frame without a restart. The quality's own bitrate stays the ceiling.
    pub fn set_bitrate_cap(&self, kbps: u32) {
        self.cap_kbps.store(kbps, Ordering::Relaxed);
    }

    /// The next unit will be a keyframe (a viewer joined, a packet was lost).
    pub fn request_keyframe(&self) {
        self.keyframe.store(true, Ordering::Release);
    }

    /// Why the capture ended on its own, if it did.
    pub fn error(&self) -> Option<String> {
        self.failure
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn is_running(&self) -> bool {
        self.control.as_ref().is_some_and(|c| !c.is_finished())
    }

    /// Stops the capture and waits for its thread.
    pub fn stop(mut self) -> Result<()> {
        self.shutdown()
    }

    fn shutdown(&mut self) -> Result<()> {
        self.stop.store(true, Ordering::Release);
        if let Some(control) = self.control.take() {
            control
                .stop()
                .map_err(|error| anyhow!("capture did not stop cleanly: {error}"))
                .context("stopping the screen capture")?;
        }
        Ok(())
    }
}

impl Drop for ScreenCapture {
    fn drop(&mut self) {
        let _ = self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_uses_the_system_border_when_it_cannot_be_hidden() {
        assert!(matches!(
            border_settings(false, false),
            DrawBorderSettings::Default
        ));
        assert!(matches!(
            border_settings(false, true),
            DrawBorderSettings::WithoutBorder
        ));
        assert!(matches!(
            border_settings(true, true),
            DrawBorderSettings::Default
        ));
    }

    #[test]
    fn capture_accepts_the_next_frame_at_the_target_cadence() {
        let captured_at = Instant::now();
        let interval = Duration::from_secs(1) / 60;
        assert!(!frame_due(
            Some(captured_at),
            captured_at + interval / 2,
            60
        ));
        assert!(frame_due(Some(captured_at), captured_at + interval, 60));
    }

    #[test]
    fn a_short_pause_is_not_made_up_with_a_burst() {
        let start = Instant::now();
        // 144 Hz screen, 30 fps share: nothing changes for 120 ms.
        let frame = |ms: u64| start + Duration::from_millis(ms);
        let (mut last, mut taken) = (Some(start), 0);
        for ms in (120..=150).step_by(7) {
            if frame_due(last, frame(ms), 30) {
                last = Some(frame_slot(last, frame(ms), 30));
                taken += 1;
            }
        }
        assert!(taken <= 2, "{taken} frames in 30 ms");
    }

    /// A 60 Hz screen delivers frames a little early or late. The rate must
    /// still be the one asked for, not lose a frame to every early arrival.
    #[test]
    fn jittered_screen_frames_keep_the_target_rate() {
        let start = Instant::now();
        for (fps, wanted) in [(30u32, 295..=305), (60, 590..=601)] {
            let (mut last, mut taken) = (None, 0);
            for n in 0..600u64 {
                let jitter = [0, 900, 300, 1200, 100][n as usize % 5];
                let now = start + Duration::from_micros(n * 1_000_000 / 60 + jitter);
                if frame_due(last, now, fps) {
                    last = Some(frame_slot(last, now, fps));
                    taken += 1;
                }
            }
            assert!(wanted.contains(&taken), "{taken} frames in 10 s at {fps}");
        }
    }
}
