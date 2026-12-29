//! Page controls: WebView2 (Chromium) renders `<select>` dropdowns, script
//! dialogs, color pickers and the context menu natively, so the shell keeps
//! no popup state of its own.

#[derive(Default)]
pub struct Controls;

impl Controls {
    pub fn dismiss_all(&mut self) {}
}
