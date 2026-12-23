//! Windows screen capture and GPU H.264 encoding for TeamSpeak 6 streams.
//!
//! Captured frames are scaled and converted on the GPU and encoded by a
//! hardware Media Foundation transform into Annex-B access units. Windows 11
//! captures with Windows Graphics Capture; older versions, which would draw a
//! yellow border around it, use `desktop` instead. The units are the input of a
//! `ts6-stream` publisher. Only hardware encoders are used.
//!
//! The pure helpers (`config`, `nal`) build everywhere; the GPU parts exist
//! on Windows only.

pub mod config;
pub mod nal;

#[cfg(windows)]
mod capture;
#[cfg(windows)]
mod convert;
#[cfg(windows)]
mod desktop;
#[cfg(windows)]
mod encoder;
#[cfg(windows)]
mod monitors;
#[cfg(windows)]
mod thumbnail;
#[cfg(windows)]
mod window_sound;
#[cfg(windows)]
mod windows_list;

pub use config::{fit_size, CaptureConfig, CaptureSource, EncodedUnit, Quality};

#[cfg(windows)]
pub use capture::ScreenCapture;
#[cfg(windows)]
pub use monitors::{list_monitors, MonitorInfo};
#[cfg(windows)]
pub use thumbnail::{thumbnail, Thumbnail};
#[cfg(windows)]
pub use window_sound::window_sound_process;
#[cfg(windows)]
pub use windows_list::{list_windows, WindowInfo};
