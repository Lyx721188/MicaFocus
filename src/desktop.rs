//! Window discovery is deliberately read-only. Never disable, inject into, or close foreign windows.
use crate::session::exe_name;
use std::{cell::Cell, collections::BTreeMap, mem::size_of, ptr::null_mut};
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::Threading::*,
        UI::{
            Accessibility::*, Controls::Dialogs::*, HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*,
        },
    },
    core::w,
};

const REFRESH: u32 = WM_APP + 103;
const STOP_KEY: i32 = 0x4D46;
thread_local! { static MAIN: Cell<HWND> = const { Cell::new(null_mut()) }; }

pub fn show_main() {
    MAIN.with(|main| unsafe {
        let window = main.get();
        if !window.is_null() {
            if IsIconic(window) != 0 {
                ShowWindow(window, SW_RESTORE);
            }
            SetForegroundWindow(window);
        }
    });
}

pub fn browse(owner: HWND) -> Option<String> {
    let mut buffer = [0u16; 32768];
    let mut selection = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrTitle: w!("添加到白名单"),
        lpstrFilter: w!("应用程序 (*.exe)\0*.exe\0\0"),
        lpstrFile: buffer.as_mut_ptr(),
        nMaxFile: buffer.len() as u32,
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER,
        ..Default::default()
    };
    if unsafe { GetOpenFileNameW(&mut selection) } == 0 {
        return None;
    }
    exe_name(&String::from_utf16_lossy(
        &buffer[..buffer.iter().position(|&c| c == 0)?],
    ))
}

fn dpi(hwnd: HWND, pixels: i32) -> i32 {
    (unsafe { GetDpiForWindow(hwnd) }.max(96) as i32 * pixels + 48) / 96
}

pub fn setup(hwnd: HWND) -> windows_core::Result<()> {
    MAIN.with(|m| m.set(hwnd));
    unsafe {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info);
        let area = info.rcWork;
        let width = (area.right - area.left).min(dpi(hwnd, 968));
        let height = (area.bottom - area.top).min(dpi(hwnd, 720));
        let instance = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(null_mut());
        let icon = LoadIconW(instance, std::ptr::without_provenance(1));
        if !icon.is_null() {
            SendMessageW(hwnd, WM_SETICON, ICON_BIG as usize, icon as isize);
            SendMessageW(hwnd, WM_SETICON, ICON_SMALL as usize, icon as isize);
        }
        SetWindowPos(
            hwnd,
            null_mut(),
            (area.right + area.left - width) / 2,
            (area.top + area.bottom - height) / 2,
            width,
            height,
            SWP_NOACTIVATE | SWP_NOZORDER,
        );
        if SetWindowSubclass(hwnd, Some(main_proc), 1, 0) == 0 {
            return Err(windows_core::Error::from_thread());
        }
    }
    Ok(())
}

unsafe extern "system" fn main_proc(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        match msg {
            WM_HOTKEY if w == STOP_KEY as usize => {
                crate::ui::stop();
                return 0;
            }
            REFRESH => {
                crate::ui::refresh();
                return 0;
            }
            WM_GETMINMAXINFO => {
                let result = DefSubclassProc(hwnd, msg, w, l);
                let info = &mut *(l as *mut MINMAXINFO);
                info.ptMinTrackSize = POINT {
                    x: dpi(hwnd, 858),
                    y: dpi(hwnd, 480),
                };
                return result;
            }
            WM_NCDESTROY => {
                MAIN.with(|m| m.set(null_mut()));
                RemoveWindowSubclass(hwnd, Some(main_proc), 1);
            }
            _ => {}
        }
        DefSubclassProc(hwnd, msg, w, l)
    }
}

// OUTOFCONTEXT callbacks are delivered to the registering UI thread.
// Post a message so the hook never calls XAML or manipulates z-order reentrantly.
unsafe extern "system" fn foreground(
    _: HWINEVENTHOOK,
    _: u32,
    _: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    MAIN.with(|main| unsafe {
        PostMessageW(main.get(), REFRESH, 0, 0);
    });
}

pub struct Watch {
    hwnd: HWND,
    hook: HWINEVENTHOOK,
    pub hotkey: Option<&'static str>,
}

impl Watch {
    pub fn start(hwnd: HWND) -> Self {
        unsafe {
            let hotkey = [
                (
                    MOD_CONTROL | MOD_ALT,
                    "按 Ctrl + Alt + Q 可立即结束本次专注，也可以关闭 MicaFocus。",
                ),
                (
                    MOD_CONTROL | MOD_ALT | MOD_SHIFT,
                    "按 Ctrl + Alt + Shift + Q 可立即结束本次专注，也可以关闭 MicaFocus。",
                ),
            ]
            .into_iter()
            .find_map(|(mods, label)| {
                (RegisterHotKey(hwnd, STOP_KEY, mods | MOD_NOREPEAT, 'Q' as u32) != 0)
                    .then_some(label)
            });
            let hook = SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                null_mut(),
                Some(foreground),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            );
            Self { hwnd, hook, hotkey }
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        unsafe {
            if !self.hook.is_null() {
                UnhookWinEvent(self.hook);
            }
            if self.hotkey.is_some() {
                UnregisterHotKey(self.hwnd, STOP_KEY);
            }
        }
    }
}

#[derive(Clone)]
pub struct Target {
    pub hwnd: HWND,
    pub pid: u32,
    pub name: String,
    pub rect: RECT,
    pub minimized: bool,
}

fn process(hwnd: HWND) -> u32 {
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid);
    }
    pid
}

fn class_name(hwnd: HWND) -> String {
    let mut name = [0u16; 256];
    let len = unsafe { GetClassNameW(hwnd, name.as_mut_ptr(), name.len() as i32) };
    String::from_utf16_lossy(&name[..len as usize])
}

fn executable(pid: u32) -> Option<String> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let mut path = [0u16; 4096];
        let mut size = path.len() as u32;
        let ok = QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut size);
        CloseHandle(process);
        if ok == 0 {
            return None;
        }
        exe_name(&String::from_utf16_lossy(&path[..size as usize]))
    }
}

fn shell_or_recovery(name: &str, class: &str) -> bool {
    matches!(
        class,
        "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "Progman"
            | "WorkerW"
            | "TaskSwitcherWnd"
            | "MultitaskingViewFrame"
            | "XamlExplorerHostIslandWindow"
            | "NotifyIconOverflowWindow"
            | "TopLevelWindowForOverflowXamlIsland"
            | "#32768"
            | "tooltips_class32"
            | "Windows.UI.Core.CoreWindow.System"
            | "IME"
            | "MSCTFIME UI"
    ) || matches!(
        name,
        "taskmgr.exe"
            | "startmenuexperiencehost.exe"
            | "shellexperiencehost.exe"
            | "sihost.exe"
            | "searchhost.exe"
            | "searchapp.exe"
            | "textinputhost.exe"
            | "lockapp.exe"
            | "shelldialogs.exe"
            | "shellhost.exe"
            | "logonui.exe"
            | "consent.exe"
            | "credentialuibroker.exe"
            | "osk.exe"
            | "magnify.exe"
            | "narrator.exe"
            | "tabtip.exe"
            | "ctfmon.exe"
    )
}

unsafe extern "system" fn collect(hwnd: HWND, l: LPARAM) -> i32 {
    unsafe { (*(l as *mut Vec<HWND>)).push(hwnd) };
    1
}

fn app_name(hwnd: HWND, pid: u32, names: &mut BTreeMap<u32, Option<String>>) -> Option<String> {
    let name = names
        .entry(pid)
        .or_insert_with(|| executable(pid))
        .clone()?;
    if name == "applicationframehost.exe" {
        let mut children: Vec<HWND> = Vec::new();
        unsafe {
            EnumChildWindows(hwnd, Some(collect), &mut children as *mut _ as isize);
        }
        for child in children {
            let app = process(child);
            if app != pid && class_name(child) == "Windows.UI.Core.CoreWindow" {
                return names.entry(app).or_insert_with(|| executable(app)).clone();
            }
        }
    }
    Some(name)
}

pub fn windows(include_minimized: bool) -> Vec<Target> {
    let mut handles: Vec<HWND> = Vec::new();
    unsafe {
        EnumWindows(Some(collect), &mut handles as *mut _ as isize);
    }
    let mut names = BTreeMap::new();
    handles
        .into_iter()
        .filter_map(|hwnd| unsafe {
            let pid = process(hwnd);
            if pid == 0 || pid == std::process::id() || IsWindowVisible(hwnd) == 0 {
                return None;
            }
            let minimized = IsIconic(hwnd) != 0;
            if minimized && !include_minimized {
                return None;
            }
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            if style & (WS_EX_NOACTIVATE | WS_EX_TRANSPARENT) != 0 {
                return None;
            }
            let mut cloaked = 0u32;
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED as u32,
                (&mut cloaked as *mut u32).cast(),
                4,
            );
            if cloaked != 0 {
                return None;
            }
            let class = class_name(hwnd);
            if style & WS_EX_TOOLWINDOW != 0 && class != "#32770" && GetForegroundWindow() != hwnd {
                return None;
            }
            let name = app_name(hwnd, pid, &mut names)?;
            if shell_or_recovery(&name, &class) {
                return None;
            }
            if name == "explorer.exe"
                && !matches!(class.as_str(), "CabinetWClass" | "ExploreWClass" | "#32770")
            {
                return None;
            }
            let mut rect = RECT::default();
            if DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS as u32,
                (&mut rect as *mut RECT).cast(),
                size_of::<RECT>() as u32,
            ) < 0
            {
                GetWindowRect(hwnd, &mut rect);
            }
            if !minimized && (rect.right - rect.left < 24 || rect.bottom - rect.top < 24) {
                return None;
            }
            Some(Target {
                hwnd,
                pid,
                name,
                rect,
                minimized,
            })
        })
        .collect()
}

impl Target {
    /// Keep the shield adjacent to its target. A global always-on-top sheet would
    /// also cover allowed apps that overlap a blocked one.
    pub fn cover(&self, shield: HWND) -> bool {
        unsafe {
            if process(self.hwnd) != self.pid || IsIconic(self.hwnd) != 0 {
                return false;
            }
            let topmost = |hwnd| GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0;
            let top = topmost(self.hwnd);
            if top != topmost(shield) {
                SetWindowPos(
                    shield,
                    if top { HWND_TOPMOST } else { HWND_NOTOPMOST },
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
            let prev = GetWindow(self.hwnd, GW_HWNDPREV);
            let r = self.rect;
            let mut last = RECT::default();
            GetWindowRect(shield, &mut last);
            let same = r.left == last.left
                && r.right == last.right
                && r.top == last.top
                && r.bottom == last.bottom;
            if !same || prev != shield || IsWindowVisible(shield) == 0 {
                let mut flags = SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW;
                if prev == shield {
                    flags |= SWP_NOZORDER;
                }
                // Inserting after a topmost HWND would promote a normal shield.
                let after = if !top && !prev.is_null() && topmost(prev) {
                    HWND_TOP
                } else {
                    prev
                };
                if SetWindowPos(
                    shield,
                    after,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    flags,
                ) == 0
                {
                    return false;
                }
            }
            if GetForegroundWindow() == self.hwnd {
                // Windows can decline a foreground transfer. Minimize only the
                // actively selected blocked window if it would otherwise keep input.
                if SetForegroundWindow(shield) == 0 && GetForegroundWindow() == self.hwnd {
                    ShowWindowAsync(self.hwnd, SW_MINIMIZE);
                }
            }
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn desktop_and_recovery_remain_accessible() {
        assert!(shell_or_recovery("explorer.exe", "Shell_TrayWnd"));
        assert!(shell_or_recovery("taskmgr.exe", "TaskManagerWindow"));
        assert!(!shell_or_recovery("explorer.exe", "CabinetWClass"));
        assert!(!shell_or_recovery("editor.exe", "#32770"));
    }
}
