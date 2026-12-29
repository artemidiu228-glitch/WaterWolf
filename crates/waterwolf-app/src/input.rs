//! Translation helpers between winit input types and Servo embedder types.

use servo::{Cursor, NamedCursor};
use winit::window::CursorIcon;

pub fn cursor_icon(cursor: &Cursor) -> CursorIcon {
    let Cursor::Named(named) = cursor else {
        return CursorIcon::Default;
    };
    match named {
        NamedCursor::None | NamedCursor::Default => CursorIcon::Default,
        NamedCursor::Pointer => CursorIcon::Pointer,
        NamedCursor::ContextMenu => CursorIcon::ContextMenu,
        NamedCursor::Help => CursorIcon::Help,
        NamedCursor::Progress => CursorIcon::Progress,
        NamedCursor::Wait => CursorIcon::Wait,
        NamedCursor::Cell => CursorIcon::Cell,
        NamedCursor::Crosshair => CursorIcon::Crosshair,
        NamedCursor::Text => CursorIcon::Text,
        NamedCursor::VerticalText => CursorIcon::VerticalText,
        NamedCursor::Alias => CursorIcon::Alias,
        NamedCursor::Copy => CursorIcon::Copy,
        NamedCursor::Move => CursorIcon::Move,
        NamedCursor::NoDrop => CursorIcon::NoDrop,
        NamedCursor::NotAllowed => CursorIcon::NotAllowed,
        NamedCursor::Grab => CursorIcon::Grab,
        NamedCursor::Grabbing => CursorIcon::Grabbing,
        NamedCursor::EResize => CursorIcon::EResize,
        NamedCursor::NResize => CursorIcon::NResize,
        NamedCursor::NeResize => CursorIcon::NeResize,
        NamedCursor::NwResize => CursorIcon::NwResize,
        NamedCursor::SResize => CursorIcon::SResize,
        NamedCursor::SeResize => CursorIcon::SeResize,
        NamedCursor::SwResize => CursorIcon::SwResize,
        NamedCursor::WResize => CursorIcon::WResize,
        NamedCursor::EwResize => CursorIcon::EwResize,
        NamedCursor::NsResize => CursorIcon::NsResize,
        NamedCursor::NeswResize => CursorIcon::NeswResize,
        NamedCursor::NwseResize => CursorIcon::NwseResize,
        NamedCursor::ColResize => CursorIcon::ColResize,
        NamedCursor::RowResize => CursorIcon::RowResize,
        NamedCursor::AllScroll => CursorIcon::AllScroll,
        NamedCursor::ZoomIn => CursorIcon::ZoomIn,
        NamedCursor::ZoomOut => CursorIcon::ZoomOut,
    }
}
