use crate::session::{Now, Settings};
use std::{fs, io, os::windows::ffi::OsStrExt, path::PathBuf};
use windows_sys::Win32::{
    Foundation::SYSTEMTIME,
    Storage::FileSystem::{MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW},
    System::SystemInformation::{GetLocalTime, GetTickCount64},
};

pub fn now() -> Now {
    let mut time = SYSTEMTIME::default();
    unsafe { GetLocalTime(&mut time) };
    Now {
        weekday: ((time.wDayOfWeek + 6) % 7) as u8,
        local_seconds: time.wHour as u32 * 3600 + time.wMinute as u32 * 60 + time.wSecond as u32,
        uptime_ms: unsafe { GetTickCount64() },
    }
}

fn path() -> io::Result<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA").ok_or_else(|| io::Error::other("LOCALAPPDATA"))?;
    Ok(PathBuf::from(base).join("MicaFocus").join("settings.json"))
}

pub fn load() -> io::Result<Settings> {
    let path = path()?;
    if !path.try_exists()? {
        return Ok(Settings::default());
    }
    let mut settings: Settings = serde_json::from_slice(&fs::read(path)?)?;
    settings.normalize();
    Ok(settings)
}

pub fn save(settings: &Settings) -> io::Result<()> {
    let dest = path()?;
    let temp = dest.with_extension("tmp");
    fs::create_dir_all(dest.parent().unwrap())?;
    fs::write(&temp, serde_json::to_vec_pretty(settings)?)?;
    let wide = |p: &PathBuf| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    let result = unsafe {
        MoveFileExW(
            wide(&temp).as_ptr(),
            wide(&dest).as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if result == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
