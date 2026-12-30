//! Configurable keyboard shortcuts shared by the egui chrome and WebView2
//! accelerator handling.

use crate::engine::Action;
use crate::settings::Settings;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedBinding {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub key: String,
}

fn normalize_key(key: &str) -> Option<String> {
    let key = key.trim();
    if key.is_empty() {
        return None;
    }
    let upper = key.to_ascii_uppercase();
    let mapped = match upper.as_str() {
        "LEFT" | "ARROWLEFT" | "LEFTARROW" => "Left",
        "RIGHT" | "ARROWRIGHT" | "RIGHTARROW" => "Right",
        "UP" | "ARROWUP" | "UPARROW" => "Up",
        "DOWN" | "ARROWDOWN" | "DOWNARROW" => "Down",
        "ESC" | "ESCAPE" => "Escape",
        "DEL" | "DELETE" => "Delete",
        "INS" | "INSERT" => "Insert",
        "RETURN" | "ENTER" => "Enter",
        "SPACEBAR" | "SPACE" => "Space",
        "PLUS" | "+" | "=" | "EQUALS" => "Plus",
        "MINUS" | "-" => "Minus",
        "PAGEUP" | "PGUP" => "PageUp",
        "PAGEDOWN" | "PGDN" => "PageDown",
        "HOME" => "Home",
        "END" => "End",
        "TAB" => "Tab",
        "BACKSPACE" => "Backspace",
        "COMMA" => "Comma",
        "PERIOD" => "Period",
        "SLASH" => "Slash",
        "BACKQUOTE" => "Backquote",
        other if other.starts_with('F') && other[1..].parse::<u8>().map(|n| (1..=24).contains(&n)).unwrap_or(false) => {
            return Some(other.to_owned());
        },
        other if other.len() == 1 && other.chars().all(|ch| ch.is_ascii_alphanumeric()) => {
            return Some(other.to_owned());
        },
        _ => return None,
    };
    Some(mapped.to_owned())
}

pub fn parse(spec: &str) -> Option<ParsedBinding> {
    let spec = spec.trim();
    if spec.is_empty() || spec.eq_ignore_ascii_case("none") {
        return None;
    }
    let mut ctrl = false;
    let mut shift = false;
    let mut alt = false;
    let mut key: Option<String> = None;
    for part in spec.split('+') {
        let part = part.trim();
        if part.is_empty() {
            // Handle trailing '+' like "Ctrl++".
            if key.is_none() {
                key = Some("Plus".to_owned());
            }
            continue;
        }
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" | "cmd" | "command" | "meta" => ctrl = true,
            "shift" => shift = true,
            "alt" | "option" => alt = true,
            _ => {
                if let Some(normalized) = normalize_key(part) {
                    key = Some(normalized);
                }
            },
        }
    }
    Some(ParsedBinding { ctrl, shift, alt, key: key? })
}

pub fn default_spec(action: &str) -> Option<&'static str> {
    Some(match action {
        "new-tab" => "Ctrl+T",
        "new-private" => "Ctrl+Shift+P",
        "new-window" => "Ctrl+N",
        "new-private-window" => "Ctrl+Shift+N",
        "close-tab" => "Ctrl+W",
        "close-window" => "Ctrl+Shift+W",
        "restore-tab" => "Ctrl+Shift+T",
        "next-tab" => "Ctrl+Tab",
        "prev-tab" => "Ctrl+Shift+Tab",
        "focus-address" => "Ctrl+L",
        "find" => "Ctrl+F",
        "bookmark" => "Ctrl+D",
        "history" => "Ctrl+H",
        "downloads" => "Ctrl+J",
        "bookmarks" => "Ctrl+Shift+O",
        "print" => "Ctrl+P",
        "reload" => "F5",
        "hard-reload" => "Ctrl+Shift+R",
        "zoom-in" => "Ctrl+Plus",
        "zoom-out" => "Ctrl+Minus",
        "zoom-reset" => "Ctrl+0",
        "back" => "Alt+Left",
        "forward" => "Alt+Right",
        "home" => "Alt+Home",
        "devtools" => "F12",
        "fullscreen" => "F11",
        "screenshot" => "Ctrl+Shift+S",
        "view-source" => "Ctrl+U",
        "tab-search" => "Ctrl+Shift+K",
        "clear-data" => "Ctrl+Shift+Delete",
        "open-file" => "Ctrl+O",
        "bookmarks-bar" => "Ctrl+Shift+B",
        "quit" => "Ctrl+Q",
        "activate-1" => "Ctrl+1",
        "activate-2" => "Ctrl+2",
        "activate-3" => "Ctrl+3",
        "activate-4" => "Ctrl+4",
        "activate-5" => "Ctrl+5",
        "activate-6" => "Ctrl+6",
        "activate-7" => "Ctrl+7",
        "activate-8" => "Ctrl+8",
        "activate-9" => "Ctrl+9",
        _ => return None,
    })
}

pub fn all_actions() -> Vec<&'static str> {
    let mut out = Vec::new();
    for (action, _, _) in crate::settings::SHORTCUT_ACTIONS {
        out.push(action);
    }
    for action in [
        "new-window",
        "new-private-window",
        "close-window",
        "hard-reload",
        "zoom-reset",
        "back",
        "forward",
        "home",
        "devtools",
        "fullscreen",
        "screenshot",
        "view-source",
        "tab-search",
        "clear-data",
        "open-file",
        "bookmarks-bar",
        "quit",
    ] {
        if !out.contains(&action) {
            out.push(action);
        }
    }
    out
}

pub fn effective_spec(settings: &Settings, action: &str) -> Option<String> {
    if let Some(binding) = settings.shortcut_bindings.iter().find(|binding| binding.action == action) {
        if binding.keys.trim().is_empty() || binding.keys.trim().eq_ignore_ascii_case("none") {
            return None;
        }
        return Some(binding.keys.trim().to_owned());
    }
    default_spec(action).map(str::to_owned)
}

pub fn matches(settings: &Settings, action: &str, ctrl: bool, shift: bool, alt: bool, key: &str) -> bool {
    let Some(spec) = effective_spec(settings, action) else { return false; };
    let Some(binding) = parse(&spec) else { return false; };
    let Some(key) = normalize_key(key) else { return false; };
    binding.ctrl == ctrl && binding.shift == shift && binding.alt == alt && binding.key.eq_ignore_ascii_case(&key)
}

pub fn action_for_key(settings: &Settings, ctrl: bool, shift: bool, alt: bool, key: &str) -> Option<Action> {
    for action in all_actions() {
        if matches(settings, action, ctrl, shift, alt, key) {
            if let Some(action) = action_from_id(action) {
                return Some(action);
            }
        }
    }
    None
}

pub fn action_from_id(id: &str) -> Option<Action> {
    Some(match id {
        "new-tab" => Action::NewTab,
        "new-private" => Action::NewPrivateTab,
        "new-window" => Action::NewWindow,
        "new-private-window" => Action::NewPrivateWindow,
        "close-tab" => Action::CloseActiveTab,
        "close-window" => Action::CloseWindow,
        "restore-tab" => Action::RestoreClosedTab,
        "next-tab" => Action::NextTab,
        "prev-tab" => Action::PrevTab,
        "focus-address" => Action::FocusAddressBar,
        "find" => Action::FindOpen,
        "bookmark" => Action::ToggleBookmark,
        "history" => Action::OpenHistory,
        "downloads" => Action::OpenDownloads,
        "bookmarks" => Action::OpenBookmarks,
        "print" => Action::PrintPage,
        "reload" => Action::Reload,
        "hard-reload" => Action::HardReload,
        "zoom-in" => Action::ZoomIn,
        "zoom-out" => Action::ZoomOut,
        "zoom-reset" => Action::ZoomReset,
        "back" => Action::Back,
        "forward" => Action::Forward,
        "home" => Action::Home,
        "devtools" => Action::OpenDevTools,
        "fullscreen" => Action::ToggleFullscreen,
        "screenshot" => Action::ScreenshotPage,
        "view-source" => Action::ViewSource,
        "tab-search" => Action::OpenTabSearch,
        "clear-data" => Action::OpenClearData,
        "open-file" => Action::OpenFileDialog,
        "bookmarks-bar" => Action::ToggleBookmarksBar,
        "quit" => Action::Quit,
        "activate-1" => Action::ActivateTabIndex(0),
        "activate-2" => Action::ActivateTabIndex(1),
        "activate-3" => Action::ActivateTabIndex(2),
        "activate-4" => Action::ActivateTabIndex(3),
        "activate-5" => Action::ActivateTabIndex(4),
        "activate-6" => Action::ActivateTabIndex(5),
        "activate-7" => Action::ActivateTabIndex(6),
        "activate-8" => Action::ActivateTabIndex(7),
        "activate-9" => Action::ActivateTabIndex(usize::MAX),
        _ => return None,
    })
}


static LIVE_BINDINGS: std::sync::OnceLock<std::sync::RwLock<Vec<crate::settings::ShortcutBinding>>> =
    std::sync::OnceLock::new();

pub fn set_live_bindings(bindings: Vec<crate::settings::ShortcutBinding>) {
    let lock = LIVE_BINDINGS.get_or_init(|| std::sync::RwLock::new(Vec::new()));
    if let Ok(mut list) = lock.write() {
        *list = bindings;
    }
}

fn live_override(action: &str) -> Option<String> {
    let lock = LIVE_BINDINGS.get()?;
    let list = lock.read().ok()?;
    list.iter()
        .find(|binding| binding.action == action)
        .map(|binding| binding.keys.trim().to_owned())
}

pub fn action_for_vk(ctrl: bool, shift: bool, alt: bool, vk: u32) -> Option<Action> {
    let key = vk_key_name(vk)?;
    for action in all_actions() {
        let spec = match live_override(action) {
            Some(spec) if !spec.is_empty() && !spec.eq_ignore_ascii_case("none") => Some(spec),
            Some(_) => None,
            None => default_spec(action).map(str::to_owned),
        };
        let Some(spec) = spec else { continue; };
        let Some(binding) = parse(&spec) else { continue; };
        if binding.ctrl == ctrl
            && binding.shift == shift
            && binding.alt == alt
            && binding.key.eq_ignore_ascii_case(key)
        {
            if let Some(action) = action_from_id(action) {
                return Some(action);
            }
        }
    }
    None
}

pub fn vk_key_name(vk: u32) -> Option<&'static str> {
    Some(match vk {
        0x30 => "0", 0x31 => "1", 0x32 => "2", 0x33 => "3", 0x34 => "4",
        0x35 => "5", 0x36 => "6", 0x37 => "7", 0x38 => "8", 0x39 => "9",
        0x41 => "A", 0x42 => "B", 0x43 => "C", 0x44 => "D", 0x45 => "E",
        0x46 => "F", 0x47 => "G", 0x48 => "H", 0x49 => "I", 0x4A => "J",
        0x4B => "K", 0x4C => "L", 0x4D => "M", 0x4E => "N", 0x4F => "O",
        0x50 => "P", 0x51 => "Q", 0x52 => "R", 0x53 => "S", 0x54 => "T",
        0x55 => "U", 0x56 => "V", 0x57 => "W", 0x58 => "X", 0x59 => "Y", 0x5A => "Z",
        0x70 => "F1", 0x71 => "F2", 0x72 => "F3", 0x73 => "F4", 0x74 => "F5", 0x75 => "F6",
        0x76 => "F7", 0x77 => "F8", 0x78 => "F9", 0x79 => "F10", 0x7A => "F11", 0x7B => "F12",
        0x09 => "Tab",
        0x25 => "Left", 0x26 => "Up", 0x27 => "Right", 0x28 => "Down",
        0x24 => "Home", 0x23 => "End", 0x21 => "PageUp", 0x22 => "PageDown",
        0x2E => "Delete", 0x2D => "Insert", 0x0D => "Enter", 0x20 => "Space",
        0xBB | 0x6B => "Plus", 0xBD | 0x6D => "Minus", 0x08 => "Backspace",
        _ => return None,
    })
}

pub fn egui_key_name(key: egui::Key) -> Option<&'static str> {
    use egui::Key;
    Some(match key {
        Key::Num0 => "0", Key::Num1 => "1", Key::Num2 => "2", Key::Num3 => "3", Key::Num4 => "4",
        Key::Num5 => "5", Key::Num6 => "6", Key::Num7 => "7", Key::Num8 => "8", Key::Num9 => "9",
        Key::A => "A", Key::B => "B", Key::C => "C", Key::D => "D", Key::E => "E", Key::F => "F",
        Key::G => "G", Key::H => "H", Key::I => "I", Key::J => "J", Key::K => "K", Key::L => "L",
        Key::M => "M", Key::N => "N", Key::O => "O", Key::P => "P", Key::Q => "Q", Key::R => "R",
        Key::S => "S", Key::T => "T", Key::U => "U", Key::V => "V", Key::W => "W", Key::X => "X",
        Key::Y => "Y", Key::Z => "Z",
        Key::F1 => "F1", Key::F2 => "F2", Key::F3 => "F3", Key::F4 => "F4", Key::F5 => "F5", Key::F6 => "F6",
        Key::F7 => "F7", Key::F8 => "F8", Key::F9 => "F9", Key::F10 => "F10", Key::F11 => "F11", Key::F12 => "F12",
        Key::Tab => "Tab", Key::ArrowLeft => "Left", Key::ArrowRight => "Right", Key::ArrowUp => "Up",
        Key::ArrowDown => "Down", Key::Home => "Home", Key::End => "End", Key::PageUp => "PageUp",
        Key::PageDown => "PageDown", Key::Delete => "Delete", Key::Insert => "Insert", Key::Enter => "Enter",
        Key::Space => "Space", Key::Plus | Key::Equals => "Plus", Key::Minus => "Minus", Key::Backspace => "Backspace",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_specs() {
        let binding = parse("Ctrl+Shift+T").unwrap();
        assert!(binding.ctrl && binding.shift && !binding.alt);
        assert_eq!(binding.key, "T");
        let binding = parse("Alt+Left").unwrap();
        assert_eq!(binding.key, "Left");
        assert_eq!(parse("Ctrl++").unwrap().key, "Plus");
        assert!(parse("none").is_none());
    }

    #[test]
    fn overrides_default() {
        let mut settings = Settings::default();
        assert!(matches(&settings, "new-tab", true, false, false, "T"));
        settings.shortcut_bindings.push(crate::settings::ShortcutBinding {
            action: "new-tab".to_owned(),
            keys: "Ctrl+Shift+Y".to_owned(),
        });
        assert!(!matches(&settings, "new-tab", true, false, false, "T"));
        assert!(matches(&settings, "new-tab", true, true, false, "Y"));
    }
}
