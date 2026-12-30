//! WKWebView (macOS) pages hosted below the egui chrome.
//!
//! The page API mirrors the Windows WebView2 module so the engine and UI stay
//! platform-neutral. WebKit handles HTML/JS/media; the egui shell draws tabs,
//! omnibox, menus, library and settings.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use eframe::egui;
use wry::dpi::{LogicalPosition, LogicalSize};
use wry::{
    PageLoadEvent, Rect, WebView, WebViewBuilder, WebViewExtMacOS as _, NewWindowResponse,
};

use crate::engine::Action;

pub type WebQueue = Arc<Mutex<Vec<WebEvent>>>;
pub type Environment = ();

const MAC_USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15";

#[derive(Clone, Debug, Default)]
pub struct DownloadConfig {
    pub ask_where: bool,
    pub folder: String,
    pub queue_paused: bool,
    pub schedule_start: String,
    pub safe_browsing: bool,
    pub site_exceptions: Vec<crate::settings::SiteException>,
}

#[derive(Clone, Debug, Default)]
#[allow(dead_code)]
pub struct CookieInfo {
    pub name: String,
    pub value: String,
    pub domain: String,
    pub path: String,
    pub secure: bool,
    pub http_only: bool,
    pub session: bool,
    pub expires: f64,
    pub same_site: String,
    pub partition_key: String,
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub enum WebEvent {
    Title(u64, String),
    Url(u64, String),
    LoadStarted(u64, String),
    LoadFinished(u64, String, bool),
    History(u64, bool, bool),
    Favicon(u64, Vec<u8>),
    NewWindow(u64, String),
    Fullscreen(u64, bool),
    Status(u64, Option<String>),
    Focus(u64, bool),
    Accelerator(u64, Action),
    FindResult(u64, String),
    SiteDataCleared,
    DownloadStarted(String, String, String),
    DownloadProgress(String, u64, u64),
    DownloadCompleted(String, bool),
    IpcMessage(u64, String),
    Notice(String),
    UpdateChecked(std::result::Result<Option<crate::updater::UpdateInfo>, String>),
    FilterUpdated(std::result::Result<usize, String>),
    AudioState(u64, bool),
    PermissionRequested {
        tab_id: u64,
        request_id: u64,
        host: String,
        kind: String,
    },
    Cookies(u64, String, Vec<CookieInfo>),
    PageSource(u64, String),
    SearchSuggestions(String, Vec<String>),
    BreachChecked(String, std::result::Result<usize, String>),
    SafeBrowsingResult {
        url: String,
        host: String,
        bad: bool,
    },
    SafeBrowsingBlocked {
        tab_id: u64,
        url: String,
        host: String,
        matched: String,
    },
    SafeBrowsingUpdated(std::result::Result<usize, String>),
    CookiesAll(Vec<CookieInfo>),
    TabPreview(u64, Vec<u8>),
    PasskeysSnapshot(Vec<crate::passkeys::PasskeyCredential>),
    ExtensionLoaded {
        folder: String,
        id: String,
        name: String,
        ok: bool,
        message: String,
    },
    ExtensionsChanged(String),
    ExtensionsReload(String),
    OpenSearchImported(std::result::Result<crate::settings::SearchEngineDef, String>),
    TranslationDone(
        u64,
        std::result::Result<(Vec<String>, Vec<String>, String), String>,
    ),
    EmailBreachChecked(String, std::result::Result<Vec<String>, String>),
    ExtensionUpdatesChecked(std::result::Result<Vec<String>, String>),
    UserScriptUpdatesChecked(std::result::Result<Vec<String>, String>),
}

fn cookie_info(cookie: &wry::cookie::Cookie<'_>) -> CookieInfo {
    let mut session = true;
    let mut expires = 0.0;
    if let Some(expiration) = cookie.expires() {
        if let wry::cookie::Expiration::DateTime(datetime) = expiration {
            session = false;
            expires = datetime.unix_timestamp() as f64;
        }
    }
    let same_site = match cookie.same_site() {
        Some(wry::cookie::SameSite::Strict) => "Strict",
        Some(wry::cookie::SameSite::Lax) => "Lax",
        Some(wry::cookie::SameSite::None) => "None",
        None => "",
    }
    .to_owned();
    CookieInfo {
        name: cookie.name().to_owned(),
        value: cookie.value().to_owned(),
        domain: cookie.domain().unwrap_or("").to_owned(),
        path: cookie.path().unwrap_or("/").to_owned(),
        secure: cookie.secure().unwrap_or(false),
        http_only: cookie.http_only().unwrap_or(false),
        session,
        expires,
        same_site,
        partition_key: String::new(),
    }
}

fn cookie_from_json(params: &serde_json::Value) -> std::result::Result<wry::cookie::Cookie<'static>, String> {
    let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
    if name.is_empty() {
        return Err("не указано имя cookie".to_owned());
    }
    let value = params.get("value").and_then(|v| v.as_str()).unwrap_or("").to_owned();
    let mut builder = wry::cookie::Cookie::build((name.to_owned(), value));
    let domain = params
        .get("domain")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            params
                .get("url")
                .and_then(|v| v.as_str())
                .and_then(|url| url::Url::parse(url).ok())
                .and_then(|url| url.host_str().map(str::to_owned))
        });
    if let Some(domain) = domain {
        builder = builder.domain(domain);
    }
    let path = params
        .get("path")
        .and_then(|v| v.as_str())
        .filter(|value| !value.is_empty())
        .unwrap_or("/")
        .to_owned();
    builder = builder.path(path);
    if params.get("secure").and_then(|v| v.as_bool()).unwrap_or(false) {
        builder = builder.secure(true);
    }
    if params.get("httpOnly").and_then(|v| v.as_bool()).unwrap_or(false) {
        builder = builder.http_only(true);
    }
    if let Some(expires) = params.get("expires").and_then(|v| v.as_f64()) {
        if expires > 0.0 {
            if let Ok(datetime) = wry::cookie::time::OffsetDateTime::from_unix_timestamp(expires as i64) {
                builder = builder.expires(wry::cookie::Expiration::DateTime(datetime));
            }
        }
    }
    if let Some(same_site) = params.get("sameSite").and_then(|v| v.as_str()) {
        match same_site.to_ascii_lowercase().as_str() {
            "strict" => builder = builder.same_site(wry::cookie::SameSite::Strict),
            "lax" => builder = builder.same_site(wry::cookie::SameSite::Lax),
            "none" => builder = builder.same_site(wry::cookie::SameSite::None),
            _ => {},
        }
    }
    Ok(builder.build())
}

pub fn sync_permission_store(_store: &crate::permissions::PermissionStore) {}

pub fn set_permission_decision(_host: &str, _kind: &str, _allow: bool) {}

pub fn complete_permission(_request_id: u64, _allow: bool) {}

pub fn push(queue: &WebQueue, event: WebEvent, ctx: &egui::Context) {
    if std::env::var_os("WATERWOLF_DEBUG_WEB").is_some() {
        static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        let elapsed = START.get_or_init(std::time::Instant::now).elapsed().as_millis();
        eprintln!("[web] {elapsed:>6}ms {event:?}");
    }
    if let Ok(mut list) = queue.lock() {
        list.push(event);
    }
    ctx.request_repaint();
}

const MAC_SHORTCUT_SCRIPT: &str = r#"(function () {
  if (window.top !== window) return;
  document.addEventListener('keydown', function (e) {
    var cmd = e.metaKey || e.ctrlKey;
    if (!cmd) return;
    var k = (e.key || '').toLowerCase();
    var shift = e.shiftKey;
    var action = '';
    if (e.metaKey) {
      if (k === 't' && shift) action = 'restore-tab';
      else if (k === 't') action = 'new-tab';
      else if (k === 'w') action = 'close-tab';
      else if (k === 'r') action = 'reload';
      else if (k === 'l') action = 'focus-address';
      else if (k === 'f') action = 'find';
      else if (k === 'p' && shift) action = 'new-private';
      else if (k === 'p') action = 'print';
      else if (k === 's' && shift) action = 'screenshot';
      else if (k === 'i' && shift) action = 'devtools';
      else if (k === 'd') action = 'bookmark';
      else if (k === 'j') action = 'downloads';
      else if (k === 'o' && shift) action = 'bookmarks';
      else if (k === 'q') action = 'quit';
      else if (k === '[') action = 'back';
      else if (k === ']') action = 'forward';
      else if (k === '=' || k === '+') action = 'zoom-in';
      else if (k === '-') action = 'zoom-out';
      else if (k === '0') action = 'zoom-reset';
      else if (k >= '1' && k <= '9') action = 'activate-' + k;
    } else if (e.ctrlKey) {
      if (k === 'tab') action = shift ? 'prev-tab' : 'next-tab';
      else if (k === 'p' && shift) action = 'new-private';
      else if (k === 'f') action = 'find';
    }
    if (action) {
      e.preventDefault();
      e.stopPropagation();
      try { window.chrome.webview.postMessage(JSON.stringify({ ww: 'shortcut', action: action })); } catch (_) {}
    }
  }, true);
})();
"#;

const CHROME_WEBVIEW_SHIM: &str = r#"(function () {
  try {
    if (!window.chrome) window.chrome = {};
    if (!window.chrome.webview) {
      window.chrome.webview = {
        postMessage: function (message) {
          try { window.ipc.postMessage(String(message)); } catch (_) {}
        }
      };
    }
  } catch (_) {}
})();
"#;

pub struct Page {
    pub tab_id: u64,
    pub webview: WebView,
    pub zoom: Cell<f64>,
    visible: Cell<bool>,
    last_rect: RefCell<Option<egui::Rect>>,
}

impl Page {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        parent: &winit::window::Window,
        web_context: &mut wry::WebContext,
        url: &str,
        tab_id: u64,
        queue: WebQueue,
        ctx: egui::Context,
        settings: &crate::settings::Settings,
        _environment: Option<&Environment>,
        download_config: Arc<Mutex<DownloadConfig>>,
        private: bool,
    ) -> std::result::Result<Rc<Self>, String> {
        let mut script = String::new();
        script.push_str(CHROME_WEBVIEW_SHIM);
        script.push('\n');
        script.push_str(MAC_SHORTCUT_SCRIPT);
        script.push('\n');
        script.push_str(&crate::compat::document_start_script(settings));
        script.push('\n');
        script.push_str(&crate::compat::dynamic_script(settings));
        script.push('\n');

        let q_title = queue.clone();
        let ctx_title = ctx.clone();
        let q_load = queue.clone();
        let ctx_load = ctx.clone();
        let q_new = queue.clone();
        let ctx_new = ctx.clone();
        let q_ipc = queue.clone();
        let ctx_ipc = ctx.clone();
        let q_dl_start = queue.clone();
        let ctx_dl_start = ctx.clone();
        let q_dl_done = queue.clone();
        let ctx_dl_done = ctx.clone();
        let dl_config = download_config.clone();

        let mut builder = WebViewBuilder::new_with_web_context(web_context)
            .with_url("about:blank")
            .with_visible(false)
            .with_focused(false)
            .with_autoplay(true)
            .with_devtools(true)
            .with_accept_first_mouse(true)
            .with_user_agent(MAC_USER_AGENT)
            .with_background_color((0x12, 0x15, 0x1d, 255))
            .with_incognito(private)
            .with_initialization_script_for_main_only(script, false)
            .with_document_title_changed_handler(move |title| {
                push(&q_title, WebEvent::Title(tab_id, title), &ctx_title);
            })
            .with_navigation_handler(|_uri| true)
            .with_on_page_load_handler(move |event, uri| match event {
                PageLoadEvent::Started => {
                    push(&q_load, WebEvent::LoadStarted(tab_id, uri), &ctx_load);
                },
                PageLoadEvent::Finished => {
                    push(&q_load, WebEvent::LoadFinished(tab_id, uri, true), &ctx_load);
                },
            })
            .with_new_window_req_handler(move |uri, _features| {
                push(&q_new, WebEvent::NewWindow(tab_id, uri), &ctx_new);
                NewWindowResponse::Deny
            })
            .with_ipc_handler(move |request: wry::http::Request<String>| {
                let text = request.body().clone();
                if std::env::var_os("WATERWOLF_DEBUG_JS").is_some() {
                    for line in text.lines() {
                        eprintln!("js {line}");
                    }
                }
                if !text.starts_with("wwlog ") {
                    push(&q_ipc, WebEvent::IpcMessage(tab_id, text), &ctx_ipc);
                }
            })
            .with_download_started_handler(move |uri, path| {
                let folder = dl_config
                    .lock()
                    .ok()
                    .map(|config| config.folder.clone())
                    .unwrap_or_default();
                if !folder.trim().is_empty() {
                    let name = path
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "download".to_owned());
                    *path = std::path::PathBuf::from(folder.trim()).join(name);
                }
                if let Some(parent) = path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                push(
                    &q_dl_start,
                    WebEvent::DownloadStarted(uri, path.to_string_lossy().into_owned(), String::new()),
                    &ctx_dl_start,
                );
                true
            })
            .with_download_completed_handler(move |uri, _path, success| {
                push(&q_dl_done, WebEvent::DownloadCompleted(uri, success), &ctx_dl_done);
            });
        if !settings.javascript_enabled {
            builder = builder.with_javascript_disabled();
        }
        let webview = builder
            .build_as_child(parent)
            .map_err(|err| format!("WKWebView: {err}"))?;
        let page = Rc::new(Self {
            tab_id,
            webview,
            zoom: Cell::new(1.0),
            visible: Cell::new(false),
            last_rect: RefCell::new(None),
        });
        if url != "about:blank" {
            page.load(url);
        }
        Ok(page)
    }

    pub fn update_dynamic_script(
        self: &Rc<Self>,
        settings: &crate::settings::Settings,
        load_after: Option<String>,
    ) {
        let runtime = crate::compat::dynamic_runtime_script(settings);
        self.eval(&runtime);
        if let Some(url) = load_after {
            self.load(&url);
        }
    }

    pub fn apply_settings(self: &Rc<Self>, settings: &crate::settings::Settings) {
        self.update_dynamic_script(settings, None);
    }

    pub fn open_devtools(&self) {
        self.webview.open_devtools();
    }

    pub fn print_page(&self) {
        let _ = self.webview.print();
    }

    pub fn print_to_pdf(&self, path: &str, queue: WebQueue, ctx: egui::Context) {
        use objc2::MainThreadMarker;
        use objc2_foundation::{NSData, NSError, NSString};
        use objc2_web_kit::WKPDFConfiguration;

        let path_text = path.to_owned();
        let Some(mtm) = MainThreadMarker::new() else {
            push(
                &queue,
                WebEvent::Notice("Не удалось сохранить PDF".to_owned()),
                &ctx,
            );
            return;
        };
        let wk = self.webview.webview();
        let config = unsafe { WKPDFConfiguration::new(mtm) };
        let path_cb = path_text.clone();
        let queue_cb = queue.clone();
        let ctx_cb = ctx.clone();
        let handler = block2::RcBlock::new(move |data: *mut NSData, _err: *mut NSError| {
            let ok = if data.is_null() {
                false
            } else {
                let data = unsafe { &*data };
                data.writeToFile_atomically(&NSString::from_str(&path_cb), true)
            };
            let message = if ok {
                format!("PDF сохранён: {path_text}")
            } else {
                "Не удалось сохранить PDF".to_owned()
            };
            push(&queue_cb, WebEvent::Notice(message), &ctx_cb);
        });
        unsafe {
            wk.createPDFWithConfiguration_completionHandler(Some(&config), &handler);
        }
    }

    pub fn capture_screenshot(&self, path: &str, queue: WebQueue, ctx: egui::Context) {
        use objc2::rc::Retained;
        use objc2::runtime::AnyObject;
        use objc2::MainThreadMarker;
        use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSImage};
        use objc2_foundation::{NSDictionary, NSError, NSString};
        use objc2_web_kit::WKSnapshotConfiguration;

        let path_text = path.to_owned();
        let Some(mtm) = MainThreadMarker::new() else {
            push(
                &queue,
                WebEvent::Notice("Не удалось сохранить скриншот".to_owned()),
                &ctx,
            );
            return;
        };
        let wk = self.webview.webview();
        let config = unsafe { WKSnapshotConfiguration::new(mtm) };
        let path_cb = path_text.clone();
        let queue_cb = queue.clone();
        let ctx_cb = ctx.clone();
        let handler = block2::RcBlock::new(move |image: *mut NSImage, _err: *mut NSError| {
            let mut ok = false;
            if !image.is_null() {
                let image = unsafe { &*image };
                if let Some(tiff) = image.TIFFRepresentation() {
                    if let Some(rep) = NSBitmapImageRep::imageRepWithData(&tiff) {
                        let props: Retained<NSDictionary<_, AnyObject>> = NSDictionary::new();
                        let png = unsafe {
                            rep.representationUsingType_properties(
                                NSBitmapImageFileType::PNG,
                                &props,
                            )
                        };
                        if let Some(png) = png {
                            ok = png.writeToFile_atomically(&NSString::from_str(&path_cb), true);
                        }
                    }
                }
            }
            let message = if ok {
                format!("Скриншот сохранён: {path_text}")
            } else {
                "Не удалось сохранить скриншот".to_owned()
            };
            push(&queue_cb, WebEvent::Notice(message), &ctx_cb);
        });
        unsafe {
            wk.takeSnapshotWithConfiguration_completionHandler(Some(&config), &handler);
        }
    }

    pub fn set_muted(&self, _muted: bool) {}

    pub fn add_browser_extension(&self, _path: &str, _queue: WebQueue, _ctx: egui::Context) -> bool {
        false
    }

    pub fn fetch_source(&self, _queue: WebQueue, _ctx: egui::Context) {}

    pub fn save_page(&self, _path: &str, _mhtml: bool, _queue: WebQueue, _ctx: egui::Context) {}

    pub fn hard_reload(&self) {
        self.reload();
    }

    pub fn fetch_cookies(&self, uri: &str, queue: WebQueue, ctx: egui::Context) {
        let cookies = self
            .webview
            .cookies_for_url(uri)
            .map(|list| list.iter().map(cookie_info).collect::<Vec<_>>())
            .unwrap_or_default();
        push(&queue, WebEvent::Cookies(self.tab_id, uri.to_owned(), cookies), &ctx);
    }

    pub fn delete_cookie(&self, name: &str, uri: &str) -> bool {
        let Ok(list) = self.webview.cookies_for_url(uri) else {
            return false;
        };
        let mut removed = false;
        for cookie in list {
            if cookie.name() == name && self.webview.delete_cookie(&cookie).is_ok() {
                removed = true;
            }
        }
        removed
    }

    pub fn delete_cookies_for_uri(&self, uri: &str) {
        if let Ok(list) = self.webview.cookies_for_url(uri) {
            for cookie in list {
                let _ = self.webview.delete_cookie(&cookie);
            }
        }
    }

    pub fn delete_all_cookies(&self) -> bool {
        let Ok(list) = self.webview.cookies() else {
            return false;
        };
        let mut ok = true;
        for cookie in list {
            if self.webview.delete_cookie(&cookie).is_err() {
                ok = false;
            }
        }
        ok
    }

    pub fn fetch_all_cookies(&self, queue: WebQueue, ctx: egui::Context) {
        match self.webview.cookies() {
            Ok(list) => {
                let cookies = list.iter().map(cookie_info).collect::<Vec<_>>();
                push(&queue, WebEvent::CookiesAll(cookies), &ctx);
            },
            Err(err) => {
                push(&queue, WebEvent::Notice(format!("Не удалось получить cookie: {err}")), &ctx);
            },
        }
    }

    pub fn set_cookie_json(&self, params: &serde_json::Value, queue: WebQueue, ctx: egui::Context) {
        let message = match cookie_from_json(params) {
            Ok(cookie) => match self.webview.set_cookie(&cookie) {
                Ok(()) => "Cookie сохранено".to_owned(),
                Err(err) => format!("Не удалось сохранить cookie: {err}"),
            },
            Err(err) => format!("Не удалось сохранить cookie: {err}"),
        };
        push(&queue, WebEvent::Notice(message), &ctx);
    }

    pub fn delete_cookie_json(&self, params: &serde_json::Value, queue: WebQueue, ctx: egui::Context) {
        match cookie_from_json(params) {
            Ok(cookie) => {
                if let Err(err) = self.webview.delete_cookie(&cookie) {
                    push(&queue, WebEvent::Notice(format!("Не удалось удалить cookie: {err}")), &ctx);
                }
            },
            Err(err) => {
                push(&queue, WebEvent::Notice(format!("Не удалось удалить cookie: {err}")), &ctx);
            },
        }
    }

    pub fn clear_site_data_for_host(&self, host: &str, queue: WebQueue, ctx: egui::Context) {
        let host = crate::permissions::normalize_host(host);
        if !host.is_empty() {
            if let Ok(list) = self.webview.cookies() {
                for cookie in list {
                    let domain = cookie.domain().unwrap_or("").trim_start_matches('.').to_ascii_lowercase();
                    if domain == host || domain.ends_with(&format!(".{host}")) {
                        let _ = self.webview.delete_cookie(&cookie);
                    }
                }
            }
            self.eval("try{localStorage.clear();sessionStorage.clear();}catch(e){}");
        }
        push(&queue, WebEvent::SiteDataCleared, &ctx);
    }

    pub fn pause_download(&self, _url: &str, _pause: bool) {}

    pub fn eval(&self, script: &str) {
        let _ = self.webview.evaluate_script(script);
    }

    pub fn eval_with_gesture(&self, expression: &str) {
        self.eval(expression);
    }

    pub fn cdp_eval_json(
        &self,
        expression: &str,
        callback: impl FnOnce(std::result::Result<serde_json::Value, String>) + 'static,
    ) {
        use objc2::runtime::AnyObject;
        use objc2_foundation::{NSString, NSError};
        let wrapped = format!(
            "(function(){{try{{var __v=({expression});return JSON.stringify(__v===undefined?null:__v);}}catch(e){{return JSON.stringify({{__wwError:String(e&&e.message?e.message:e)}});}}}})()"
        );
        let slot = std::cell::RefCell::new(Some(callback));
        let handler = block2::RcBlock::new(move |value: *mut AnyObject, error: *mut NSError| {
            let Some(callback) = slot.borrow_mut().take() else {
                return;
            };
            if !error.is_null() {
                callback(Err("ошибка JavaScript".to_owned()));
                return;
            }
            if value.is_null() {
                callback(Ok(serde_json::Value::Null));
                return;
            }
            let text = unsafe { (&*(value as *const NSString)).to_string() };
            match serde_json::from_str::<serde_json::Value>(&text) {
                Ok(parsed) => {
                    if let Some(err) = parsed.get("__wwError").and_then(|v| v.as_str()) {
                        callback(Err(err.to_owned()));
                    } else {
                        callback(Ok(parsed));
                    }
                },
                Err(_) => callback(Ok(serde_json::Value::Null)),
            }
        });
        let wk = self.webview.webview();
        unsafe {
            wk.evaluateJavaScript_completionHandler(&NSString::from_str(&wrapped), Some(&handler));
        }
    }

    pub fn has_download(&self, _url: &str) -> bool {
        false
    }

    pub fn capture_tab_preview(&self, queue: WebQueue, ctx: egui::Context) {
        use objc2::rc::Retained;
        use objc2::runtime::AnyObject;
        use objc2::MainThreadMarker;
        use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSImage};
        use objc2_foundation::{NSDictionary, NSError};
        use objc2_web_kit::WKSnapshotConfiguration;

        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let wk = self.webview.webview();
        let config = unsafe { WKSnapshotConfiguration::new(mtm) };
        let tab_id = self.tab_id;
        let queue_cb = queue.clone();
        let ctx_cb = ctx.clone();
        let handler = block2::RcBlock::new(move |image: *mut NSImage, _err: *mut NSError| {
            let mut bytes = Vec::new();
            if !image.is_null() {
                let image = unsafe { &*image };
                if let Some(tiff) = image.TIFFRepresentation() {
                    if let Some(rep) = NSBitmapImageRep::imageRepWithData(&tiff) {
                        let props: Retained<NSDictionary<_, AnyObject>> = NSDictionary::new();
                        let png = unsafe {
                            rep.representationUsingType_properties(
                                NSBitmapImageFileType::PNG,
                                &props,
                            )
                        };
                        if let Some(png) = png {
                            bytes = png.to_vec();
                        }
                    }
                }
            }
            if !bytes.is_empty() {
                push(&queue_cb, WebEvent::TabPreview(tab_id, bytes), &ctx_cb);
            }
        });
        unsafe {
            wk.takeSnapshotWithConfiguration_completionHandler(Some(&config), &handler);
        }
    }

    pub fn set_browser_extension_enabled(
        &self,
        _id: &str,
        _enabled: bool,
        _queue: WebQueue,
        _ctx: egui::Context,
    ) -> bool {
        false
    }

    pub fn remove_browser_extension(&self, _id: &str, _queue: WebQueue, _ctx: egui::Context) -> bool {
        false
    }

    pub fn clear_site_data(&self, queue: WebQueue, ctx: egui::Context) {
        let _ = self.webview.clear_all_browsing_data();
        push(&queue, WebEvent::SiteDataCleared, &ctx);
    }

    pub fn clear_browsing_data_sync(&self) {
        let _ = self.webview.clear_all_browsing_data();
        let run_loop = objc2_foundation::NSRunLoop::currentRunLoop();
        let limit = objc2_foundation::NSDate::dateWithTimeIntervalSinceNow(0.4);
        run_loop.runUntilDate(&limit);
    }

    pub fn fetch_favicon(&self, queue: WebQueue, ctx: egui::Context) {
        let Ok(text) = self.webview.url() else {
            return;
        };
        let Ok(url) = url::Url::parse(&text) else {
            return;
        };
        let Some(host) = url.host_str().map(str::to_owned) else {
            return;
        };
        if !matches!(url.scheme(), "http" | "https") {
            return;
        }
        let scheme = url.scheme().to_owned();
        let port = url.port().map(|port| format!(":{port}")).unwrap_or_default();
        let tab_id = self.tab_id;
        let _ = std::thread::Builder::new()
            .name("favicon".into())
            .spawn(move || {
                let icon_url = format!("{scheme}://{host}{port}/favicon.ico");
                if let Ok(bytes) = crate::net::http_get(&icon_url, None, 512 * 1024) {
                    if !bytes.is_empty() {
                        push(&queue, WebEvent::Favicon(tab_id, bytes), &ctx);
                    }
                }
            });
    }

    pub fn cancel_download(&self, _url: &str) -> bool {
        false
    }

    pub fn debug_eval(&self, script: &str) {
        let _ = self
            .webview
            .evaluate_script_with_callback(script, move |result| {
                eprintln!("[eval] {result}");
            });
    }

    pub fn eval_find(&self, script: &str, queue: WebQueue, ctx: egui::Context) {
        let tab_id = self.tab_id;
        let _ = self
            .webview
            .evaluate_script_with_callback(script, move |result| {
                let text = serde_json::from_str::<String>(&result).unwrap_or_else(|_| "0/0".to_owned());
                push(&queue, WebEvent::FindResult(tab_id, text), &ctx);
            });
    }

    pub fn load(&self, url: &str) {
        let _ = self.webview.load_url(url);
    }

    pub fn reload(&self) {
        let _ = self.webview.reload();
    }

    pub fn go_back(&self) {
        let _ = self.webview.go_back();
    }

    pub fn go_forward(&self) {
        let _ = self.webview.go_forward();
    }

    pub fn can_go_back(&self) -> bool {
        self.webview.can_go_back().unwrap_or(false)
    }

    pub fn can_go_forward(&self) -> bool {
        self.webview.can_go_forward().unwrap_or(false)
    }

    pub fn stop(&self) {
        self.eval("window.stop && window.stop();");
    }

    pub fn set_zoom(&self, factor: f32) {
        self.zoom.set(factor as f64);
        let _ = self.webview.zoom(factor as f64);
    }

    pub fn focus_webview(&self) {
        let _ = self.webview.focus();
    }

    pub fn focus_parent(&self) {
        let _ = self.webview.focus_parent();
    }

    pub fn set_background(&self, _background: bool) {}

    pub fn suspend(&self) {}

    pub fn place(
        &self,
        _ctx: &egui::Context,
        output: Option<&egui::EmbeddedViewOutput>,
        _block_input: bool,
    ) {
        let rect = output
            .filter(|output| output.visible.is_positive())
            .map(|output| output.rect);
        if *self.last_rect.borrow() == rect {
            return;
        }
        *self.last_rect.borrow_mut() = rect;
        match rect {
            Some(rect) => {
                let bounds = Rect {
                    position: LogicalPosition::new(rect.min.x as f64, rect.min.y as f64).into(),
                    size: LogicalSize::new(
                        rect.width().max(1.0) as f64,
                        rect.height().max(1.0) as f64,
                    )
                    .into(),
                };
                let _ = self.webview.set_bounds(bounds);
                let _ = self.webview.set_visible(true);
                self.visible.set(true);
            },
            None => {
                if self.visible.get() {
                    let _ = self.webview.set_visible(false);
                    self.visible.set(false);
                }
            },
        }
    }
}
