use std::env;
use std::io::Write;
use std::process::{Command, Stdio};

use crate::browser::detect::find_in_path;

/// Clipboard interface allowing testable in-memory clipboards alongside Linux system clipboards.
pub trait Clipboard {
    fn get_text(&mut self) -> Option<String>;
    fn set_text(&mut self, text: &str) -> bool;
}

/// Deterministic in-memory clipboard for unit tests and headless environments.
#[derive(Debug, Default, Clone)]
pub struct MemoryClipboard {
    content: Option<String>,
}

impl MemoryClipboard {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_text(text: impl Into<String>) -> Self {
        Self {
            content: Some(text.into()),
        }
    }
}

impl Clipboard for MemoryClipboard {
    fn get_text(&mut self) -> Option<String> {
        self.content.clone()
    }

    fn set_text(&mut self, text: &str) -> bool {
        self.content = Some(text.to_string());
        true
    }
}

/// Linux clipboard adapter supporting Wayland (`wl-copy`/`wl-paste`) and X11 (`xclip`/`xsel`)
/// with a graceful in-process fallback when no system clipboard utility or display is available.
#[derive(Debug, Default)]
pub struct SystemClipboard {
    fallback: Option<String>,
}

impl SystemClipboard {
    pub fn new() -> Self {
        Self::default()
    }

    fn is_wayland() -> bool {
        env::var_os("WAYLAND_DISPLAY")
            .map(|v| !v.is_empty())
            .unwrap_or(false)
    }

    fn is_x11() -> bool {
        env::var_os("DISPLAY")
            .map(|v| !v.is_empty())
            .unwrap_or(false)
    }

    fn write_via_command(program: &str, args: &[&str], text: &str) -> bool {
        let Some(bin) = find_in_path(program) else {
            return false;
        };
        let Ok(mut child) = Command::new(bin)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            return false;
        };

        if let Some(mut stdin) = child.stdin.take() {
            if stdin.write_all(text.as_bytes()).is_err() {
                return false;
            }
            // Drop stdin immediately so wl-copy / xclip receives EOF and forks cleanly.
        }

        // Wait briefly only for utilities that exit immediately (wl-copy forks to background).
        let _ = child.wait();
        true
    }

    fn read_via_command(program: &str, args: &[&str]) -> Option<String> {
        let bin = find_in_path(program)?;
        let out = Command::new(bin)
            .args(args)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        String::from_utf8(out.stdout).ok()
    }
}

impl Clipboard for SystemClipboard {
    fn get_text(&mut self) -> Option<String> {
        if Self::is_wayland() {
            if let Some(text) = Self::read_via_command("wl-paste", &["--no-newline"]) {
                self.fallback = Some(text.clone());
                return Some(text);
            }
        }
        if Self::is_x11() {
            if let Some(text) =
                Self::read_via_command("xclip", &["-selection", "clipboard", "-out"])
            {
                self.fallback = Some(text.clone());
                return Some(text);
            }
            if let Some(text) = Self::read_via_command("xsel", &["--clipboard", "--output"]) {
                self.fallback = Some(text.clone());
                return Some(text);
            }
        }
        self.fallback.clone()
    }

    fn set_text(&mut self, text: &str) -> bool {
        self.fallback = Some(text.to_string());
        if Self::is_wayland() && Self::write_via_command("wl-copy", &[], text) {
            return true;
        }
        if Self::is_x11() {
            if Self::write_via_command("xclip", &["-selection", "clipboard", "-in"], text) {
                return true;
            }
            if Self::write_via_command("xsel", &["--clipboard", "--input"], text) {
                return true;
            }
        }
        // Fallback buffer stored the text even without a display server.
        true
    }
}
