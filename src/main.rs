#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod desktop;
mod session;
mod settings;
mod shields;
mod smoke;
mod ui;

use std::ptr::null_mut;
use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError},
    System::Threading::CreateMutexW,
    UI::WindowsAndMessaging::*,
};
use windows_sys::core::w;

fn main() {
    let test = std::env::args().any(|a| a == "--smoke-test");
    let mutex = unsafe {
        let handle = CreateMutexW(
            null_mut(),
            0,
            if test {
                w!("Local\\MicaFocus.Smoke")
            } else {
                w!("Local\\MicaFocus.Desktop")
            },
        );
        if handle.is_null() || GetLastError() == ERROR_ALREADY_EXISTS {
            if test {
                std::process::exit(2);
            }
            let hwnd = FindWindowW(null_mut(), w!("MicaFocus"));
            if !hwnd.is_null() {
                ShowWindowAsync(hwnd, SW_RESTORE);
                SetForegroundWindow(hwnd);
            }
            return;
        }
        handle
    };
    let result = app::run(test);
    unsafe {
        CloseHandle(mutex);
    }
    if let Err(e) = result {
        let message =
            format!("MicaFocus 启动失败。\n请确认已完整解压，或安装 Windows App Runtime。\n{e:?}");
        eprintln!("{message}");
        if !test {
            let message = windows_core::HSTRING::from(message);
            unsafe {
                MessageBoxW(
                    null_mut(),
                    message.as_ptr(),
                    w!("MicaFocus"),
                    MB_OK | MB_ICONERROR,
                );
            }
        }
        std::process::exit(1);
    }
}
