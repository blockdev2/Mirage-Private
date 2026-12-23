//! Which process tree makes the sound of a shared window.

use windows::core::BOOL;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::UI::WindowsAndMessaging::{EnumChildWindows, GetWindowThreadProcessId};

struct Process {
    pid: u32,
    parent: u32,
    exe: String,
}

/// The process whose tree plays the window's sound, or `None` when capturing
/// that tree would take in other programs or this one: the caller must then
/// share no sound, never the whole computer's.
pub fn window_sound_process(window: i64) -> Option<u32> {
    let window = HWND(window as isize as *mut _);
    let processes = processes();
    let mut pid = window_pid(window);
    // Store apps live in a frame that belongs to another process.
    if exe_of(&processes, pid).is_some_and(|exe| exe == "applicationframehost.exe") {
        pid = framed_app(window, pid)?;
    }
    sound_root(&processes, pid, std::process::id())
}

fn sound_root(processes: &[Process], pid: u32, own: u32) -> Option<u32> {
    let exe = exe_of(processes, pid)?;
    // Everything started from the desktop is a child of the Explorer.
    if exe == "explorer.exe" {
        return None;
    }
    let parent = |pid| processes.iter().find(|p| p.pid == pid).map(|p| p.parent);
    // Browsers and similar programs play from a sibling of the window's
    // process: start at the first process of the same program.
    let mut root = pid;
    for _ in 0..processes.len() {
        match parent(root) {
            Some(up) if up != root && exe_of(processes, up) == Some(exe) => root = up,
            _ => break,
        }
    }
    // A tree with this program in it plays the voices of the call.
    let mut above = Some(own);
    for _ in 0..=processes.len() {
        match above {
            Some(pid) if pid == root => return None,
            Some(pid) => above = parent(pid),
            None => break,
        }
    }
    Some(root)
}

fn exe_of(processes: &[Process], pid: u32) -> Option<&str> {
    processes
        .iter()
        .find(|p| p.pid == pid)
        .map(|p| p.exe.as_str())
}

fn window_pid(window: HWND) -> u32 {
    let mut pid = 0;
    // SAFETY: `pid` is a valid out parameter; a stale handle leaves it 0.
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    pid
}

/// The app inside an ApplicationFrameHost window.
fn framed_app(frame: HWND, host: u32) -> Option<u32> {
    struct Search {
        host: u32,
        found: Option<u32>,
    }
    unsafe extern "system" fn visit(child: HWND, search: LPARAM) -> BOOL {
        // SAFETY: `search` is the `Search` below, alive during the enumeration.
        let search = unsafe { &mut *(search.0 as *mut Search) };
        let pid = window_pid(child);
        if pid != 0 && pid != search.host {
            search.found = Some(pid);
        }
        BOOL::from(search.found.is_none())
    }
    let mut search = Search { host, found: None };
    // SAFETY: the callback only runs during this call, while `search` lives.
    let _ = unsafe {
        EnumChildWindows(
            Some(frame),
            Some(visit),
            LPARAM(std::ptr::addr_of_mut!(search) as isize),
        )
    };
    search.found
}

fn processes() -> Vec<Process> {
    let mut list = Vec::new();
    // SAFETY: the snapshot handle is closed below; `entry` has its size set.
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return list;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            let end = entry.szExeFile.iter().position(|&c| c == 0);
            let name = &entry.szExeFile[..end.unwrap_or(entry.szExeFile.len())];
            list.push(Process {
                pid: entry.th32ProcessID,
                parent: entry.th32ParentProcessID,
                exe: String::from_utf16_lossy(name).to_lowercase(),
            });
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> Vec<Process> {
        [
            (10, 1, "explorer.exe"),
            (20, 10, "browser.exe"),
            (21, 20, "browser.exe"),
            (22, 20, "browser.exe"),
            (30, 10, "game.exe"),
            (40, 10, "terminal.exe"),
            (41, 40, "mirage.exe"),
        ]
        .into_iter()
        .map(|(pid, parent, exe)| Process {
            pid,
            parent,
            exe: exe.into(),
        })
        .collect()
    }

    #[test]
    fn a_window_maps_to_its_own_program_only() {
        let table = table();
        assert_eq!(sound_root(&table, 30, 41), Some(30));
        // A browser window: the tree that also has the process that plays.
        assert_eq!(sound_root(&table, 21, 41), Some(20));
    }

    #[test]
    fn a_tree_with_other_programs_or_this_one_is_refused() {
        let table = table();
        assert_eq!(sound_root(&table, 10, 41), None, "the Explorer");
        assert_eq!(sound_root(&table, 41, 41), None, "our own window");
        assert_eq!(sound_root(&table, 40, 41), None, "what started us");
        assert_eq!(sound_root(&table, 99, 41), None, "a closed window");
    }
}
