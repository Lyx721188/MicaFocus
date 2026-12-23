use crate::{
    desktop::{self, Target},
    session::Settings,
};
use naui_winui3::{
    IWindowNative,
    Microsoft::UI::{
        Windowing::{AppWindow, AppWindowClosingEventArgs, OverlappedPresenter},
        Xaml::{Controls::Grid, Markup::XamlReader, Media::MicaBackdrop, Window},
    },
};
use std::collections::HashMap;
use windows::Foundation::TypedEventHandler;
use windows_core::{HSTRING, Interface, Result};
use windows_sys::Win32::{Foundation::HWND, UI::WindowsAndMessaging::IsWindow};

struct Shield {
    window: Window,
    hwnd: HWND,
    surface: Grid,
    closing: i64,
}

impl Shield {
    fn create() -> Result<Self> {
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
            // The transparent Grid receives pointer input. Only the native
            // Mica backdrop paints this window, including when it is inactive.
            window.SetSystemBackdrop(&MicaBackdrop::new()?)?;
            window.SetContent(&root)?;
            let hwnd = unsafe { window.cast::<IWindowNative>()?.WindowHandle()?.0 };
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
}

impl Shields {
    pub fn clear(&mut self) {
        self.masks.clear();
    }
    pub fn len(&self) -> usize {
        self.masks.len()
    }

    pub fn sync(&mut self, targets: &[Target], settings: &Settings) -> Result<()> {
        let blocked = |t: &Target| !t.minimized && !settings.allowed.contains(&t.name);
        self.masks.retain(|hwnd, mask| unsafe { IsWindow(mask.hwnd) != 0 } &&
            targets.iter().any(|t| t.hwnd == *hwnd && blocked(t)));
        for target in targets.iter().filter(|t| blocked(t)) {
            let mask = match self.masks.entry(target.hwnd) {
                std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::hash_map::Entry::Vacant(e) => e.insert(Shield::create()?),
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
    pub fn mica_only(&self, target: HWND) -> Result<bool> {
        let Some(mask) = self.masks.get(&target) else {
            return Ok(false);
        };
        Ok(mask.window.SystemBackdrop()?.cast::<MicaBackdrop>().is_ok()
            && mask.surface.Children()?.Size()? == 0)
    }
}
