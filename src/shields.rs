use crate::{
    desktop::{self, Target},
    session::Settings,
};
use naui_winui3::{
    IWindowNative,
    Microsoft::UI::{
        Composition::ICompositionSupportsSystemBackdrop,
        Windowing::{AppWindow, AppWindowClosingEventArgs, OverlappedPresenter},
        Xaml::{Controls::Grid, Markup::XamlReader, Window},
    },
};
use std::collections::HashMap;
use windows::Foundation::TypedEventHandler;
use windows::System::{DispatcherQueue, DispatcherQueueController};
use windows::UI::Composition::{CompositionBackdropBrush, Compositor};
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions,
};
use windows_core::{HSTRING, Interface, Result};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_USE_HOSTBACKDROPBRUSH, DwmSetWindowAttribute};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    UI::{
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

// Don't promote a background shield over an overlapping allowed window.
unsafe extern "system" fn shield_proc(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        if msg == WM_MOUSEACTIVATE {
            return MA_NOACTIVATEANDEAT as isize;
        }
        if msg == WM_NCDESTROY {
            RemoveWindowSubclass(hwnd, Some(shield_proc), 1);
        }
        DefSubclassProc(hwnd, msg, w, l)
    }
}

struct Blur {
    compositor: Compositor,
    _queue: Option<DispatcherQueueController>,
}

impl Blur {
    fn new() -> Result<Self> {
        let queue = if DispatcherQueue::GetForCurrentThread().is_err() {
            Some(unsafe {
                CreateDispatcherQueueController(DispatcherQueueOptions {
                    dwSize: size_of::<DispatcherQueueOptions>() as u32,
                    threadType: DQTYPE_THREAD_CURRENT,
                    apartmentType: DQTAT_COM_STA,
                })?
            })
        } else {
            None
        };
        Ok(Self {
            compositor: Compositor::new()?,
            _queue: queue,
        })
    }
}

struct Shield {
    window: Window,
    hwnd: HWND,
    surface: Grid,
    closing: i64,
    target: Target,
}

impl Shield {
    fn create(blur: &Blur, target: &Target) -> Result<Self> {
        let window = Window::new()?;
        let build = || -> Result<Self> {
            let app = window.AppWindow()?;
            let presenter = app.Presenter()?.cast::<OverlappedPresenter>()?;
            presenter.SetIsResizable(false)?;
            presenter.SetIsMinimizable(false)?;
            presenter.SetIsMaximizable(false)?;
            presenter.SetBorderAndTitleBar(false, false)?;
            app.SetIsShownInSwitchers(false)?;
            let root =
                XamlReader::Load(&HSTRING::from(include_str!("Shield.xaml")))?.cast::<Grid>()?;
            window.SetContent(&root)?;
            let hwnd = unsafe { window.cast::<IWindowNative>()?.WindowHandle()?.0 };
            if unsafe { SetWindowSubclass(hwnd, Some(shield_proc), 1, 0) } == 0 {
                return Err(windows_core::Error::from_thread());
            }
            let enabled = 1i32;
            unsafe {
                windows_core::HRESULT(DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_USE_HOSTBACKDROPBRUSH as u32,
                    (&enabled as *const i32).cast(),
                    4,
                ))
                .ok()?;
            }
            let brush = blur.compositor.CreateHostBackdropBrush()?;
            window
                .cast::<ICompositionSupportsSystemBackdrop>()?
                .SetSystemBackdrop(&brush)?;
            let closing = app.Closing(
                &TypedEventHandler::<AppWindow, AppWindowClosingEventArgs>::new(|_, args| {
                    if let Some(args) = args.as_ref() {
                        args.SetCancel(true)?;
                    }
                    desktop::show_main();
                    Ok(())
                }),
            )?;
            Ok(Self {
                window: window.clone(),
                hwnd,
                surface: root,
                closing,
                target: target.clone(),
            })
        };
        let result = build();
        if result.is_err() {
            let _ = window.Close();
        }
        result
    }
}

impl Drop for Shield {
    fn drop(&mut self) {
        if let Ok(app) = self.window.AppWindow() {
            let _ = app.RemoveClosing(self.closing);
        }
        let _ = self.window.Close();
    }
}

#[derive(Default)]
pub struct Shields {
    masks: HashMap<HWND, Shield>,
    blur: Option<Blur>,
}

impl Shields {
    pub fn clear(&mut self) {
        self.masks.clear();
    }
    pub fn len(&self) -> usize {
        self.masks.len()
    }

    /// Reposition just the corresponding shield during a drag.
    pub fn follow(&mut self, target: HWND) {
        let Some(mask) = self.masks.get_mut(&target) else {
            return;
        };
        if let Some(rect) = desktop::bounds(target) {
            mask.target.rect = rect;
            if mask.target.cover(mask.hwnd) {
                return;
            }
        }
        self.masks.remove(&target);
    }

    pub fn sync(&mut self, targets: &[Target], settings: &Settings) -> Result<()> {
        let blocked = |t: &Target| !t.minimized && !settings.allowed.contains(&t.name);
        self.masks.retain(|hwnd, mask| {
            (unsafe { IsWindow(mask.hwnd) != 0 })
                && targets
                    .iter()
                    .any(|t| t.hwnd == *hwnd && t.pid == mask.target.pid && blocked(t))
        });
        for target in targets.iter().filter(|t| blocked(t)) {
            let mask = match self.masks.entry(target.hwnd) {
                std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::hash_map::Entry::Vacant(e) => {
                    if self.blur.is_none() {
                        self.blur = Some(Blur::new()?);
                    }
                    e.insert(Shield::create(self.blur.as_ref().unwrap(), target)?)
                }
            };
            if !target.cover(mask.hwnd) {
                self.masks.remove(&target.hwnd);
            }
        }
        Ok(())
    }

    pub fn handle_for(&self, target: HWND) -> Option<HWND> {
        self.masks.get(&target).map(|m| m.hwnd)
    }
    pub fn dimensions(&self, target: HWND) -> Option<f64> {
        self.masks
            .get(&target)
            .map(|m| m.surface.ActualWidth().unwrap_or_default())
    }
    pub fn blur_only(&self, target: HWND) -> Result<bool> {
        let Some(mask) = self.masks.get(&target) else {
            return Ok(false);
        };
        Ok(mask
            .window
            .cast::<ICompositionSupportsSystemBackdrop>()?
            .SystemBackdrop()?
            .cast::<CompositionBackdropBrush>()
            .is_ok()
            && mask.surface.Children()?.Size()? == 0)
    }
}
