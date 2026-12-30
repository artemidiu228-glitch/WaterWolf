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


#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct QuickLink {
    pub name: String,
    pub url: String,
}

impl QuickLink {
    pub fn color(&self) -> [u8; 3] {
        color_for_url(&self.url)
    }
}

pub fn color_for_url(url: &str) -> [u8; 3] {
    let host = host_of(url).unwrap_or_default();
    if let Some(color) = known_color(&host) {
        return color;
    }
    const COLORS: [[u8; 3]; 8] = [
        [0x3d, 0x6f, 0xb5],
        [0x2f, 0x8a, 0x6e],
        [0x9a, 0x5a, 0xb5],
        [0xc0, 0x6a, 0x2e],
        [0x3a, 0x8a, 0xb0],
        [0xb0, 0x4a, 0x5a],
        [0x5a, 0x7a, 0x3a],
        [0x6a, 0x6a, 0x8a],
    ];
    let hash = host
        .bytes()
        .fold(0u32, |acc, byte| acc.wrapping_mul(31).wrapping_add(byte as u32));
    COLORS[(hash as usize) % COLORS.len()]
}

/// Normalizes a quick link entered in the editor: trims fields, adds
/// `https://` when the scheme is missing, accepts only http(s), and derives
/// a name from the host when left empty. Returns `None` for an invalid URL.
pub fn normalize_quick_link(name: &str, input: &str) -> Option<QuickLink> {
    let input = input.trim();
    if input.is_empty() {
        return None;
    }
    let candidate = if input.contains("://") {
        input.to_owned()
    } else {
        format!("https://{input}")
    };
    let parsed = url::Url::parse(&candidate).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let host = parsed.host_str()?;
    let name = name.trim();
    let name = if name.is_empty() {
        host.strip_prefix("www.").unwrap_or(host).to_owned()
    } else {
        name.to_owned()
    };
    Some(QuickLink {
        name,
        url: parsed.to_string(),
    })
}

fn known_color(host: &str) -> Option<[u8; 3]> {
    let host = host.strip_prefix("www.").unwrap_or(host);
    Some(match host {
        "wikipedia.org" => [0x3d, 0x4a, 0x63],
        "youtube.com" => [0xc0, 0x30, 0x30],
        "github.com" => [0x3a, 0x44, 0x56],
        "habr.com" => [0x2f, 0x7d, 0xb8],
        "reddit.com" => [0xd0, 0x48, 0x22],
        "duckduckgo.com" => [0xde, 0x58, 0x36],
        "rutracker.org" => [0x3a, 0x6e, 0xa5],
        "tiktok.com" => [0x25, 0x25, 0x28],
        "google.com" => [0x42, 0x85, 0xf4],
        "mail.google.com" => [0xea, 0x43, 0x35],
        "euroki.org" => [0x2e, 0x8b, 0x57],
        "myinstants.com" => [0xe0, 0x7a, 0x1f],
        "iloveimg.com" => [0x5a, 0x4a, 0xd6],
        _ => return None,
    })
}

/// Tiles shown on the start page when the profile has no `quick_links.json`.
pub fn default_quick_links() -> Vec<QuickLink> {
    [
        ("Wikipedia", "https://ru.wikipedia.org/"),
        ("YouTube", "https://www.youtube.com/"),
        ("GitHub", "https://github.com/"),
        ("Habr", "https://habr.com/ru/"),
        ("Reddit", "https://www.reddit.com/"),
        ("DuckDuckGo", "https://duckduckgo.com/"),
    ]
    .into_iter()
    .map(|(name, url)| QuickLink {
        name: name.to_owned(),
        url: url.to_owned(),
    })
    .collect()
}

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

fn is_quick_link_host(host: &str, quick_links: &[QuickLink]) -> bool {
    quick_links
        .iter()
        .filter_map(|link| host_of(&link.url))
        .any(|candidate| candidate == host)
}

pub struct StartIcons {
    textures: HashMap<String, egui::TextureHandle>,
    requested: HashSet<String>,
    host_textures: HashMap<String, egui::TextureHandle>,
    host_requested: HashSet<String>,
    host_fetches: usize,
    wallpaper: Option<egui::TextureHandle>,
    wallpaper_rx: Option<std::sync::mpsc::Receiver<egui::ColorImage>>,
    private_wallpapers: HashMap<usize, egui::TextureHandle>,
    private_rx: HashMap<usize, std::sync::mpsc::Receiver<egui::ColorImage>>,
    custom_wallpaper: Option<(String, egui::TextureHandle)>,
    custom_rx: Option<(String, std::sync::mpsc::Receiver<Option<egui::ColorImage>>)>,
    custom_failed: Option<String>,
    wake: egui::Context,
}

impl StartIcons {
    pub fn new(wake: egui::Context) -> Self {
        Self {
            textures: HashMap::new(),
            requested: HashSet::new(),
            host_textures: HashMap::new(),
            host_requested: HashSet::new(),
            host_fetches: 0,
            wallpaper: None,
            wallpaper_rx: None,
            private_wallpapers: HashMap::new(),
            private_rx: HashMap::new(),
            custom_wallpaper: None,
            custom_rx: None,
            custom_failed: None,
            wake,
        }
    }

    pub fn custom_wallpaper(&mut self, ctx: &egui::Context, path: &str) -> Option<egui::TextureHandle> {
        let path = path.trim();
        if path.is_empty() || path.eq_ignore_ascii_case("none") {
            return None;
        }
        if let Some((cached, texture)) = &self.custom_wallpaper {
            if cached == path {
                return Some(texture.clone());
            }
        }
        if self.custom_failed.as_deref() == Some(path) {
            return None;
        }
        if let Some((pending, rx)) = &self.custom_rx {
            if pending == path {
                match rx.try_recv() {
                    Ok(Some(image)) => {
                        let texture = ctx.load_texture(
                            format!("start-wallpaper-custom-{path}"),
                            image,
                            egui::TextureOptions::LINEAR,
                        );
                        self.custom_wallpaper = Some((path.to_owned(), texture.clone()));
                        self.custom_rx = None;
                        return Some(texture);
                    },
                    Ok(None) => {
                        self.custom_failed = Some(path.to_owned());
                        self.custom_rx = None;
                        return None;
                    },
                    Err(std::sync::mpsc::TryRecvError::Empty) => return None,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        self.custom_failed = Some(path.to_owned());
                        self.custom_rx = None;
                        return None;
                    },
                }
            } else {
                self.custom_rx = None;
            }
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.custom_rx = Some((path.to_owned(), rx));
        let wake = self.wake.clone();
        let owned = path.to_owned();
        let _ = std::thread::Builder::new()
            .name("custom-wallpaper-decode".into())
            .spawn(move || {
                let image = std::fs::read(&owned)
                    .ok()
                    .and_then(|bytes| image::load_from_memory(&bytes).ok())
                    .map(|decoded| {
                        let rgba = decoded.to_rgba8();
                        let (width, height) = (rgba.width() as usize, rgba.height() as usize);
                        egui::ColorImage::from_rgba_unmultiplied([width, height], rgba.as_raw())
                    });
                let _ = tx.send(image);
                wake.request_repaint();
            });
        None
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
                    wake.request_repaint();
                }
            });
        None
    }

    /// One of the secret private-window wallpapers. Loaded lazily on a
    /// background thread and cached per variant.
    pub fn private_wallpaper(&mut self, ctx: &egui::Context, variant: usize) -> Option<egui::TextureHandle> {
        let variant = variant % PRIVATE_WALLPAPERS.len();
        if let Some(texture) = self.private_wallpapers.get(&variant) {
            return Some(texture.clone());
        }
        if let Some(rx) = self.private_rx.get(&variant) {
            if let Ok(image) = rx.try_recv() {
                let texture = ctx.load_texture(
                    format!("start-wallpaper-private-{variant}"),
                    image,
                    egui::TextureOptions::LINEAR,
                );
                self.private_rx.remove(&variant);
                self.private_wallpapers.insert(variant, texture.clone());
                return Some(texture);
            }
            return None;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.private_rx.insert(variant, rx);
        let wake = self.wake.clone();
        let _ = std::thread::Builder::new()
            .name("private-wallpaper-decode".into())
            .spawn(move || {
                if let Some(image) = decode_private_wallpaper(variant) {
                    let _ = tx.send(image);
                    wake.request_repaint();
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
        link: &QuickLink,
    ) -> Option<egui::TextureHandle> {
        if let Some(texture) = self.textures.get(&link.url) {
            return Some(texture.clone());
        }
        let host = host_of(&link.url)?;
        if let Ok(bytes) = std::fs::read(cache_path(&host)) {
            if let Some(image) = decode_icon(&bytes) {
                let texture = ctx.load_texture(
                    format!("start-icon-{}", link.url),
                    image,
                    egui::TextureOptions::LINEAR,
                );
                self.textures.insert(link.url.clone(), texture.clone());
                return Some(texture);
            }
        }
        if self.requested.insert(link.url.clone()) {
            let wake = self.wake.clone();
            let _ = std::thread::Builder::new()
                .name("favicon-start".into())
                .spawn(move || {
                    if fetch_and_cache(&host) {
                        wake.request_repaint();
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
                        wake.request_repaint();
                    }
                });
        }
        None
    }

    /// Store a favicon that came from a page load for one of the quick links.
    pub fn remember(&mut self, page_url: &str, image: &egui::ColorImage, quick_links: &[QuickLink]) {
        let Some(host) = url::Url::parse(page_url)
            .ok()
            .and_then(|url| url.host_str().map(|host| host.to_ascii_lowercase()))
        else {
            return;
        };
        if !is_quick_link_host(&host, quick_links) || cache_path(&host).exists() {
            return;
        }
        let [width, height] = image.resolution();
        if width == 0 || height == 0 {
            return;
        }
        let Some(rgba) = image::RgbaImage::from_raw(width as u32, height as u32, image.as_raw().to_vec()) else {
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

pub fn decode_icon(bytes: &[u8]) -> Option<egui::ColorImage> {
    let decoded = image::load_from_memory(bytes).ok()?;
    let rgba = scale_down(decoded.to_rgba8());
    let (width, height) = (rgba.width() as usize, rgba.height() as usize);
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [width, height],
        rgba.as_raw(),
    ))
}

const WALLPAPER_JPEG: &[u8] = include_bytes!("../../../assets/wallpaper/wolves.jpg");
const PRIVATE_WALLPAPERS: [&[u8]; 3] = [
    include_bytes!("../../../assets/wallpaper/private-1.jpg"),
    include_bytes!("../../../assets/wallpaper/private-2.jpg"),
    include_bytes!("../../../assets/wallpaper/private-3.jpg"),
];

fn decode_jpeg_wallpaper(bytes: &[u8]) -> Option<egui::ColorImage> {
    let decoded = image::load_from_memory_with_format(bytes, image::ImageFormat::Jpeg)
        .ok()?
        .to_rgba8();
    let (width, height) = (decoded.width() as usize, decoded.height() as usize);
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [width, height],
        decoded.as_raw(),
    ))
}

fn decode_wallpaper() -> Option<egui::ColorImage> {
    decode_jpeg_wallpaper(WALLPAPER_JPEG)
}

fn decode_private_wallpaper(variant: usize) -> Option<egui::ColorImage> {
    decode_jpeg_wallpaper(PRIVATE_WALLPAPERS[variant % PRIVATE_WALLPAPERS.len()])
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
