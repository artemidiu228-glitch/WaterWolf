//! Real favicons for the start page quick links.
//!
//! Icons are cached as small PNGs in `%LOCALAPPDATA%\Waterwolf\favicons` and
//! fetched in the background from the site itself (`/favicon.ico`, then a few
//! common fallbacks). When a page favicon arrives for a quick-link host it is
//! stored as well, so the tile gets the real icon even if the site refuses
//! direct favicon requests.

use std::collections::{HashMap, HashSet};
use std::io::Cursor;
use std::path::PathBuf;

use winit::event_loop::EventLoopProxy;

use crate::app::UserEvent;

pub struct QuickLink {
    pub name: &'static str,
    pub url: &'static str,
    pub color: [u8; 3],
}

pub const QUICK_LINKS: [QuickLink; 6] = [
    QuickLink {
        name: "Wikipedia",
        url: "https://ru.wikipedia.org/",
        color: [0x3d, 0x4a, 0x63],
    },
    QuickLink {
        name: "YouTube",
        url: "https://www.youtube.com/",
        color: [0xc0, 0x30, 0x30],
    },
    QuickLink {
        name: "GitHub",
        url: "https://github.com/",
        color: [0x3a, 0x44, 0x56],
    },
    QuickLink {
        name: "Habr",
        url: "https://habr.com/ru/",
        color: [0x2f, 0x7d, 0xb8],
    },
    QuickLink {
        name: "Reddit",
        url: "https://www.reddit.com/",
        color: [0xd0, 0x48, 0x22],
    },
    QuickLink {
        name: "DuckDuckGo",
        url: "https://duckduckgo.com/",
        color: [0xde, 0x58, 0x36],
    },
];

/// Cached icons are scaled down to this size (sources smaller than this are
/// kept at their own size).
const ICON_SIZE: u32 = 48;

pub fn host_of(url: &str) -> Option<String> {
    url::Url::parse(url)
        .ok()
        .and_then(|url| url.host_str().map(|host| host.to_ascii_lowercase()))
}

fn cache_dir() -> PathBuf {
    let dir = crate::app::profile_dir().join("favicons");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn cache_path(host: &str) -> PathBuf {
    cache_dir().join(format!("{}.png", host.replace(':', "_")))
}

fn is_quick_link_host(host: &str) -> bool {
    QUICK_LINKS
        .iter()
        .filter_map(|link| host_of(link.url))
        .any(|candidate| candidate == host)
}

pub struct StartIcons {
    textures: HashMap<&'static str, egui::TextureHandle>,
    requested: HashSet<&'static str>,
    host_textures: HashMap<String, egui::TextureHandle>,
    host_requested: HashSet<String>,
    host_fetches: usize,
    wallpaper: Option<egui::TextureHandle>,
    wallpaper_rx: Option<std::sync::mpsc::Receiver<egui::ColorImage>>,
    wake: EventLoopProxy<UserEvent>,
}

impl StartIcons {
    pub fn new(wake: EventLoopProxy<UserEvent>) -> Self {
        Self {
            textures: HashMap::new(),
            requested: HashSet::new(),
            host_textures: HashMap::new(),
            host_requested: HashSet::new(),
            host_fetches: 0,
            wallpaper: None,
            wallpaper_rx: None,
            wake,
        }
    }

    /// Faint painting behind the start page. Decoded on a background thread so
    /// the first frame is not delayed; returns `None` until it is ready.
    pub fn wallpaper(&mut self, ctx: &egui::Context) -> Option<egui::TextureHandle> {
        if let Some(texture) = &self.wallpaper {
            return Some(texture.clone());
        }
        if let Some(rx) = &self.wallpaper_rx {
            if let Ok(image) = rx.try_recv() {
                let texture =
                    ctx.load_texture("start-wallpaper", image, egui::TextureOptions::LINEAR);
                self.wallpaper = Some(texture.clone());
                self.wallpaper_rx = None;
                return Some(texture);
            }
            return None;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.wallpaper_rx = Some(rx);
        let wake = self.wake.clone();
        let _ = std::thread::Builder::new()
            .name("wallpaper-decode".into())
            .spawn(move || {
                if let Some(image) = decode_wallpaper() {
                    let _ = tx.send(image);
                    let _ = wake.send_event(UserEvent::Repaint);
                }
            });
        None
    }

    /// Texture of a quick link icon: from memory, from the disk cache, or
    /// fetched in the background (the event loop is woken up once the icon is
    /// cached, so the next frame picks it up).
    pub fn texture(
        &mut self,
        ctx: &egui::Context,
        link: &'static QuickLink,
    ) -> Option<egui::TextureHandle> {
        if let Some(texture) = self.textures.get(link.name) {
            return Some(texture.clone());
        }
        let host = host_of(link.url)?;
        if let Ok(bytes) = std::fs::read(cache_path(&host)) {
            if let Some(image) = decode_icon(&bytes) {
                let texture = ctx.load_texture(
                    format!("start-icon-{}", link.name),
                    image,
                    egui::TextureOptions::LINEAR,
                );
                self.textures.insert(link.name, texture.clone());
                return Some(texture);
            }
        }
        if self.requested.insert(link.name) {
            let wake = self.wake.clone();
            let _ = std::thread::Builder::new()
                .name(format!("favicon-{}", link.name))
                .spawn(move || {
                    if fetch_and_cache(&host) {
                        let _ = wake.send_event(UserEvent::Repaint);
                    }
                });
        }
        None
    }

    /// Favicon of an arbitrary site host (history, bookmarks, downloads
    /// pages): from memory, the disk cache, or fetched in the background.
    /// Only a limited number of network requests is made per session.
    pub fn host_icon(&mut self, ctx: &egui::Context, host: &str) -> Option<egui::TextureHandle> {
        if let Some(texture) = self.host_textures.get(host) {
            return Some(texture.clone());
        }
        if let Ok(bytes) = std::fs::read(cache_path(host)) {
            if let Some(image) = decode_icon(&bytes) {
                let texture = ctx.load_texture(
                    format!("site-icon-{host}"),
                    image,
                    egui::TextureOptions::LINEAR,
                );
                self.host_textures.insert(host.to_owned(), texture.clone());
                return Some(texture);
            }
        }
        if !self.host_requested.contains(host) && self.host_fetches < 32 {
            self.host_requested.insert(host.to_owned());
            self.host_fetches += 1;
            let host_owned = host.to_owned();
            let wake = self.wake.clone();
            let _ = std::thread::Builder::new()
                .name("favicon-site".into())
                .spawn(move || {
                    if fetch_and_cache(&host_owned) {
                        let _ = wake.send_event(UserEvent::Repaint);
                    }
                });
        }
        None
    }

    /// Store a favicon that came from a page load for one of the quick links.
    pub fn remember(&mut self, page_url: &str, image: &servo::Image) {
        let Some(host) = url::Url::parse(page_url)
            .ok()
            .and_then(|url| url.host_str().map(|host| host.to_ascii_lowercase()))
        else {
            return;
        };
        if !is_quick_link_host(&host) || cache_path(&host).exists() {
            return;
        }
        let Some(rgba) = image_to_rgba(image) else {
            return;
        };
        if let Some(png) = encode_png(&rgba) {
            let path = cache_path(&host);
            let tmp = path.with_extension("png.tmp");
            if std::fs::write(&tmp, png).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
        }
    }
}

fn image_to_rgba(image: &servo::Image) -> Option<image::RgbaImage> {
    use servo::PixelFormat;
    let width = image.width;
    let height = image.height;
    if width == 0 || height == 0 {
        return None;
    }
    let data: Vec<u8> = match image.format {
        PixelFormat::RGBA8 => image.unmultiply_data(),
        PixelFormat::BGRA8 => image
            .data()
            .chunks_exact(4)
            .flat_map(|pixel| [pixel[2], pixel[1], pixel[0], pixel[3]])
            .collect(),
        PixelFormat::RGB8 => image
            .data()
            .chunks_exact(3)
            .flat_map(|pixel| [pixel[0], pixel[1], pixel[2], 255])
            .collect(),
        _ => return None,
    };
    let raw = image::RgbaImage::from_raw(width, height, data)?;
    Some(scale_down(raw))
}

fn scale_down(source: image::RgbaImage) -> image::RgbaImage {
    let width = source.width();
    let height = source.height();
    let target = width.min(height).min(ICON_SIZE);
    if target == 0 || (width == target && height == target) {
        return source;
    }
    let scale = target as f32 / width.max(height) as f32;
    let new_w = ((width as f32 * scale).round() as u32).max(1);
    let new_h = ((height as f32 * scale).round() as u32).max(1);
    image::imageops::resize(&source, new_w, new_h, image::imageops::FilterType::Lanczos3)
}

fn decode_icon(bytes: &[u8]) -> Option<egui::ColorImage> {
    let decoded = image::load_from_memory(bytes).ok()?;
    let rgba = scale_down(decoded.to_rgba8());
    let (width, height) = (rgba.width() as usize, rgba.height() as usize);
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [width, height],
        rgba.as_raw(),
    ))
}

const WALLPAPER_JPEG: &[u8] = include_bytes!("../../../assets/wallpaper/wolves.jpg");

fn decode_wallpaper() -> Option<egui::ColorImage> {
    let decoded = image::load_from_memory_with_format(WALLPAPER_JPEG, image::ImageFormat::Jpeg)
        .ok()?
        .to_rgba8();
    let (width, height) = (decoded.width() as usize, decoded.height() as usize);
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [width, height],
        decoded.as_raw(),
    ))
}

fn encode_png(image: &image::RgbaImage) -> Option<Vec<u8>> {
    let mut buffer = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image.clone())
        .write_to(&mut buffer, image::ImageFormat::Png)
        .ok()?;
    Some(buffer.into_inner())
}

fn fetch_and_cache(host: &str) -> bool {
    for path in ["/favicon.ico", "/favicon.png", "/apple-touch-icon.png"] {
        let Some(bytes) = http_get(host, path) else {
            continue;
        };
        let Some(decoded) = image::load_from_memory(&bytes).ok() else {
            continue;
        };
        let rgba = scale_down(decoded.to_rgba8());
        let Some(png) = encode_png(&rgba) else {
            continue;
        };
        let target = cache_path(host);
        let tmp = target.with_extension("png.tmp");
        if std::fs::write(&tmp, png).is_ok() && std::fs::rename(&tmp, &target).is_ok() {
            return true;
        }
    }
    false
}

#[cfg(target_os = "windows")]
fn http_get(host: &str, path: &str) -> Option<Vec<u8>> {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    #[link(name = "winhttp")]
    unsafe extern "system" {
        fn WinHttpOpen(
            agent: *const u16,
            access_type: u32,
            proxy_name: *const u16,
            proxy_bypass: *const u16,
            flags: u32,
        ) -> *mut c_void;
        fn WinHttpConnect(
            session: *mut c_void,
            server: *const u16,
            port: u16,
            reserved: u32,
        ) -> *mut c_void;
        fn WinHttpOpenRequest(
            connect: *mut c_void,
            verb: *const u16,
            object: *const u16,
            version: *const u16,
            referrer: *const u16,
            accept_types: *const *const u16,
            flags: u32,
        ) -> *mut c_void;
        fn WinHttpSetTimeouts(
            handle: *mut c_void,
            resolve: i32,
            connect: i32,
            send: i32,
            receive: i32,
        ) -> i32;
        fn WinHttpSendRequest(
            request: *mut c_void,
            headers: *const u16,
            headers_length: u32,
            optional: *mut c_void,
            optional_length: u32,
            total_length: u32,
            context: usize,
        ) -> i32;
        fn WinHttpReceiveResponse(request: *mut c_void, reserved: *mut c_void) -> i32;
        fn WinHttpQueryHeaders(
            request: *mut c_void,
            info_level: u32,
            name: *const u16,
            buffer: *mut c_void,
            buffer_length: *mut u32,
            index: *mut u32,
        ) -> i32;
        fn WinHttpQueryDataAvailable(request: *mut c_void, available: *mut u32) -> i32;
        fn WinHttpReadData(
            request: *mut c_void,
            buffer: *mut c_void,
            to_read: u32,
            read: *mut u32,
        ) -> i32;
        fn WinHttpCloseHandle(handle: *mut c_void) -> i32;
    }

    const WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY: u32 = 4;
    const WINHTTP_FLAG_SECURE: u32 = 0x0080_0000;
    const WINHTTP_QUERY_STATUS_CODE: u32 = 19;
    const WINHTTP_QUERY_FLAG_NUMBER: u32 = 0x2000_0000;
    const MAX_ICON_BYTES: usize = 512 * 1024;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    let agent = wide("Mozilla/5.0 (Windows NT 10.0; Win64; x64) Waterwolf/0.1");
    let host_w = wide(host);
    let verb = wide("GET");
    let object = wide(path);

    unsafe {
        let mut session = WinHttpOpen(
            agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        );
        if session.is_null() {
            session = WinHttpOpen(agent.as_ptr(), 0, null(), null(), 0);
        }
        if session.is_null() {
            return None;
        }
        WinHttpSetTimeouts(session, 3000, 3000, 5000, 5000);
        let connect = WinHttpConnect(session, host_w.as_ptr(), 443, 0);
        if connect.is_null() {
            WinHttpCloseHandle(session);
            return None;
        }
        let request = WinHttpOpenRequest(
            connect,
            verb.as_ptr(),
            object.as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        );
        if request.is_null() {
            WinHttpCloseHandle(connect);
            WinHttpCloseHandle(session);
            return None;
        }
        let mut body: Option<Vec<u8>> = None;
        let sent = WinHttpSendRequest(request, null(), 0, null_mut(), 0, 0, 0) != 0
            && WinHttpReceiveResponse(request, null_mut()) != 0;
        if sent {
            let mut status: u32 = 0;
            let mut status_len: u32 = std::mem::size_of::<u32>() as u32;
            let queried = WinHttpQueryHeaders(
                request,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                null(),
                (&mut status as *mut u32).cast(),
                &mut status_len,
                null_mut(),
            ) != 0;
            if queried && (200..300).contains(&status) {
                let mut data = Vec::new();
                loop {
                    let mut available: u32 = 0;
                    if WinHttpQueryDataAvailable(request, &mut available) == 0 || available == 0 {
                        break;
                    }
                    let mut chunk = vec![0u8; available.min(64 * 1024) as usize];
                    let mut read: u32 = 0;
                    if WinHttpReadData(
                        request,
                        chunk.as_mut_ptr().cast(),
                        chunk.len() as u32,
                        &mut read,
                    ) == 0
                        || read == 0
                    {
                        break;
                    }
                    data.extend_from_slice(&chunk[..read as usize]);
                    if data.len() > MAX_ICON_BYTES {
                        data.clear();
                        break;
                    }
                }
                if !data.is_empty() {
                    body = Some(data);
                }
            }
        }
        WinHttpCloseHandle(request);
        WinHttpCloseHandle(connect);
        WinHttpCloseHandle(session);
        body
    }
}

#[cfg(not(target_os = "windows"))]
fn http_get(_host: &str, _path: &str) -> Option<Vec<u8>> {
    None
}
