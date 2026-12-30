//! Native Windows "open file" dialog for `<input type=file>` requests from
//! page content (`comdlg32!GetOpenFileNameW`), so the browser needs no extra
//! dialog crate.

use std::path::PathBuf;

use winit::window::Window;

#[cfg(target_os = "windows")]
#[allow(dead_code)]
pub fn pick_files(
    window: &Window,
    filters: &[String],
    multiple: bool,
    directory: bool,
) -> Option<Vec<PathBuf>> {
    use std::ffi::c_void;
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    if directory {
        return None;
    }

    #[repr(C)]
    struct OpenFileNameW {
        l_struct_size: u32,
        hwnd_owner: *mut c_void,
        h_instance: *mut c_void,
        lpstr_filter: *const u16,
        lpstr_custom_filter: *mut u16,
        n_max_cust_filter: u32,
        n_filter_index: u32,
        lpstr_file: *mut u16,
        n_max_file: u32,
        lpstr_file_title: *mut u16,
        n_max_file_title: u32,
        lpstr_initial_dir: *const u16,
        lpstr_title: *const u16,
        flags: u32,
        n_file_offset: u16,
        n_file_extension: u16,
        lpstr_def_ext: *const u16,
        l_cust_data: isize,
        lpfn_hook: *const c_void,
        lp_template_name: *const u16,
        pv_reserved: *mut c_void,
        dw_reserved: u32,
        flags_ex: u32,
    }

    #[link(name = "comdlg32")]
    unsafe extern "system" {
        fn GetOpenFileNameW(ofn: *mut OpenFileNameW) -> i32;
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    let mut patterns: Vec<String> = Vec::new();
    for filter in filters {
        let pattern = filter.trim().trim_start_matches('.').to_owned();
        if pattern.is_empty() {
            continue;
        }
        let pattern = if pattern.contains('*') {
            pattern
        } else {
            format!("*.{pattern}")
        };
        if !patterns.contains(&pattern) {
            patterns.push(pattern);
        }
    }
    let mut filter: Vec<u16> = Vec::new();
    if !patterns.is_empty() {
        filter.extend(wide("Поддерживаемые типы"));
        filter.extend(wide(&patterns.join(";")));
    }
    filter.extend(wide("Все файлы (*.*)"));
    filter.extend(wide("*.*"));
    filter.push(0);

    let mut buffer = vec![0u16; 65536];
    let mut ofn = OpenFileNameW {
        l_struct_size: std::mem::size_of::<OpenFileNameW>() as u32,
        hwnd_owner: match window.window_handle().map(|handle| handle.as_raw()) {
            Ok(RawWindowHandle::Win32(handle)) => handle.hwnd.get() as *mut c_void,
            _ => std::ptr::null_mut(),
        },
        h_instance: std::ptr::null_mut(),
        lpstr_filter: filter.as_ptr(),
        lpstr_custom_filter: std::ptr::null_mut(),
        n_max_cust_filter: 0,
        n_filter_index: 1,
        lpstr_file: buffer.as_mut_ptr(),
        n_max_file: buffer.len() as u32,
        lpstr_file_title: std::ptr::null_mut(),
        n_max_file_title: 0,
        lpstr_initial_dir: std::ptr::null(),
        lpstr_title: std::ptr::null(),
        flags: 0x0008_0000 // OFN_EXPLORER
            | 0x0000_1000 // OFN_FILEMUSTEXIST
            | 0x0000_0800 // OFN_PATHMUSTEXIST
            | 0x0000_0008 // OFN_NOCHANGEDIR
            | 0x0000_0004 // OFN_HIDEREADONLY
            | if multiple { 0x0000_0200 } else { 0 }, // OFN_ALLOWMULTISELECT
        n_file_offset: 0,
        n_file_extension: 0,
        lpstr_def_ext: std::ptr::null(),
        l_cust_data: 0,
        lpfn_hook: std::ptr::null(),
        lp_template_name: std::ptr::null(),
        pv_reserved: std::ptr::null_mut(),
        dw_reserved: 0,
        flags_ex: 0,
    };

    let ok = unsafe { GetOpenFileNameW(&mut ofn) };
    if ok == 0 {
        return None;
    }

    let first_end = buffer.iter().position(|&unit| unit == 0)?;
    let first = String::from_utf16_lossy(&buffer[..first_end]);
    if first.is_empty() {
        return None;
    }
    let rest = &buffer[first_end + 1..];
    if rest.first().copied().unwrap_or(0) == 0 {
        return Some(vec![PathBuf::from(first)]);
    }
    let mut paths = Vec::new();
    let mut index = 0;
    while index < rest.len() {
        let Some(offset) = rest[index..].iter().position(|&unit| unit == 0) else {
            break;
        };
        let end = index + offset;
        if end == index {
            break;
        }
        let name = String::from_utf16_lossy(&rest[index..end]);
        paths.push(PathBuf::from(&first).join(name));
        index = end + 1;
    }
    if paths.is_empty() {
        Some(vec![PathBuf::from(first)])
    } else {
        Some(paths)
    }
}

#[cfg(target_os = "macos")]
#[allow(dead_code)]
pub fn pick_files(
    _window: &Window,
    _filters: &[String],
    multiple: bool,
    directory: bool,
) -> Option<Vec<PathBuf>> {
    use std::process::Command;
    let script = if directory {
        "POSIX path of (choose folder with prompt \"Выберите папку\")"
    } else if multiple {
        "set theFiles to (choose file with prompt \"Выберите файл\" with multiple selections allowed)\nset out to \"\"\nrepeat with f in theFiles\nset out to out & (POSIX path of f) & linefeed\nend repeat\nreturn out"
    } else {
        "POSIX path of (choose file with prompt \"Выберите файл\")"
    };
    let output = Command::new("/usr/bin/osascript")
        .args(["-e", script])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let paths: Vec<PathBuf> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(PathBuf::from)
        .collect();
    if paths.is_empty() {
        None
    } else {
        Some(paths)
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
#[allow(dead_code)]
pub fn pick_files(
    _window: &Window,
    _filters: &[String],
    _multiple: bool,
    _directory: bool,
) -> Option<Vec<PathBuf>> {
    None
}

/// Default folder for screenshots/PDF/update installers: the user's
/// Downloads folder (created if missing), falling back to the profile dir.
pub fn downloads_dir() -> PathBuf {
    #[cfg(target_os = "macos")]
    let home = std::env::var_os("HOME").map(PathBuf::from);
    #[cfg(not(target_os = "macos"))]
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
    let base = home
        .map(|home| home.join("Downloads"))
        .unwrap_or_else(|| crate::app::profile_dir().join("Downloads"));
    let _ = std::fs::create_dir_all(&base);
    base
}

pub fn pick_save_path(window: &Window, suggested_name: &str) -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let owner_hwnd = match window.window_handle().map(|handle| handle.as_raw()) {
            Ok(RawWindowHandle::Win32(handle)) => handle.hwnd.get() as isize,
            _ => 0,
        };
        return pick_save_path_hwnd(owner_hwnd, suggested_name);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = window;
        pick_save_path_hwnd(0, suggested_name)
    }
}

#[cfg(target_os = "windows")]
pub fn pick_save_path_hwnd(owner_hwnd: isize, suggested_name: &str) -> Option<PathBuf> {
    use std::ffi::c_void;

    #[repr(C)]
    struct OpenFileNameW {
        l_struct_size: u32,
        hwnd_owner: *mut c_void,
        h_instance: *mut c_void,
        lpstr_filter: *const u16,
        lpstr_custom_filter: *mut u16,
        n_max_cust_filter: u32,
        n_filter_index: u32,
        lpstr_file: *mut u16,
        n_max_file: u32,
        lpstr_file_title: *mut u16,
        n_max_file_title: u32,
        lpstr_initial_dir: *const u16,
        lpstr_title: *const u16,
        flags: u32,
        n_file_offset: u16,
        n_file_extension: u16,
        lpstr_def_ext: *const u16,
        l_cust_data: isize,
        lpfn_hook: *const c_void,
        lp_template_name: *const u16,
        pv_reserved: *mut c_void,
        dw_reserved: u32,
        flags_ex: u32,
    }

    #[link(name = "comdlg32")]
    unsafe extern "system" {
        fn GetSaveFileNameW(ofn: *mut OpenFileNameW) -> i32;
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    let mut filter: Vec<u16> = Vec::new();
    filter.extend(wide("Все файлы (*.*)"));
    filter.extend(wide("*.*"));
    filter.push(0);

    let mut buffer = vec![0u16; 32768];
    for (slot, unit) in suggested_name.encode_utf16().take(buffer.len() - 1).enumerate() {
        buffer[slot] = unit;
    }
    let initial_dir = std::env::var_os("USERPROFILE")
        .map(|home| PathBuf::from(home).join("Downloads"))
        .filter(|dir| dir.is_dir())
        .map(|dir| wide(&dir.to_string_lossy()));
    let mut ofn = OpenFileNameW {
        l_struct_size: std::mem::size_of::<OpenFileNameW>() as u32,
        hwnd_owner: owner_hwnd as *mut c_void,
        h_instance: std::ptr::null_mut(),
        lpstr_filter: filter.as_ptr(),
        lpstr_custom_filter: std::ptr::null_mut(),
        n_max_cust_filter: 0,
        n_filter_index: 1,
        lpstr_file: buffer.as_mut_ptr(),
        n_max_file: buffer.len() as u32,
        lpstr_file_title: std::ptr::null_mut(),
        n_max_file_title: 0,
        lpstr_initial_dir: initial_dir
            .as_ref()
            .map_or(std::ptr::null(), |dir| dir.as_ptr()),
        lpstr_title: std::ptr::null(),
        flags: 0x0008_0000 // OFN_EXPLORER
            | 0x0000_0002 // OFN_OVERWRITEPROMPT
            | 0x0000_0800 // OFN_PATHMUSTEXIST
            | 0x0000_0008 // OFN_NOCHANGEDIR
            | 0x0000_0004, // OFN_HIDEREADONLY
        n_file_offset: 0,
        n_file_extension: 0,
        lpstr_def_ext: std::ptr::null(),
        l_cust_data: 0,
        lpfn_hook: std::ptr::null(),
        lp_template_name: std::ptr::null(),
        pv_reserved: std::ptr::null_mut(),
        dw_reserved: 0,
        flags_ex: 0,
    };

    let ok = unsafe { GetSaveFileNameW(&mut ofn) };
    if ok == 0 {
        return None;
    }
    let end = buffer.iter().position(|&unit| unit == 0)?;
    let path = String::from_utf16_lossy(&buffer[..end]);
    if path.is_empty() {
        None
    } else {
        Some(PathBuf::from(path))
    }
}

#[cfg(target_os = "macos")]
pub fn pick_save_path_hwnd(_owner_hwnd: isize, suggested_name: &str) -> Option<PathBuf> {
    use std::process::Command;
    let escaped = suggested_name.replace('\\', "\\\\").replace('"', "\\\"");
    let script = format!(
        "POSIX path of (choose file name with prompt \"Сохранить как\" default name \"{escaped}\")"
    );
    let output = Command::new("/usr/bin/osascript")
        .args(["-e", &script])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let path = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if path.is_empty() {
        None
    } else {
        Some(PathBuf::from(path))
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub fn pick_save_path_hwnd(_owner_hwnd: isize, _suggested_name: &str) -> Option<PathBuf> {
    None
}

/// Open a file with the system's default application.
#[cfg(target_os = "windows")]
pub fn open_path(path: &str) -> bool {
    use std::ffi::c_void;
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ShellExecuteW(
            hwnd: *mut c_void,
            verb: *const u16,
            file: *const u16,
            parameters: *const u16,
            directory: *const u16,
            show_cmd: i32,
        ) -> isize;
    }
    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }
    let verb = wide("open");
    let file = wide(path);
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
        )
    };
    result > 32
}

#[cfg(target_os = "macos")]
pub fn open_path(path: &str) -> bool {
    std::process::Command::new("/usr/bin/open")
        .arg(path)
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub fn open_path(_path: &str) -> bool {
    false
}

/// Show a file selected in Windows Explorer.
#[cfg(target_os = "windows")]
pub fn reveal_path(path: &str) -> bool {
    use std::ffi::c_void;
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ShellExecuteW(
            hwnd: *mut c_void,
            verb: *const u16,
            file: *const u16,
            parameters: *const u16,
            directory: *const u16,
            show_cmd: i32,
        ) -> isize;
    }
    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }
    let verb = wide("open");
    let explorer = wide("explorer.exe");
    let parameters = wide(&format!("/select,\"{path}\""));
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            explorer.as_ptr(),
            parameters.as_ptr(),
            std::ptr::null(),
            1,
        )
    };
    result > 32
}

#[cfg(target_os = "macos")]
pub fn reveal_path(path: &str) -> bool {
    std::process::Command::new("/usr/bin/open")
        .args(["-R", path])
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub fn reveal_path(_path: &str) -> bool {
    false
}


/// Pick a directory using the native folder dialog.
#[cfg(target_os = "windows")]
pub fn pick_folder(owner_hwnd: isize, title: &str) -> Option<PathBuf> {
    use std::ffi::c_void;
    #[repr(C)]
    struct BrowseInfoW {
        hwnd_owner: *mut c_void,
        pidl_root: *const c_void,
        display_name: *mut u16,
        title: *const u16,
        flags: u32,
        callback: *const c_void,
        l_param: isize,
        image: i32,
    }
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn SHBrowseForFolderW(info: *const BrowseInfoW) -> *mut c_void;
        fn SHGetPathFromIDListW(pidl: *const c_void, path: *mut u16) -> i32;
    }
    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoTaskMemFree(ptr: *mut c_void);
    }
    let title_w: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    let mut display = [0u16; 260];
    let info = BrowseInfoW {
        hwnd_owner: owner_hwnd as *mut c_void,
        pidl_root: std::ptr::null(),
        display_name: display.as_mut_ptr(),
        title: title_w.as_ptr(),
        flags: 0x0001 | 0x0040,
        callback: std::ptr::null(),
        l_param: 0,
        image: 0,
    };
    unsafe {
        let pidl = SHBrowseForFolderW(&info);
        if pidl.is_null() {
            return None;
        }
        let mut path = [0u16; 260];
        let ok = SHGetPathFromIDListW(pidl, path.as_mut_ptr()) != 0;
        CoTaskMemFree(pidl);
        if !ok {
            return None;
        }
        let len = path.iter().position(|&c| c == 0).unwrap_or(0);
        Some(PathBuf::from(String::from_utf16_lossy(&path[..len])))
    }
}

#[cfg(not(target_os = "windows"))]
pub fn pick_folder(_owner_hwnd: isize, _title: &str) -> Option<PathBuf> {
    None
}
