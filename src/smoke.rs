//! A bounded integration test. The only mask target is our own disposable HWND.
//! Never enumerate, read settings, register a global hotkey or target other apps here.
use crate::{desktop::Target, session::Settings, shields::Shields, ui::find};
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
                WS_POPUP,
                r.left + 32,
                r.top + 80,
                560,
                360,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
            )
        };
        require(!hwnd.is_null(), "test window creation")?;
        // None of these high-contrast bars should be visible through Mica.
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
            stage: 0,
            settings: Settings::default(),
            waiting: 0,
        })
    }

    fn check(&self, masks: &Shields) -> Result<()> {
        require(
            masks.mica_only(self.target.hwnd)?,
            "expected Mica without overlay controls",
        )?;
        let hwnd = masks.handle_for(self.target.hwnd).unwrap_or(null_mut());
        require(
            !hwnd.is_null() && unsafe { IsWindowVisible(hwnd) != 0 },
            "missing shield",
        )?;
        let mut r = RECT::default();
        unsafe {
            GetWindowRect(hwnd, &mut r);
        }
        let a = self.target.rect;
        require(
            (r.left, r.top, r.right, r.bottom) == (a.left, a.top, a.right, a.bottom),
            "shield bounds",
        )?;
        require(
            unsafe { GetWindow(self.target.hwnd, GW_HWNDPREV) } == hwnd,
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
                    ShowWindow(target, SW_SHOWNOACTIVATE);
                }
            }
            1 => {
                self.check(masks)?;
                unsafe {
                    SetWindowPos(
                        target,
                        null_mut(),
                        self.target.rect.left + 24,
                        self.target.rect.top + 8,
                        520,
                        320,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                    GetWindowRect(target, &mut self.target.rect);
                }
            }
            2 => {
                self.check(masks)?;
                self.settings.allowed.insert(self.target.name.clone());
            }
            3 => {
                require(masks.len() == 0, "allowing a window must remove the shield")?;
                self.settings.allowed.clear();
            }
            4 => {
                self.check(masks)?;
                self.target.minimized = true;
            }
            _ => {
                require(masks.len() == 0, "minimized window still covered")?;
                println!("PASS WinUI, timer, whitelist, Mica only, z-order, resize, release");
                return Application::Current()?.Exit();
            }
        }
        masks.sync(std::slice::from_ref(&self.target), &self.settings)?;
        self.stage += 1;
        Ok(())
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.target.hwnd);
        }
    }
}
