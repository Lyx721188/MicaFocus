//! A bounded integration test. Only disposable test windows can be masked.
//! Never enumerate, read settings, register a global hotkey or target other apps here.
use crate::{
    desktop::{self, Target},
    session::Settings,
    shields::Shields,
    ui::find,
};
use naui_winui3::Microsoft::UI::Xaml::{
    Application,
    Controls::{Grid, StackPanel, TextBlock},
};
use std::ptr::null_mut;
use windows_core::{Error, HRESULT, Result};
use windows_sys::{
    Win32::{
        Foundation::{HWND, RECT},
        UI::WindowsAndMessaging::*,
    },
    core::w,
};

pub struct Probe {
    target: Target,
    other: Target,
    _watch: desktop::Watch,
    stage: usize,
    settings: Settings,
    waiting: u8,
}

fn require(value: bool, message: &str) -> Result<()> {
    if value {
        Ok(())
    } else {
        Err(Error::new(HRESULT(0x80004005u32 as i32), message))
    }
}

impl Probe {
    pub fn new(main: HWND) -> Result<Self> {
        let mut r = RECT::default();
        let hwnd = unsafe {
            GetWindowRect(main, &mut r);
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!("MicaFocus test surface"),
                WS_OVERLAPPEDWINDOW,
                r.left + 32,
                r.top + 80,
                660,
                480,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
            )
        };
        require(!hwnd.is_null(), "test window creation")?;
        let other = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!("Second test window"),
                WS_OVERLAPPEDWINDOW,
                r.left + 482,
                r.top + 255,
                500,
                335,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
            )
        };
        require(!other.is_null(), "second test window")?;
        // Wide bars should blend into their surroundings and narrow bars should lose detail.
        for (x, width) in [(40, 130), (260, 44), (390, 8), (430, 8), (470, 8)] {
            unsafe {
                CreateWindowExW(
                    0,
                    w!("STATIC"),
                    w!(""),
                    WS_CHILD | WS_VISIBLE | 4, /* SS_BLACKRECT */
                    x,
                    55,
                    width,
                    230,
                    hwnd,
                    null_mut(),
                    null_mut(),
                    null_mut(),
                );
            }
        }
        let mut rect = RECT::default();
        unsafe {
            GetWindowRect(hwnd, &mut rect);
        }
        Ok(Self {
            target: Target {
                hwnd,
                pid: std::process::id(),
                name: "fixture.exe".to_owned(),
                rect,
                minimized: false,
            },
            other: Target {
                hwnd: other,
                pid: std::process::id(),
                name: "second.exe".into(),
                rect: RECT::default(),
                minimized: false,
            },
            _watch: desktop::Watch::test_moves(),
            stage: 0,
            settings: Settings::default(),
            waiting: 0,
        })
    }

    fn check(target: &Target, masks: &Shields) -> Result<()> {
        require(
            masks.blur_only(target.hwnd)?,
            "expected host blur without overlay controls",
        )?;
        let hwnd = masks.handle_for(target.hwnd).unwrap_or(null_mut());
        require(
            !hwnd.is_null() && unsafe { IsWindowVisible(hwnd) != 0 },
            "missing shield",
        )?;
        let mut r = RECT::default();
        unsafe {
            GetWindowRect(hwnd, &mut r);
        }
        let a = target.rect;
        let mut frame = RECT::default();
        unsafe {
            GetWindowRect(target.hwnd, &mut frame);
        }
        require(
            a.top > frame.top
                && a.left >= frame.left
                && a.right <= frame.right
                && a.bottom <= frame.bottom,
            "mask must exclude title bar and stay inside window",
        )?;
        require(
            (r.left, r.top, r.right, r.bottom) == (a.left, a.top, a.right, a.bottom),
            "shield bounds",
        )?;
        require(
            unsafe { GetWindow(target.hwnd, GW_HWNDPREV) } == hwnd,
            "shield z-order",
        )
    }

    pub fn step(&mut self, masks: &mut Shields, root: &Grid) -> Result<()> {
        let target = self.target.hwnd;
        let layout_ready = root.IsLoaded()?
            && root.ActualWidth()? > 0.
            && find::<Grid>(root, "Caption")?.ActualWidth()? > 140.
            && masks.dimensions(target).is_none_or(|width| width > 0.);
        if !layout_ready {
            self.waiting += 1;
            require(self.waiting <= 6, "WinUI layout never became ready")?;
            return Ok(());
        }
        self.waiting = 0;
        match self.stage {
            0 => {
                require(
                    find::<StackPanel>(root, "Apps")?.Children()?.Size()? == 7,
                    "whitelist rows",
                )?;
                require(
                    find::<TextBlock>(root, "Clock")?.Text()? == "25:00",
                    "timer",
                )?;
                unsafe {
                    ShowWindow(self.other.hwnd, SW_SHOWNOACTIVATE);
                    ShowWindow(target, SW_SHOWNOACTIVATE);
                }
                self.target.rect = desktop::bounds(target).ok_or_else(Error::from_thread)?;
                self.other.rect =
                    desktop::bounds(self.other.hwnd).ok_or_else(Error::from_thread)?;
            }
            1 => {
                require(masks.len() == 2, "each blocked window needs its own shield")?;
                Self::check(&self.target, masks)?;
                Self::check(&self.other, masks)?;
                unsafe {
                    SetWindowPos(
                        target,
                        null_mut(),
                        self.target.rect.left + 105,
                        self.target.rect.top + 49,
                        520,
                        320,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                self.target.rect = desktop::bounds(target).ok_or_else(Error::from_thread)?;
                // Intentionally skip sync: the WinEvent hook alone must follow the move.
                self.stage += 1;
                return Ok(());
            }
            2 => {
                Self::check(&self.target, masks)?;
                Self::check(&self.other, masks)?;
                self.settings.allowed.insert(self.target.name.clone());
            }
            3 => {
                require(
                    masks.len() == 1 && masks.handle_for(target).is_none(),
                    "allowing one window must only remove its shield",
                )?;
                Self::check(&self.other, masks)?;
                self.settings.allowed.clear();
            }
            4 => {
                Self::check(&self.target, masks)?;
                unsafe {
                    ShowWindow(target, SW_SHOWMINNOACTIVE);
                }
                self.target.minimized = unsafe { IsIconic(target) != 0 };
                self.settings.allowed.insert(self.other.name.clone());
            }
            _ => {
                require(masks.len() == 0, "minimized window still covered")?;
                println!(
                    "PASS WinUI, two overlapping windows, content blur, title bars, move/resize hook, z-order, whitelist, minimize"
                );
                return Application::Current()?.Exit();
            }
        }
        masks.sync(&[self.target.clone(), self.other.clone()], &self.settings)?;
        self.stage += 1;
        Ok(())
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.target.hwnd);
            DestroyWindow(self.other.hwnd);
        }
    }
}
