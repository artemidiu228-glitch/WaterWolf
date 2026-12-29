//! Embedder controls requested by page content: `<select>` dropdowns,
//! `alert`/`confirm`/`prompt` dialogs and the page context menu.

use servo::{ColorPicker, ContextMenu, EmbedderControlId, FilePicker, SelectElement, SimpleDialog};

pub struct DialogState {
    pub id: EmbedderControlId,
    pub dialog: SimpleDialog,
    /// Text of the prompt input (only used for `prompt()`).
    pub input: String,
    pub focus_requested: bool,
}

pub struct Controls {
    pub select: Option<SelectElement>,
    /// Pending selection for a `<select multiple>` (option ids).
    pub select_multi: Vec<usize>,
    pub dialog: Option<DialogState>,
    pub context_menu: Option<ContextMenu>,
    /// Pending `<input type=file>` request; handled with the native dialog.
    pub file_picker: Option<FilePicker>,
    /// Pending `<input type=color>` request; edited in the built-in picker.
    pub color_picker: Option<ColorPicker>,
    /// RGB being edited in the color picker popup.
    pub color_edit: Option<[u8; 3]>,
    /// Screen-space (egui points) rectangle of the open popup; clicks inside it
    /// belong to egui, clicks outside dismiss the popup.
    pub rect: egui::Rect,
    /// Focus moved between the page and a dialog; propagate it to Servo.
    pub sync_focus: bool,
}

impl Default for Controls {
    fn default() -> Self {
        Self {
            select: None,
            select_multi: Vec::new(),
            dialog: None,
            context_menu: None,
            file_picker: None,
            color_picker: None,
            color_edit: None,
            rect: egui::Rect::NOTHING,
            sync_focus: false,
        }
    }
}

impl Controls {
    pub fn is_open(&self) -> bool {
        self.select.is_some()
            || self.dialog.is_some()
            || self.context_menu.is_some()
            || self.color_picker.is_some()
    }

    /// Close dropdowns and the context menu without changing the page state.
    pub fn close_popups(&mut self) {
        self.select = None;
        self.select_multi.clear();
        self.context_menu = None;
        self.color_picker = None;
        self.color_edit = None;
    }

    /// Close everything, including a modal dialog (treated as Cancel).
    pub fn dismiss_all(&mut self) {
        self.close_popups();
        self.dialog = None;
    }

    pub fn hide(&mut self, id: EmbedderControlId) {
        if self.select.as_ref().is_some_and(|select| select.id() == id) {
            self.select = None;
            self.select_multi.clear();
        }
        if self.context_menu.as_ref().is_some_and(|menu| menu.id() == id) {
            self.context_menu = None;
        }
        if self.dialog.as_ref().is_some_and(|dialog| dialog.id == id) {
            self.dialog = None;
        }
        if self.color_picker.as_ref().is_some_and(|picker| picker.id() == id) {
            self.color_picker = None;
            self.color_edit = None;
        }
    }
}
