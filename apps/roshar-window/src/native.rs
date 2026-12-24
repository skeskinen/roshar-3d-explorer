//! What the program needs from the computer it runs on. `web.rs` has the same for a browser.

use std::{env, fs, path::PathBuf};

pub use crate::speaker::Speaker;
use roshar_pack::WorldPack;
use roshar_render::{Renderer, WorldMaps};
use winit::{
    dpi::PhysicalSize,
    window::{Window, WindowAttributes},
};

pub fn attributes((width, height): (u32, u32)) -> WindowAttributes {
    WindowAttributes::default().with_inner_size(PhysicalSize::new(width, height))
}

/// The page this runs in, for links to it.
pub fn page() -> Option<String> {
    None
}

pub fn show(_: &Window) {}

pub fn ready() {}

pub fn log(text: &str) {
    eprintln!("{text}");
}

pub fn fail(text: &str) {
    eprintln!("{text}");
}

pub fn run(work: impl Future<Output = ()> + 'static) {
    pollster::block_on(work);
}

/// Open a web page in the user's browser.
pub fn open_url(url: &str) {
    let (program, args): (_, &[&str]) = if cfg!(target_os = "windows") {
        ("rundll32", &["url.dll,FileProtocolHandler"])
    } else if cfg!(target_os = "macos") {
        ("open", &[])
    } else {
        ("xdg-open", &[])
    };
    if let Err(err) = std::process::Command::new(program)
        .args(args)
        .arg(url)
        .spawn()
    {
        eprintln!("Could not open {url}: {err}");
    }
}

/// Kept for as long as the program runs: on Linux the text goes with it.
#[derive(Default)]
pub struct Clipboard(Option<arboard::Clipboard>);

impl Clipboard {
    pub fn set(&mut self, text: &str) {
        if self.0.is_none() {
            self.0 = arboard::Clipboard::new().ok();
        }
        let copied = self.0.as_mut().map(|c| c.set_text(text));
        if !matches!(copied, Some(Ok(()))) {
            eprintln!("The clipboard can't be reached; the command is printed above.");
        }
    }
}

/// Threads build the landscape here; a browser has web workers for it.
#[derive(Clone)]
pub struct Crew;

impl Crew {
    pub async fn maps(&self, _: &WorldPack) -> Option<WorldMaps> {
        None
    }

    pub fn serve(&mut self, _: &mut Renderer) {}
}

/// The file with the settings, in the user's folder for them.
fn path() -> Option<PathBuf> {
    let var = |name| env::var_os(name).filter(|v| !v.is_empty());
    let dir = if cfg!(target_os = "windows") {
        PathBuf::from(var("APPDATA")?)
    } else if cfg!(target_os = "macos") {
        PathBuf::from(var("HOME")?).join("Library/Application Support")
    } else {
        (var("XDG_CONFIG_HOME").map(PathBuf::from))
            .or_else(|| Some(PathBuf::from(var("HOME")?).join(".config")))?
    };
    Some(dir.join("roshar-3d-explorer").join("settings.toml"))
}

/// Touch screens of desktops bring up their keyboard themselves.
#[derive(Default)]
pub struct Keyboard {}

impl Keyboard {
    pub fn show(&mut self, _: Option<&str>) {}

    pub fn typed(&self) -> Option<String> {
        None
    }

    pub fn entered(&self) -> bool {
        false
    }
}

pub fn load_settings() -> Option<String> {
    fs::read_to_string(path()?).ok()
}

pub fn save_settings(text: &str) {
    let Some(path) = path() else {
        return;
    };
    let dir = path.parent().map_or(Ok(()), fs::create_dir_all);
    if let Err(err) = dir.and_then(|()| fs::write(&path, text)) {
        eprintln!("Could not save the settings to {}: {err}", path.display());
    }
}
