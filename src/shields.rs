use crate::{
    desktop::{self, Target},
    session::{Material, Settings},
    ui::find,
};
use naui_winui3::{
    IWindowNative,
    Microsoft::UI::{
        Windowing::{AppWindow, AppWindowClosingEventArgs, OverlappedPresenter},
        Xaml::{
            Controls::{Button, Grid, TextBlock},
            Markup::XamlReader,
            Media::{MicaBackdrop, SystemBackdrop},
            RoutedEventHandler, Window,
        },
    },
};
use std::collections::HashMap;
use windows::Foundation::TypedEventHandler;
use windows_core::{HSTRING, Interface, Result};
use windows_sys::Win32::{Foundation::HWND, UI::WindowsAndMessaging::IsWindow};

struct Shield {
    window: Window,
    hwnd: HWND,
    label: TextBlock,
    material: Material,
    closing: i64,
}

impl Shield {
    fn create(material: Material) -> Result<Self> {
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
            let label = find(&root, "Time")?;
            find::<Button>(&root, "Return")?.Click(&RoutedEventHandler::new(|_, _| {
                desktop::show_main();
                Ok(())
            }))?;
            window.SetContent(&root)?;
            let hwnd = unsafe { window.cast::<IWindowNative>()?.WindowHandle()?.0 };
            Self::backdrop(&window, material)?;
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
                label,
                material,
                closing,
            })
        };
        let result = build();
        if result.is_err() {
            let _ = window.Close();
        }
        result
    }

    fn backdrop(window: &Window, material: Material) -> Result<()> {
        if material == Material::Acrylic {
            // The projection doesn't expose DesktopAcrylicBackdrop as a Rust class.
            // Activate the native WinUI type through XAML and use its SystemBackdrop.
            let xaml = r#"<DesktopAcrylicBackdrop xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation"/>"#;
            let acrylic = XamlReader::Load(&HSTRING::from(xaml))?.cast::<SystemBackdrop>()?;
            window.SetSystemBackdrop(&acrylic)
        } else {
            window.SetSystemBackdrop(&MicaBackdrop::new()?)
        }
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
    time: String,
}

impl Shields {
    pub fn clear(&mut self) {
        self.masks.clear();
    }
    pub fn len(&self) -> usize {
        self.masks.len()
    }

    pub fn sync(&mut self, targets: &[Target], settings: &Settings, time: &str) -> Result<()> {
        let blocked = |t: &Target| !t.minimized && !settings.allowed.contains(&t.name);
        self.masks.retain(|hwnd, mask| unsafe { IsWindow(mask.hwnd) != 0 } &&
            targets.iter().any(|t| t.hwnd == *hwnd && blocked(t)));
        for target in targets.iter().filter(|t| blocked(t)) {
            let new = !self.masks.contains_key(&target.hwnd);
            if new {
                self.masks
                    .insert(target.hwnd, Shield::create(settings.material)?);
            }
            let mask = self.masks.get_mut(&target.hwnd).unwrap();
            if mask.material != settings.material {
                Shield::backdrop(&mask.window, settings.material)?;
                mask.material = settings.material;
            }
            if new || self.time != time {
                mask.label.SetText(&HSTRING::from(time))?;
            }
            if !target.cover(mask.hwnd) {
                self.masks.remove(&target.hwnd);
            }
        }
        self.time = time.to_owned();
        Ok(())
    }

    pub fn handle_for(&self, target: HWND) -> Option<HWND> {
        self.masks.get(&target).map(|m| m.hwnd)
    }
    pub fn dimensions(&self, target: HWND) -> Option<f64> {
        self.masks.get(&target)?.label.ActualWidth().ok()
    }
}
