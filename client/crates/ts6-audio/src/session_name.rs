//! The name the Windows volume mixer (and replacements such as EarTrumpet)
//! shows for our sound.
//!
//! cpal opens its streams in the process's default session and never names it,
//! so the mixer has only what it can read from the executable. Sessions appear
//! with the stream and again on every device Windows moves us to, so this is
//! called while playback runs, not once.

use windows::core::{Interface, HSTRING};
use windows::Win32::Foundation::S_OK;
use windows::Win32::Media::Audio::{
    eRender, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator, MMDeviceEnumerator,
    DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED,
};

/// Shown in the mixer.
const NAME: &str = "Mirage";

/// Names this process's playback sessions on every active output. Only
/// sessions that already exist are touched; none is created. Failures are
/// ignored: a nameless entry is not worth disturbing playback for.
pub(crate) fn name_own_sessions() {
    if let Err(error) = name_sessions() {
        tracing::debug!(%error, "could not name the audio session");
    }
}

fn name_sessions() -> windows::core::Result<()> {
    let icon = std::env::current_exe()
        .ok()
        .map(|exe| format!("{},0", exe.display()));
    // SAFETY: plain COM calls on interfaces this function creates and drops; the
    // strings outlive the calls that borrow them.
    unsafe {
        // Already initialized on the playback thread; a second call is harmless.
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let outputs = devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        for output in 0..outputs.GetCount()? {
            let manager: IAudioSessionManager2 =
                outputs.Item(output)?.Activate(CLSCTX_ALL, None)?;
            let sessions = manager.GetSessionEnumerator()?;
            for index in 0..sessions.GetCount()? {
                let session: IAudioSessionControl2 = sessions.GetSession(index)?.cast()?;
                if session.GetProcessId().ok() != Some(std::process::id())
                    || session.IsSystemSoundsSession() == S_OK
                {
                    continue;
                }
                session.SetDisplayName(&HSTRING::from(NAME), std::ptr::null())?;
                if let Some(icon) = &icon {
                    session.SetIconPath(&HSTRING::from(icon.as_str()), std::ptr::null())?;
                }
            }
        }
    }
    Ok(())
}
