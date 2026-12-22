//! Capture without the yellow border, for Windows versions that cannot hide
//! it on a Windows Graphics Capture session (everything before Windows 11).
//!
//! * A monitor is read with DXGI Desktop Duplication: the desktop arrives as a
//!   GPU texture, and the pointer is drawn onto our copy of it.
//! * A window is painted by `PrintWindow` with `PW_RENDERFULLCONTENT`, the way
//!   Chrome captures windows on these systems. It works for a covered window
//!   and never shows what is on top of it; a game in exclusive fullscreen
//!   comes out black, so those are shared as a screen.
//!
//! Both hand the same BGRA texture to the converter as the other capture.

use crate::config::CaptureSource;
use anyhow::{anyhow, bail, ensure, Context, Result};
use std::time::Duration;
use windows::core::Interface;
use windows::Win32::Foundation::{HMODULE, HWND, POINT, RECT};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetObjectW, SelectObject, BITMAP,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ, HMONITOR,
};
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::UI::WindowsAndMessaging::{
    DrawIconEx, GetAncestor, GetCursorInfo, GetIconInfo, GetWindowRect, IsHungAppWindow, IsIconic,
    IsWindow, WindowFromPoint, CURSORINFO, CURSOR_SHOWING, DI_NORMAL, GA_ROOT, HICON, ICONINFO,
};
use windows_capture::monitor::Monitor;

/// `PW_RENDERFULLCONTENT`: also draws GPU-composed content (browsers, games).
const PW_RENDERFULLCONTENT: u32 = 2;
/// How long a still screen is waited on before looking at the pointer again.
const FRAME_WAIT_MS: u32 = 8;

/// A source of BGRA pictures on its own D3D11 device.
pub(crate) trait Grab {
    fn device(&self) -> &ID3D11Device;
    fn context(&self) -> &ID3D11DeviceContext;
    /// The picture and its size, or `None` when nothing changed. `force` asks
    /// for the current picture even so (a keyframe is wanted). An error ends
    /// the capture.
    fn grab(&mut self, force: bool) -> Result<Option<(ID3D11Texture2D, (u32, u32))>>;
}

/// Opens `source` on the calling thread, which must then do all the grabbing.
pub(crate) fn open(source: CaptureSource) -> Result<Box<dyn Grab>> {
    match source {
        CaptureSource::Monitor(index) => Ok(Box::new(Screen::open(index)?)),
        CaptureSource::Window(handle) => Ok(Box::new(Painted::open(handle)?)),
    }
}

fn create_device(adapter: Option<&IDXGIAdapter>) -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let (mut device, mut context) = (None, None);
    let driver = match adapter {
        Some(_) => D3D_DRIVER_TYPE_UNKNOWN,
        None => D3D_DRIVER_TYPE_HARDWARE,
    };
    // SAFETY: both out-pointers are live for the call.
    unsafe {
        D3D11CreateDevice(
            adapter,
            driver,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )
    }
    .context("create the Direct3D device")?;
    Ok((
        device.context("missing Direct3D device")?,
        context.context("missing Direct3D context")?,
    ))
}

fn bgra_texture(
    device: &ID3D11Device,
    (width, height): (u32, u32),
    bind: u32,
    misc: u32,
) -> Result<ID3D11Texture2D> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: bind,
        CPUAccessFlags: 0,
        MiscFlags: misc,
    };
    let mut texture = None;
    // SAFETY: a complete description and a live out-pointer.
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut texture)) }
        .context("create a capture texture")?;
    texture.context("missing capture texture")
}

/// The pointer as it looks now: which shape, and where its top left is in
/// screen coordinates.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Pointer {
    shape: isize,
    at: (i32, i32),
    hot: (i32, i32),
    size: (i32, i32),
}

impl Pointer {
    /// The point the pointer clicks with, in screen coordinates.
    pub(crate) fn tip(self) -> POINT {
        POINT {
            x: self.at.0 + self.hot.0,
            y: self.at.1 + self.hot.1,
        }
    }

    /// Whether it is over `window` and not another window on top of it.
    pub(crate) fn is_over(self, window: HWND, frame: RECT) -> bool {
        let tip = self.tip();
        // SAFETY: plain window queries.
        contains(frame, tip.x, tip.y)
            && unsafe { GetAncestor(WindowFromPoint(tip), GA_ROOT) } == window
    }
}

pub(crate) fn pointer() -> Option<Pointer> {
    let mut info = CURSORINFO {
        cbSize: size_of::<CURSORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: a sized out-struct; the icon bitmaps handed out are freed below.
    unsafe {
        GetCursorInfo(&mut info).ok()?;
        if info.flags != CURSOR_SHOWING || info.hCursor.is_invalid() {
            return None;
        }
        let mut icon = ICONINFO::default();
        GetIconInfo(HICON(info.hCursor.0), &mut icon).ok()?;
        // A black and white pointer has no color bitmap, and its mask holds
        // two pictures, one above the other.
        let (picture, stacked) = if icon.hbmColor.is_invalid() {
            (icon.hbmMask, 2)
        } else {
            (icon.hbmColor, 1)
        };
        let mut shape = BITMAP::default();
        GetObjectW(
            HGDIOBJ(picture.0),
            size_of::<BITMAP>() as i32,
            Some(std::ptr::addr_of_mut!(shape).cast()),
        );
        for bitmap in [icon.hbmMask, icon.hbmColor] {
            if !bitmap.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(bitmap.0));
            }
        }
        let POINT { x, y } = info.ptScreenPos;
        let hot = (icon.xHotspot as i32, icon.yHotspot as i32);
        Some(Pointer {
            shape: info.hCursor.0 as isize,
            at: (x - hot.0, y - hot.1),
            hot,
            size: (shape.bmWidth, shape.bmHeight / stacked),
        })
    }
}

/// Draws the pointer on `dc`, whose top left is at `origin` on the screen and
/// which shows the screen at `scale`.
///
/// # Safety
/// `dc` must be a live device context.
pub(crate) unsafe fn draw_pointer(dc: HDC, pointer: Pointer, origin: (i32, i32), scale: f64) {
    let scaled = |length: i32| (f64::from(length) * scale).round() as i32;
    // SAFETY: a cursor handle that died since it was read only fails the draw.
    let _ = unsafe {
        DrawIconEx(
            dc,
            scaled(pointer.at.0 - origin.0),
            scaled(pointer.at.1 - origin.1),
            HICON(pointer.shape as *mut std::ffi::c_void),
            scaled(pointer.size.0).max(1),
            scaled(pointer.size.1).max(1),
            0,
            None,
            DI_NORMAL,
        )
    };
}

pub(crate) fn contains(rect: RECT, x: i32, y: i32) -> bool {
    x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom
}

/// A monitor through Desktop Duplication.
struct Screen {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    output: IDXGIOutput1,
    /// Absent while Windows holds the desktop back (lock screen, UAC, a mode
    /// change); opened again on a later grab.
    duplication: Option<IDXGIOutputDuplication>,
    area: RECT,
    /// The desktop without the pointer, kept because the pointer moves alone.
    clean: ID3D11Texture2D,
    /// `clean` with the pointer on it: what is sent.
    composed: ID3D11Texture2D,
    size: (u32, u32),
    pointer: Option<Pointer>,
    seen: bool,
}

fn find_output(monitor: HMONITOR) -> Result<(IDXGIAdapter1, IDXGIOutput1, RECT)> {
    // SAFETY: plain enumeration; each index past the end ends its loop.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().context("create the DXGI factory")?;
        for adapter in (0..).map_while(|i| factory.EnumAdapters1(i).ok()) {
            for output in (0..).map_while(|i| adapter.EnumOutputs(i).ok()) {
                let desc = output.GetDesc()?;
                if desc.Monitor == monitor {
                    return Ok((adapter, output.cast()?, desc.DesktopCoordinates));
                }
            }
        }
    }
    bail!("that monitor was not found")
}

impl Screen {
    fn open(index: Option<usize>) -> Result<Self> {
        let monitor = match index {
            Some(index) => Monitor::from_index(index + 1),
            None => Monitor::primary(),
        }
        .map_err(|error| anyhow!("cannot open the monitor: {error}"))?;
        let (adapter, output, area) = find_output(HMONITOR(monitor.as_raw_hmonitor()))?;
        let (device, context) = create_device(Some(&adapter.cast()?))?;
        // SAFETY: the device was made on the output's adapter.
        let duplication = unsafe { output.DuplicateOutput(&device) }
            .context("this screen cannot be duplicated")?;
        // SAFETY: a live duplication.
        let desc = unsafe { duplication.GetDesc() };
        // The picture of a rotated screen arrives unrotated; the other
        // capture handles that, so leave such screens to it.
        ensure!(
            desc.Rotation == DXGI_MODE_ROTATION_IDENTITY
                || desc.Rotation == DXGI_MODE_ROTATION_UNSPECIFIED,
            "rotated screen"
        );
        let size = (desc.ModeDesc.Width, desc.ModeDesc.Height);
        let shader = D3D11_BIND_SHADER_RESOURCE.0 as u32;
        let target = shader | D3D11_BIND_RENDER_TARGET.0 as u32;
        Ok(Self {
            clean: bgra_texture(&device, size, shader, 0)?,
            composed: bgra_texture(
                &device,
                size,
                target,
                D3D11_RESOURCE_MISC_GDI_COMPATIBLE.0 as u32,
            )?,
            device,
            context,
            output,
            duplication: Some(duplication),
            area,
            size,
            pointer: None,
            seen: false,
        })
    }

    /// Copies a new desktop picture into `clean`, if there is one.
    fn refresh(&mut self) -> Result<bool> {
        let Some(duplication) = &self.duplication else {
            // SAFETY: same device and output as before.
            match unsafe { self.output.DuplicateOutput(&self.device) } {
                Ok(duplication) => self.duplication = Some(duplication),
                Err(_) => std::thread::sleep(Duration::from_millis(250)),
            }
            return Ok(false);
        };
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource = None;
        // SAFETY: a frame that was acquired is released before returning.
        match unsafe { duplication.AcquireNextFrame(FRAME_WAIT_MS, &mut info, &mut resource) } {
            Ok(()) => {}
            Err(error) if error.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(false),
            Err(error) if error.code() == DXGI_ERROR_ACCESS_LOST => {
                self.duplication = None;
                return Ok(false);
            }
            Err(error) => return Err(anyhow!(error).context("reading the screen")),
        }
        let new = info.LastPresentTime != 0 || !self.seen;
        let copied = (|| -> Result<bool> {
            let Some(resource) = resource.filter(|_| new) else {
                return Ok(false);
            };
            let texture: ID3D11Texture2D = resource.cast()?;
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            // SAFETY: a live texture of this device; the copy needs equal sizes.
            unsafe { texture.GetDesc(&mut desc) };
            ensure!(
                (desc.Width, desc.Height) == self.size && desc.Format == DXGI_FORMAT_B8G8R8A8_UNORM,
                "the screen changed its size or format"
            );
            // SAFETY: as above.
            unsafe { self.context.CopyResource(&self.clean, &texture) };
            Ok(true)
        })();
        // SAFETY: pairs the successful acquire above.
        let _ = unsafe { duplication.ReleaseFrame() };
        match copied {
            Ok(copied) => {
                self.seen |= copied;
                Ok(copied)
            }
            // A new mode: open again at the new size.
            Err(_) => {
                *self = Self::reopen(&self.output)?;
                Ok(false)
            }
        }
    }

    /// The same output again, after its mode changed.
    fn reopen(output: &IDXGIOutput1) -> Result<Self> {
        // SAFETY: a live output.
        let desc = unsafe { output.GetDesc() }?;
        let monitor = Monitor::enumerate()
            .map_err(|error| anyhow!("cannot list monitors: {error}"))?
            .iter()
            .position(|m| HMONITOR(m.as_raw_hmonitor()) == desc.Monitor)
            .context("that monitor was removed")?;
        Self::open(Some(monitor))
    }
}

impl Grab for Screen {
    fn device(&self) -> &ID3D11Device {
        &self.device
    }

    fn context(&self) -> &ID3D11DeviceContext {
        &self.context
    }

    fn grab(&mut self, force: bool) -> Result<Option<(ID3D11Texture2D, (u32, u32))>> {
        let changed = self.refresh()?;
        if !self.seen {
            return Ok(None);
        }
        let now = pointer().filter(|p| contains(self.area, p.tip().x, p.tip().y));
        if !changed && !force && now == self.pointer {
            return Ok(None);
        }
        self.pointer = now;
        // SAFETY: both textures are ours and alike; the DC is released at once.
        unsafe {
            self.context.CopyResource(&self.composed, &self.clean);
            if let Some(pointer) = now {
                let surface: IDXGISurface1 = self.composed.cast()?;
                let dc = surface.GetDC(false).context("draw the pointer")?;
                draw_pointer(dc, pointer, (self.area.left, self.area.top), 1.0);
                surface.ReleaseDC(None)?;
            }
        }
        Ok(Some((self.composed.clone(), self.size)))
    }
}

/// A memory bitmap a window paints itself into.
struct Canvas {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    bits: *mut std::ffi::c_void,
    size: (i32, i32),
}

impl Canvas {
    fn new(size: (i32, i32)) -> Result<Self> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size.0,
                // Top row first, as the texture wants it.
                biHeight: -size.1,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: the DC and bitmap made here are freed by `Drop`.
        unsafe {
            let dc = CreateCompatibleDC(None);
            ensure!(!dc.is_invalid(), "no drawing context");
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0);
            let Ok(bitmap) = bitmap else {
                let _ = DeleteDC(dc);
                bail!("no memory for the window picture");
            };
            let old = SelectObject(dc, HGDIOBJ(bitmap.0));
            Ok(Self {
                dc,
                bitmap,
                old,
                bits,
                size,
            })
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: made in `new`, freed once.
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(HGDIOBJ(self.bitmap.0));
            let _ = DeleteDC(self.dc);
        }
    }
}

/// The part of a window that is drawn: `GetWindowRect` includes invisible
/// resize borders, which would be black edges. Returns the offset into the
/// whole window and the size.
fn visible_part(window: RECT, frame: RECT) -> Option<((i32, i32), (i32, i32))> {
    let left = frame.left.max(window.left);
    let top = frame.top.max(window.top);
    let width = frame.right.min(window.right) - left;
    let height = frame.bottom.min(window.bottom) - top;
    (width > 1 && height > 1).then_some(((left - window.left, top - window.top), (width, height)))
}

/// A window painted by `PrintWindow`.
struct Painted {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    hwnd: HWND,
    canvas: Option<Canvas>,
    texture: Option<(ID3D11Texture2D, (u32, u32))>,
}

impl Painted {
    fn open(handle: i64) -> Result<Self> {
        let hwnd = HWND(handle as isize as *mut std::ffi::c_void);
        // SAFETY: plain query; a bad handle answers false.
        ensure!(
            unsafe { IsWindow(Some(hwnd)) }.as_bool(),
            "that window cannot be captured (closed or hidden)"
        );
        let (device, context) = create_device(None)?;
        Ok(Self {
            device,
            context,
            hwnd,
            canvas: None,
            texture: None,
        })
    }
}

impl Grab for Painted {
    fn device(&self) -> &ID3D11Device {
        &self.device
    }

    fn context(&self) -> &ID3D11DeviceContext {
        &self.context
    }

    fn grab(&mut self, _force: bool) -> Result<Option<(ID3D11Texture2D, (u32, u32))>> {
        let hwnd = self.hwnd;
        let mut window = RECT::default();
        // SAFETY: queries on a window handle; a dead one fails them.
        unsafe {
            ensure!(IsWindow(Some(hwnd)).as_bool(), "the window was closed");
            // Nothing to see while minimized; a hung window would block us.
            if IsIconic(hwnd).as_bool() || IsHungAppWindow(hwnd).as_bool() {
                std::thread::sleep(Duration::from_millis(100));
                return Ok(None);
            }
            GetWindowRect(hwnd, &mut window).context("read the window size")?;
        }
        let mut frame = window;
        // SAFETY: `frame` is a RECT and its size is passed.
        let _ = unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                std::ptr::addr_of_mut!(frame).cast(),
                size_of::<RECT>() as u32,
            )
        };
        let Some((offset, shown)) = visible_part(window, frame) else {
            return Ok(None);
        };
        let whole = (window.right - window.left, window.bottom - window.top);
        if self.canvas.as_ref().is_none_or(|c| c.size != whole) {
            self.canvas = Some(Canvas::new(whole)?);
        }
        let size = (shown.0 as u32, shown.1 as u32);
        if self.texture.as_ref().is_none_or(|t| t.1 != size) {
            let bind = D3D11_BIND_SHADER_RESOURCE.0 as u32;
            self.texture = Some((bgra_texture(&self.device, size, bind, 0)?, size));
        }
        let (Some(canvas), Some((texture, _))) = (&self.canvas, &self.texture) else {
            return Ok(None);
        };
        // SAFETY: the canvas is as large as the window, and the rows read from
        // it (offset + shown) lie inside it.
        unsafe {
            if !PrintWindow(hwnd, canvas.dc, PRINT_WINDOW_FLAGS(PW_RENDERFULLCONTENT)).as_bool() {
                return Ok(None);
            }
            // The pointer, only while it is over this window and not another
            // one on top of it.
            if let Some(pointer) = pointer().filter(|p| p.is_over(hwnd, frame)) {
                draw_pointer(canvas.dc, pointer, (window.left, window.top), 1.0);
            }
            let pitch = whole.0 as usize * 4;
            let start = offset.1 as usize * pitch + offset.0 as usize * 4;
            self.context.UpdateSubresource(
                texture,
                0,
                None,
                canvas.bits.cast::<u8>().add(start).cast(),
                pitch as u32,
                0,
            );
        }
        Ok(Some((texture.clone(), size)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn the_invisible_resize_borders_are_cut_off() {
        let window = rect(93, 100, 907, 707);
        let frame = rect(100, 100, 900, 700);
        assert_eq!(visible_part(window, frame), Some(((7, 0), (800, 600))));
        // Never read outside the window's own picture.
        assert_eq!(
            visible_part(rect(0, 0, 100, 100), rect(-5, -5, 200, 200)),
            Some(((0, 0), (100, 100)))
        );
        assert_eq!(visible_part(window, rect(0, 0, 0, 0)), None);
    }

    /// Needs a desktop session: the screen is read into memory, nothing kept.
    #[test]
    #[ignore = "needs an interactive desktop"]
    fn the_primary_screen_and_a_window_give_pictures() {
        let mut screen = open(CaptureSource::Monitor(None)).expect("duplication");
        let mut picture = None;
        for _ in 0..100 {
            picture = screen.grab(true).expect("grab");
            if picture.is_some() {
                break;
            }
        }
        let (_, size) = picture.expect("a screen picture");
        assert!(size.0 >= 640 && size.1 >= 480);

        let target = crate::list_windows()
            .into_iter()
            .max_by_key(|w| u64::from(w.width) * u64::from(w.height))
            .expect("a window");
        let mut window = open(CaptureSource::Window(target.id)).expect("window");
        let (_, size) = window.grab(true).expect("grab").expect("a window picture");
        assert!(size.0 > 100 && size.1 > 100);
    }
}
