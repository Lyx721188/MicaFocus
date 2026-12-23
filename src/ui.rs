use crate::{
    app, desktop,
    session::{Material, Schedule, Settings, Timer, clock_text},
    settings::{self, now},
    shields::Shields,
    smoke,
};
use naui_winui3::{
    IWindowNative,
    Microsoft::UI::{
        Dispatching::{DispatcherQueue, DispatcherQueueTimer},
        Windowing::{AppWindow, AppWindowClosingEventArgs},
        Xaml::{
            Automation::AutomationProperties,
            Controls::{
                Button, CheckBox, ComboBox, FontIcon, Grid, NumberBox,
                NumberBoxValueChangedEventArgs, Primitives::ToggleButton, ProgressBar,
                SelectionChangedEventHandler, StackPanel, TextBlock, TextBox,
                TextChangedEventHandler, TimePicker, TimePickerValueChangedEventArgs, ToggleSwitch,
            },
            Markup::XamlReader,
            Media::MicaBackdrop,
            RoutedEventHandler, Visibility, Window,
        },
    },
};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeSet,
};
use windows::Foundation::{EventHandler, IReference, PropertyValue, TimeSpan, TypedEventHandler};
use windows_core::{HSTRING, IInspectable, Interface, Result};
use windows_sys::Win32::Foundation::HWND;

const PRESETS: [u16; 4] = [15, 25, 45, 60];
const TICKS_PER_MINUTE: i64 = 600_000_000;
thread_local! {
    static STATE: RefCell<Option<Controller>> = const { RefCell::new(None) };
    static PENDING_STOP: Cell<bool> = const { Cell::new(false) };
}

pub fn find<T: Interface>(root: &Grid, name: &str) -> Result<T> {
    root.FindName(&HSTRING::from(name))?.cast()
}

fn boolean(value: bool) -> Result<IReference<bool>> {
    PropertyValue::CreateBoolean(value)?.cast()
}

pub fn cleanup() {
    let _ = STATE.try_with(|slot| {
        if let Ok(mut slot) = slot.try_borrow_mut()
            && let Some(mut ui) = slot.take()
        {
            let _ = ui.ticker.Stop();
            ui.release();
        }
    });
}

// All delegates run on the WinUI STA. Changing a control can synchronously
// raise its own change event; the outer transaction already owns that change.
fn update(action: impl FnOnce(&mut Controller) -> Result<()>) {
    let result = STATE.with(|slot| {
        let Ok(mut slot) = slot.try_borrow_mut() else {
            return Ok(());
        };
        let Some(ui) = slot.as_mut() else {
            return Ok(());
        };
        action(ui)
    });
    if let Err(e) = result {
        cleanup();
        app::fail(e);
    }
}

pub fn refresh() {
    update(Controller::tick);
}

pub fn stop() {
    PENDING_STOP.with(|flag| flag.set(true));
    refresh();
}

pub fn launch(test: bool) -> Result<()> {
    let window = Window::new()?;
    window.SetTitle(&HSTRING::from(if test {
        "MicaFocus · Test"
    } else {
        "MicaFocus"
    }))?;
    window.SetSystemBackdrop(&MicaBackdrop::new()?)?;
    let hwnd = unsafe { window.cast::<IWindowNative>()?.WindowHandle()?.0 };
    desktop::setup(hwnd)?;
    let root = XamlReader::Load(&HSTRING::from(include_str!("Main.xaml")))?.cast::<Grid>()?;
    // WinUI owns non-client hit testing and the caption buttons. Only the
    // non-interactive strip is draggable, so scrolling and search stay local.
    window.SetExtendsContentIntoTitleBar(true)?;
    window.SetContent(&root)?;
    window.SetTitleBar(&find::<Grid>(&root, "Caption")?)?;
    let ticker = DispatcherQueue::GetForCurrentThread()?.CreateTimer()?;
    ticker.SetIsRepeating(true)?;
    ticker.SetInterval(TimeSpan {
        Duration: 10_000_000,
    })?;
    ticker.Tick(
        &TypedEventHandler::<DispatcherQueueTimer, IInspectable>::new(|_, _| {
            refresh();
            Ok(())
        }),
    )?;
    let saved = if test {
        Ok(Settings::default())
    } else {
        settings::load()
    };
    let read_error = saved.is_err();
    let mut ui = Controller {
        root,
        window,
        hwnd,
        ticker,
        settings: saved.unwrap_or_default(),
        timer: Timer::default(),
        watch: None,
        shields: Shields::default(),
        running: BTreeSet::new(),
        test,
        read_error,
        write_error: false,
        active: false,
        invalid: None,
        smoke_test: None,
        last_display: String::new(),
    };
    ui.initialize()?;
    ui.bind()?;
    ui.window.AppWindow()?.Closing(
        &TypedEventHandler::<AppWindow, AppWindowClosingEventArgs>::new(|_, _| {
            cleanup();
            Ok(())
        }),
    )?;
    ui.window.Activate()?;
    if test {
        ui.smoke_test = Some(smoke::Probe::new(hwnd)?);
        ui.ticker.SetInterval(TimeSpan {
            Duration: 14_000_000,
        })?;
    }
    ui.ticker.Start()?;
    STATE.with(|slot| slot.replace(Some(ui)));
    if !test {
        refresh();
    }
    Ok(())
}

struct Controller {
    window: Window,
    hwnd: HWND,
    root: Grid,
    ticker: DispatcherQueueTimer,
    settings: Settings,
    timer: Timer,
    shields: Shields,
    watch: Option<desktop::Watch>,
    running: BTreeSet<String>,
    active: bool,
    test: bool,
    smoke_test: Option<smoke::Probe>,
    read_error: bool,
    write_error: bool,
    invalid: Option<&'static str>,
    last_display: String,
}

impl Controller {
    fn control<T: Interface>(&self, name: &str) -> Result<T> {
        find(&self.root, name)
    }

    fn text(&self, name: &str, value: &str) -> Result<()> {
        self.control::<TextBlock>(name)?
            .SetText(&HSTRING::from(value))
    }

    fn initialize(&mut self) -> Result<()> {
        self.control::<NumberBox>("Minutes")?
            .SetValue2(self.settings.minutes.into())?;
        self.control::<ComboBox>("Material")?
            .SetSelectedIndex((self.settings.material == Material::Mica) as i32)?;
        let schedule = self.settings.schedule;
        self.control::<ToggleSwitch>("ScheduleOn")?
            .SetIsOn(schedule.enabled)?;
        for (id, mins) in [("Start", schedule.start), ("End", schedule.end)] {
            self.control::<TimePicker>(id)?.SetTime(TimeSpan {
                Duration: mins as i64 * TICKS_PER_MINUTE,
            })?;
        }
        for day in 0..7 {
            self.control::<ToggleButton>(&format!("D{day}"))?
                .SetIsChecked(&boolean(schedule.days & (1 << day) != 0)?)?;
        }
        self.reload_apps()?;
        self.schedule_hint()?;
        self.status_hint()?;
        self.render(None)
    }

    fn bind(&self) -> Result<()> {
        for m in PRESETS {
            self.control::<Button>(&format!("M{m}"))?
                .Click(&RoutedEventHandler::new(move |_, _| {
                    update(|ui| {
                        ui.control::<NumberBox>("Minutes")?.SetValue2(m.into())?;
                        ui.set_minutes(m)
                    });
                    Ok(())
                }))?;
        }
        self.control::<NumberBox>("Minutes")?
            .ValueChanged(&TypedEventHandler::<
                NumberBox,
                NumberBoxValueChangedEventArgs,
            >::new(|_, _| {
                update(|ui| {
                    let v = ui.control::<NumberBox>("Minutes")?.Value()?;
                    if v.is_finite() {
                        ui.set_minutes(v.round().clamp(1., 480.) as u16)?;
                    }
                    Ok(())
                });
                Ok(())
            }))?;
        self.control::<Button>("Toggle")?
            .Click(&RoutedEventHandler::new(|_, _| {
                update(|ui| {
                    let n = now();
                    if ui.active {
                        ui.timer.stop(n, ui.settings.schedule);
                    } else {
                        ui.control::<NumberBox>("Minutes")?
                            .SetValue2(ui.settings.minutes.into())?;
                        ui.timer.start(n, ui.settings.minutes);
                    }
                    ui.tick()
                });
                Ok(())
            }))?;
        self.control::<ComboBox>("Material")?.SelectionChanged(
            &SelectionChangedEventHandler::new(|_, _| {
                update(|ui| {
                    ui.settings.material =
                        if ui.control::<ComboBox>("Material")?.SelectedIndex()? == 1 {
                            Material::Mica
                        } else {
                            Material::Acrylic
                        };
                    ui.save()?;
                    ui.tick()
                });
                Ok(())
            }),
        )?;
        self.control::<ToggleSwitch>("ScheduleOn")?
            .Toggled(&RoutedEventHandler::new(|_, _| {
                update(Controller::set_schedule);
                Ok(())
            }))?;
        for id in ["Start", "End"] {
            self.control::<TimePicker>(id)?
                .TimeChanged(&EventHandler::<TimePickerValueChangedEventArgs>::new(
                    |_, _| {
                        update(Controller::set_schedule);
                        Ok(())
                    },
                ))?;
        }
        for day in 0..7 {
            self.control::<ToggleButton>(&format!("D{day}"))?
                .Click(&RoutedEventHandler::new(|_, _| {
                    update(Controller::set_schedule);
                    Ok(())
                }))?;
        }
        self.control::<Button>("Refresh")?
            .Click(&RoutedEventHandler::new(|_, _| {
                update(Controller::reload_apps);
                Ok(())
            }))?;
        self.control::<TextBox>("Search")?
            .TextChanged(&TextChangedEventHandler::new(|_, _| {
                update(|ui| ui.list_apps());
                Ok(())
            }))?;
        let owner = self.hwnd as usize;
        self.control::<Button>("Browse")?
            .Click(&RoutedEventHandler::new(move |_, _| {
                // File dialogs run their own message loop. Never hold the state borrow across one.
                if let Some(name) = desktop::browse(owner as HWND) {
                    update(|ui| {
                        ui.settings.allowed.insert(name);
                        ui.control::<TextBox>("Search")?.SetText(&HSTRING::new())?;
                        ui.list_apps()?;
                        ui.save()?;
                        ui.tick()
                    });
                }
                Ok(())
            }))?;
        Ok(())
    }

    fn save(&mut self) -> Result<()> {
        if !self.test && !self.read_error {
            self.write_error = settings::save(&self.settings).is_err();
        }
        self.status_hint()
    }

    fn status_hint(&self) -> Result<()> {
        let text = if self.read_error {
            "配置读取失败，本次更改仅在内存中生效。请检查 %LOCALAPPDATA%\\MicaFocus\\settings.json。"
        } else if self.write_error {
            "无法写入配置，本次更改可能在重启后丢失。"
        } else if let Some(watch) = &self.watch {
            watch
                .hotkey
                .unwrap_or("快捷键已被占用。请点击「结束专注」或关闭 MicaFocus。")
        } else {
            "专注期间将遮挡白名单外的普通应用窗口。任务栏、任务管理器和 MicaFocus 始终可用。"
        };
        self.text("Hint", text)
    }

    fn set_minutes(&mut self, minutes: u16) -> Result<()> {
        self.settings.minutes = minutes;
        self.control::<NumberBox>("Minutes")?
            .SetValue2(minutes as f64)?;
        self.save()?;
        self.tick()
    }

    fn set_schedule(&mut self) -> Result<()> {
        let mut days = 0;
        for day in 0..7 {
            if self
                .control::<ToggleButton>(&format!("D{day}"))?
                .IsChecked()?
                .Value()?
            {
                days |= 1 << day;
            }
        }
        let mins = |id| -> Result<u16> {
            Ok((self.control::<TimePicker>(id)?.Time()?.Duration / TICKS_PER_MINUTE) as u16)
        };
        let schedule = Schedule {
            days,
            enabled: self.control::<ToggleSwitch>("ScheduleOn")?.IsOn()?,
            start: mins("Start")?,
            end: mins("End")?,
        };
        self.invalid = schedule.validate().err();
        if self.invalid.is_some() {
            self.settings.schedule.enabled = false;
            self.control::<ToggleSwitch>("ScheduleOn")?.SetIsOn(false)?;
        } else {
            self.settings.schedule = schedule;
        }
        self.timer.resume_schedule();
        self.save()?;
        self.tick()
    }

    fn schedule_hint(&self) -> Result<()> {
        let s = self.settings.schedule;
        let msg = if let Some(reason) = self.invalid {
            reason
        } else if self.timer.skipping() {
            "本次计划已跳过，下次将按时开始。"
        } else if s.start > s.end {
            "次日结束，按开始当天计算。请保持应用运行。"
        } else if s.enabled {
            "已自动保存。最小化后仍会按时开始。"
        } else {
            "选择重复日期，开启后按本地时间自动开始。"
        };
        self.text("ScheduleHint", msg)
    }

    fn reload_apps(&mut self) -> Result<()> {
        if self.test {
            self.running = [
                "notepad.exe",
                "code.exe",
                "msedge.exe",
                "calculator.exe",
                "explorer.exe",
                "draw.exe",
                "terminal.exe",
            ]
            .into_iter()
            .map(String::from)
            .collect();
            self.settings.allowed.insert("code.exe".to_owned());
        } else {
            self.running = desktop::windows(true).into_iter().map(|t| t.name).collect();
        }
        self.list_apps()
    }

    fn list_apps(&self) -> Result<()> {
        let filter = self
            .control::<TextBox>("Search")?
            .Text()?
            .to_string()
            .trim()
            .to_lowercase();
        let list = self.control::<StackPanel>("Apps")?.Children()?;
        list.Clear()?;
        let allowed = &self.settings.allowed;
        for name in allowed
            .iter()
            .chain(self.running.difference(allowed))
            .filter(|n| n.contains(&filter))
        {
            let row =
                XamlReader::Load(&HSTRING::from(include_str!("Row.xaml")))?.cast::<CheckBox>()?;
            let label = |id: &str, text: &str| -> Result<()> {
                row.FindName(&HSTRING::from(id))?
                    .cast::<TextBlock>()?
                    .SetText(&HSTRING::from(text))
            };
            let first = name
                .chars()
                .next()
                .unwrap_or('?')
                .to_uppercase()
                .to_string();
            label("Letter", &first)?;
            label("Name", name)?;
            AutomationProperties::SetName(&row, &HSTRING::from(name))?;
            label(
                "Details",
                if self.running.contains(name) {
                    "正在运行"
                } else {
                    "已添加"
                },
            )?;
            row.SetIsChecked(&boolean(allowed.contains(name))?)?;
            let name = name.clone();
            row.Click(&RoutedEventHandler::new(move |sender, _| {
                let checked = sender.ok()?.cast::<CheckBox>()?.IsChecked()?.Value()?;
                update(|ui| {
                    if checked {
                        ui.settings.allowed.insert(name.clone());
                    } else {
                        ui.settings.allowed.remove(&name);
                    }
                    ui.count()?;
                    ui.save()?;
                    ui.tick()
                });
                Ok(())
            }))?;
            list.Append(&row)?;
        }
        self.control::<TextBlock>("Empty")?
            .SetVisibility(if list.Size()? == 0 {
                Visibility::Visible
            } else {
                Visibility::Collapsed
            })?;
        self.count()
    }

    fn count(&self) -> Result<()> {
        self.text(
            "AllowedCount",
            &format!(
                "已允许 {} 个应用 · 勾选后可在专注时使用",
                self.settings.allowed.len()
            ),
        )
    }

    fn release(&mut self) {
        self.watch = None;
        self.shields.clear();
    }

    fn tick(&mut self) -> Result<()> {
        if self.test {
            if let Some(probe) = &mut self.smoke_test {
                probe.step(&mut self.shields, &self.root)?;
            }
            return Ok(());
        }
        let n = now();
        if PENDING_STOP.with(|flag| flag.replace(false)) {
            self.timer.stop(n, self.settings.schedule);
        }
        let session = self.timer.current(n, self.settings.schedule);
        if let Some(s) = session {
            if self.watch.is_none() {
                self.watch = Some(desktop::Watch::start(self.hwnd));
            }
            self.shields.sync(
                &desktop::windows(false),
                &self.settings,
                &clock_text(s.seconds),
            )?;
        } else {
            self.release();
        }
        self.render(session)
    }

    fn render(&mut self, session: Option<crate::session::Session>) -> Result<()> {
        let active = session.is_some();
        if self.active != active {
            self.active = active;
            self.ticker.SetInterval(TimeSpan {
                Duration: if active { 2_500_000 } else { 10_000_000 },
            })?;
            let action = if active {
                "结束专注"
            } else {
                "开始专注"
            };
            self.text("Action", action)?;
            AutomationProperties::SetName(
                &self.control::<Button>("Toggle")?,
                &HSTRING::from(action),
            )?;
            self.control::<FontIcon>("PlayIcon")?
                .SetGlyph(&HSTRING::from(if active { "\u{E71A}" } else { "\u{E768}" }))?;
            self.control::<NumberBox>("Minutes")?
                .SetIsEnabled(!active)?;
            for m in PRESETS {
                self.control::<Button>(&format!("M{m}"))?
                    .SetIsEnabled(!active)?;
            }
            self.status_hint()?;
        }
        self.schedule_hint()?;
        let (status, display, hint, progress) = match session {
            None => (
                "准备专注",
                clock_text(self.settings.minutes as u32 * 60),
                format!("{} 分钟后自动结束", self.settings.minutes),
                0.,
            ),
            Some(s) => (
                if s.scheduled {
                    "定时专注中"
                } else {
                    "正在专注"
                },
                clock_text(s.seconds),
                format!("已遮挡 {} 个窗口", self.shields.len()),
                100. * (1. - f64::from(s.seconds) / f64::from(s.duration)),
            ),
        };
        let key = format!("{status}{display}{hint}");
        if key != self.last_display {
            self.text("Status", status)?;
            self.text("Clock", &display)?;
            self.text("Summary", &hint)?;
            self.control::<ProgressBar>("Progress")?
                .SetValue2(progress)?;
            self.last_display = key;
        }
        Ok(())
    }
}
