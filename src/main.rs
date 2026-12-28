#![windows_subsystem = "windows"]
use anyhow::{ensure, Context, Result};
use serde_json::Value as Settings;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    ptr::{null, null_mut},
    thread,
    time::{Duration, Instant},
};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};
mod check;
mod desktop;
mod editor;
mod output;
mod record;
mod scroll;
mod toast;
mod tray;
mod ui;
mod update;

fn wide(s: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    s.as_ref().encode_wide().chain([0]).collect()
}
fn home() -> PathBuf {
    PathBuf::from(env::var_os("APPDATA").unwrap()).join("SnapTool")
}
fn log(s: impl std::fmt::Display) {
    use std::io::Write;
    let _ = fs::create_dir_all(home());
    if let Ok(mut file) = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(home().join("snaptool.log"))
    {
        let _ = writeln!(file, "{} {s}", chrono::Local::now().format("%F %T"));
    }
}
fn defaults() -> Settings {
    serde_json::from_str(include_str!("defaults.json")).unwrap()
}
fn overlay(a: &mut Settings, b: Settings) {
    if let (Some(map), Some(b)) = (a.as_object_mut(), b.as_object()) {
        for (k, v) in b {
            if k == "Fill" && v.is_null() {
                map.insert(k.clone(), Settings::Null);
                continue;
            }
            overlay(map.entry(k).or_insert(Settings::Null), v.clone())
        }
    } else if !b.is_null() || a.is_null() {
        *a = b
    }
}
fn load() -> Result<Settings> {
    let mut s = defaults();
    let path = home().join("settings.json");
    if path.exists() {
        let data = fs::read_to_string(path)?;
        overlay(
            &mut s,
            serde_json::from_str(data.trim_start_matches('\u{feff}'))?,
        )
    }
    Ok(s)
}
fn save(s: &Settings) -> Result<()> {
    fs::create_dir_all(home())?;
    let tmp = home().join(format!("settings-{}.tmp", std::process::id()));
    fs::write(&tmp, serde_json::to_vec_pretty(s)?)?;
    fs::rename(tmp, home().join("settings.json"))?;
    Ok(())
}
trait Options {
    fn txt(&self, k: &str) -> &str;
    fn on(&self, k: &str) -> bool;
    fn num(&self, k: &str, min: i32, max: i32) -> i32;
    fn folder(&self, k: &str) -> PathBuf;
}
impl Options for Settings {
    fn txt(&self, k: &str) -> &str {
        self[k].as_str().unwrap_or_default()
    }
    fn on(&self, k: &str) -> bool {
        self[k].as_bool().unwrap_or(false)
    }
    fn num(&self, k: &str, min: i32, max: i32) -> i32 {
        self[k]
            .as_f64()
            .unwrap_or_default()
            .round()
            .clamp(min as f64, max as f64) as i32
    }
    fn folder(&self, k: &str) -> PathBuf {
        use windows_sys::Win32::System::Environment::ExpandEnvironmentStringsW;
        let d = defaults();
        let x = if self.txt(k).trim().is_empty() {
            d.txt(k)
        } else {
            self.txt(k)
        };
        let mut buf = vec![0; 32768];
        let n = unsafe { ExpandEnvironmentStringsW(wide(x).as_ptr(), buf.as_mut_ptr(), 32768) };
        if n > 1 && n <= 32768 {
            PathBuf::from(String::from_utf16_lossy(&buf[..n as usize - 1]))
        } else {
            PathBuf::from(x)
        }
    }
}
fn child(path: impl AsRef<std::ffi::OsStr>) -> Result<()> {
    Command::new(env::current_exe()?).arg(path).spawn()?;
    Ok(())
}
fn shell(p: impl AsRef<std::ffi::OsStr>) {
    unsafe {
        windows_sys::Win32::UI::Shell::ShellExecuteW(
            null_mut(),
            null(),
            wide(p).as_ptr(),
            null(),
            null(),
            SW_SHOW,
        );
    }
}
fn run(args: &[String]) -> Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
    }
    match args.get(1).map(String::as_str) {
        Some("--bench-export") => check::bench(
            Path::new(args.get(2).context("Missing output folder")?),
            args.get(3)
                .context("Missing count")?
                .parse::<usize>()?
                .clamp(1, 100),
            args.get(4).is_some_and(|v| v == "noise"),
        ),
        Some("--selftest") => check::run(
            args.get(2)
                .map(PathBuf::from)
                .unwrap_or(env::temp_dir().join("SnapTool-tests")),
        ),
        Some("--write-icon") => Ok(fs::write(
            args.get(2).context("Missing icon path")?,
            include_bytes!("../snaptool.ico"),
        )?),
        Some("--stdin-png") => ui::run(Some(PathBuf::new())),
        Some("--settings") => ui::run(None),
        Some("--burst-demo") => check::demo(args),
        Some(file) if !file.starts_with("--") => ui::run(Some(PathBuf::from(file))),
        _ => tray::run(args),
    }
}
fn main() {
    let args: Vec<_> = env::args().collect();
    if let Err(e) = run(&args) {
        if args
            .get(1)
            .is_some_and(|a| matches!(a.as_str(), "--selftest" | "--bench-export"))
        {
            eprintln!("{e:#}");
            if let Some(dir) = args.get(2) {
                let _ = fs::write(Path::new(dir).join("failure.log"), format!("{e:#}"));
            }
        } else {
            log(&e);
            unsafe {
                MessageBoxW(
                    null_mut(),
                    wide(format!("{e:#}")).as_ptr(),
                    wide("SnapTool").as_ptr(),
                    MB_ICONERROR,
                );
            }
        }
        std::process::exit(1)
    }
}
