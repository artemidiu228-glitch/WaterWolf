//! WebView2 (Chromium) pages hosted as native child windows below egui.
//!
//! The eframe wgpu surface presents above child windows through DirectComposition
//! (`present_above_child_windows`), so all Waterwolf chrome and overlays are
//! painted above the page while the page itself gets native Chromium input,
//! rendering and media.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use eframe::egui;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    CombineRgn, CreateRectRgn, CreateRectRgnIndirect, DeleteObject, HGDIOBJ, SetWindowRgn,
    RGN_ERROR, RGN_OR,
};
use windows::Win32::System::Com::IStream;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetKeyState, VK_CONTROL, VK_MENU, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SetWindowPos, ShowWindow, HWND_TOP, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SW_HIDE,
    SW_SHOWNOACTIVATE,
};
use windows::core::{BOOL, Interface, PWSTR, HSTRING};
use wry::{WebViewBuilder, WebViewBuilderExtWindows as _, WebViewExtWindows as _};

use crate::engine::Action;

pub type WebQueue = Arc<Mutex<Vec<WebEvent>>>;
pub type Environment = ICoreWebView2Environment;

const BROWSER_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36 Edg/159.0.0.0";

#[derive(Clone, Debug, Default)]
pub struct DownloadConfig {
    pub ask_where: bool,
    pub folder: String,
}

#[derive(Clone, Debug)]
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
    DownloadStarted(String, String),
    DownloadProgress(String, u64, u64),
    DownloadCompleted(String, bool),
    IpcMessage(u64, String),
    Notice(String),
    UpdateChecked(std::result::Result<Option<crate::updater::UpdateInfo>, String>),
    FilterUpdated(std::result::Result<usize, String>),
}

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

fn debug_js() -> bool {
    std::env::var_os("WATERWOLF_DEBUG_JS").is_some()
}

fn pwstr_string(value: PWSTR) -> String {
    if value.is_null() {
        return String::new();
    }
    unsafe { value.to_string().unwrap_or_default() }
}

fn query_bool(call: impl FnOnce(*mut BOOL) -> windows::core::Result<()>) -> bool {
    let mut value = BOOL(0);
    call(&mut value).is_ok() && value.as_bool()
}

fn source_of(core: &ICoreWebView2) -> String {
    unsafe {
        let mut value = PWSTR::null();
        if core.Source(&mut value).is_ok() {
            let text = pwstr_string(value);
            windows::Win32::System::Com::CoTaskMemFree(Some(value.0 as *const c_void));
            text
        } else {
            String::new()
        }
    }
}

fn status_of(core: &ICoreWebView2) -> Option<String> {
    let Ok(core12) = core.cast::<ICoreWebView2_12>() else {
        return None;
    };
    unsafe {
        let mut value = PWSTR::null();
        if core12.StatusBarText(&mut value).is_ok() {
            let text = pwstr_string(value);
            windows::Win32::System::Com::CoTaskMemFree(Some(value.0 as *const c_void));
            if text.is_empty() {
                None
            } else {
                Some(text)
            }
        } else {
            None
        }
    }
}

fn key_down(vk: i32) -> bool {
    unsafe { (GetKeyState(vk) as u16 & 0x8000) != 0 }
}

fn shortcut_action(vk: u32) -> Option<Action> {
    let ctrl = key_down(VK_CONTROL.0 as i32);
    let shift = key_down(VK_SHIFT.0 as i32);
    let alt = key_down(VK_MENU.0 as i32);
    if ctrl {
        match vk {
            0x54 => return Some(if shift { Action::RestoreClosedTab } else { Action::NewTab }),
            0x50 if shift => return Some(Action::NewPrivateTab),
            0x50 => return Some(Action::PrintPage),
            0x53 if shift => return Some(Action::ScreenshotPage),
            0x49 if shift => return Some(Action::OpenDevTools),
            0x57 => return Some(Action::CloseActiveTab),
            0x46 => return Some(Action::FindOpen),
            0x44 => return Some(Action::ToggleBookmark),
            0x48 => return Some(Action::OpenHistory),
            0x4A => return Some(Action::OpenDownloads),
            0x4F if shift => return Some(Action::OpenBookmarks),
            0x4C => return Some(Action::FocusAddressBar),
            0x52 => return Some(Action::Reload),
            0x51 => return Some(Action::Quit),
            0xBB | 0x6B => return Some(Action::ZoomIn),
            0xBD | 0x6D => return Some(Action::ZoomOut),
            0x30 | 0x60 => return Some(Action::ZoomReset),
            0x09 => {
                return Some(if shift {
                    Action::PrevTab
                } else {
                    Action::NextTab
                })
            },
            0x31 => return Some(Action::ActivateTabIndex(0)),
            0x32 => return Some(Action::ActivateTabIndex(1)),
            0x33 => return Some(Action::ActivateTabIndex(2)),
            0x34 => return Some(Action::ActivateTabIndex(3)),
            0x35 => return Some(Action::ActivateTabIndex(4)),
            0x36 => return Some(Action::ActivateTabIndex(5)),
            0x37 => return Some(Action::ActivateTabIndex(6)),
            0x38 => return Some(Action::ActivateTabIndex(7)),
            0x39 => return Some(Action::ActivateTabIndex(9)),
            _ => {},
        }
    }
    match vk {
        0x74 => Some(Action::Reload),
        0x7B => Some(Action::OpenDevTools),
        0x7A => Some(Action::ToggleFullscreen),
        0x25 if alt => Some(Action::Back),
        0x27 if alt => Some(Action::Forward),
        0x44 if alt => Some(Action::FocusAddressBar),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Placement {
    bounds: RECT,
    region: Vec<RECT>,
    takes_input: bool,
}

fn to_pixels(rect: egui::Rect, ppp: f32) -> egui::Rect {
    egui::Rect::from_min_max(
        egui::pos2((rect.min.x * ppp).round(), (rect.min.y * ppp).round()),
        egui::pos2((rect.max.x * ppp).round(), (rect.max.y * ppp).round()),
    )
}

fn to_win32_rect(rect: egui::Rect) -> RECT {
    RECT {
        left: rect.min.x as i32,
        top: rect.min.y as i32,
        right: rect.max.x as i32,
        bottom: rect.max.y as i32,
    }
}

fn set_window_region(hwnd: HWND, rects: &[RECT]) -> bool {
    unsafe {
        let region = CreateRectRgn(0, 0, 0, 0);
        if region.is_invalid() {
            return false;
        }
        let mut ok = true;
        for rect in rects {
            let part = CreateRectRgnIndirect(rect);
            if part.is_invalid()
                || CombineRgn(Some(region), Some(region), Some(part), RGN_OR) == RGN_ERROR
            {
                ok = false;
                break;
            }
        }
        if ok && SetWindowRgn(hwnd, Some(region), true) == 0 {
            ok = false;
        }
        if !ok {
            let _ = DeleteObject(HGDIOBJ(region.0));
        }
        ok
    }
}

pub struct Page {
    pub tab_id: u64,
    pub webview: wry::WebView,
    pub hwnd: HWND,
    pub controller: ICoreWebView2Controller,
    pub core: ICoreWebView2,
    placement: RefCell<Option<Placement>>,
    last_outer: RefCell<Option<egui::Rect>>,
    suspended: Cell<bool>,
    background: Cell<bool>,
    pub zoom: Cell<f64>,
    downloads: RefCell<HashMap<String, ICoreWebView2DownloadOperation>>,
    adblock_enabled: Arc<AtomicBool>,
    _owner_hwnd: isize,
    script_id: Rc<RefCell<Option<String>>>,
    last_dynamic: RefCell<Option<String>>,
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
        environment: Option<&Environment>,
        download_config: Arc<Mutex<DownloadConfig>>,
        _private: bool,
    ) -> std::result::Result<Rc<Self>, String> {
        let script = crate::compat::document_start_script(settings);
        let q_title = queue.clone();
        let ctx_title = ctx.clone();
        let q_new = queue.clone();
        let ctx_new = ctx.clone();
        let owner_hwnd = {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            match parent.window_handle().map(|handle| handle.as_raw()) {
                Ok(RawWindowHandle::Win32(handle)) => handle.hwnd.get() as isize,
                _ => 0,
            }
        };
        let mut builder = WebViewBuilder::new_with_web_context(web_context)
            .with_url("about:blank")
            .with_visible(false)
            .with_focused(false)
            .with_autoplay(true)
            .with_user_agent(BROWSER_USER_AGENT)
            .with_background_color((0x12, 0x15, 0x1d, 255))
            .with_browser_accelerator_keys(false)
            .with_back_forward_navigation_gestures(true)
            .with_initialization_script(script)
            .with_document_title_changed_handler(move |title| {
                push(&q_title, WebEvent::Title(tab_id, title), &ctx_title);
            })
            .with_new_window_req_handler(move |uri, _features| {
                push(&q_new, WebEvent::NewWindow(tab_id, uri), &ctx_new);
                wry::NewWindowResponse::Deny
            });
        if !settings.javascript_enabled {
            builder = builder.with_javascript_disabled();
        }
        if let Some(environment) = environment {
            builder = builder.with_environment(environment.clone());
        }
        let webview = builder
            .build_as_child(parent)
            .map_err(|err| format!("WebView2: {err}"))?;
        let controller = webview.controller();
        let core = webview.webview();
        let hwnd = webview.hwnd();

        let page = Rc::new(Self {
            tab_id,
            webview,
            hwnd,
            controller,
            core,
            placement: RefCell::new(None),
            last_outer: RefCell::new(None),
            suspended: Cell::new(false),
            background: Cell::new(false),
            zoom: Cell::new(1.0),
            downloads: RefCell::new(HashMap::new()),
            adblock_enabled: Arc::new(AtomicBool::new(settings.adblock_enabled)),
            _owner_hwnd: owner_hwnd,
            script_id: Rc::new(RefCell::new(None)),
            last_dynamic: RefCell::new(None),
        });

        attach_events(&page, queue, ctx, download_config, owner_hwnd);
        if tab_id != u64::MAX {
            page.install_adblock();
        }
        page.apply_emulation(settings);
        page.update_dynamic_script(
            settings,
            if url != "about:blank" { Some(url.to_owned()) } else { None },
        );
        Ok(page)
    }

    fn apply_user_agent_override(&self, language: &str) {
        let mut params = serde_json::json!({
            "userAgent": BROWSER_USER_AGENT,
            "userAgentMetadata": {
                "brands": [
                    {"brand": "Microsoft Edge", "version": "159"},
                    {"brand": "Not/A)Brand", "version": "8"},
                    {"brand": "Chromium", "version": "159"}
                ],
                "fullVersionList": [
                    {"brand": "Microsoft Edge", "version": "159.0.4402.78"},
                    {"brand": "Not/A)Brand", "version": "8.0.0.0"},
                    {"brand": "Chromium", "version": "159.0.4402.78"}
                ],
                "fullVersion": "159.0.4402.78",
                "platform": "Windows",
                "platformVersion": "10.0.0",
                "architecture": "x86",
                "model": "",
                "mobile": false,
                "bitness": "64",
                "wow64": false
            }
        });
        if !language.is_empty() {
            params["acceptLanguage"] = serde_json::Value::String(language.to_owned());
        }
        self.cdp(
            "Emulation.setUserAgentOverride",
            &params.to_string(),
            |result, json| {
                if let Err(err) = result {
                    eprintln!("[ua] override failed: {err} {json}");
                }
            },
        );
    }

    fn register_dynamic_script(
        self: &Rc<Self>,
        source: &str,
        id_slot: Rc<RefCell<Option<String>>>,
        load_after: Option<String>,
    ) {
        let page = self.clone();
        let mut load_after = load_after;
        let fallback = load_after.clone();
        let source = HSTRING::from(source);
        let handler = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(
            move |result, id| {
                match result {
                    Ok(()) => {
                        let id = HSTRING::from(id).to_string();
                        if !id.is_empty() {
                            *id_slot.borrow_mut() = Some(id);
                        }
                    }
                    Err(err) => eprintln!("[script] document-start injection failed: {err:?}"),
                }
                if let Some(url) = load_after.take() {
                    page.load(&url);
                }
                Ok(())
            },
        ));
        unsafe {
            if let Err(err) = self
                .core
                .AddScriptToExecuteOnDocumentCreated(&source, &handler)
            {
                eprintln!("[script] document-start injection call failed: {err:?}");
                if let Some(url) = fallback {
                    self.load(&url);
                }
            }
        }
    }

    /// Update the CDP script injected into future documents and apply the
    /// runtime part to the current document. When `load_after` is set, the
    /// navigation is started once the script registration completed.
    pub fn update_dynamic_script(
        self: &Rc<Self>,
        settings: &crate::settings::Settings,
        load_after: Option<String>,
    ) {
        let source = crate::compat::dynamic_script(settings);
        if std::env::var_os("WATERWOLF_DEBUG_SCRIPT").is_some() {
            eprintln!("[script] {}", source.replace('\n', " "));
        }
        if load_after.is_none() && *self.last_dynamic.borrow() == Some(source.clone()) {
            return;
        }
        *self.last_dynamic.borrow_mut() = Some(source.clone());
        let runtime = crate::compat::dynamic_runtime_script(settings);
        self.eval(&runtime);
        let old = self.script_id.borrow_mut().take();
        if let Some(old) = old {
            let page = self.clone();
            let id_slot = self.script_id.clone();
            let source = source.clone();
            let mut load_after = load_after;
            let old = HSTRING::from(old);
            unsafe {
                if let Err(err) = self.core.RemoveScriptToExecuteOnDocumentCreated(&old) {
                    eprintln!("[script] remove document-start injection failed: {err:?}");
                }
            }
            page.register_dynamic_script(&source, id_slot.clone(), load_after.take());
        } else {
            self.register_dynamic_script(&source, self.script_id.clone(), load_after);
        }
    }

    pub fn open_devtools(&self) {
        unsafe {
            let _ = self.core.OpenDevToolsWindow();
        }
    }

    pub fn print_page(&self) {
        self.eval("window.print && window.print();");
    }

    pub fn print_to_pdf(&self, path: &str, queue: WebQueue, ctx: egui::Context) {
        let result_path = windows::core::HSTRING::from(path);
        let path_text = path.to_owned();
        let queue_cb = queue.clone();
        let ctx_cb = ctx.clone();
        let handler = PrintToPdfCompletedHandler::create(Box::new(move |result, success| {
            let message = if result.is_ok() && success {
                format!("PDF сохранён: {path_text}")
            } else {
                "Не удалось сохранить PDF".to_owned()
            };
            push(&queue_cb, WebEvent::Notice(message), &ctx_cb);
            Ok(())
        }));
        if let Ok(core7) = self.core.cast::<ICoreWebView2_7>() {
            unsafe {
                if let Err(err) = core7.PrintToPdf(
                    &result_path,
                    None::<&ICoreWebView2PrintSettings>,
                    &handler,
                ) {
                    push(
                        &queue,
                        WebEvent::Notice(format!("Не удалось напечатать PDF: {err}")),
                        &ctx,
                    );
                }
            }
        } else {
            push(
                &queue,
                WebEvent::Notice("WebView2 не поддерживает сохранение в PDF".to_owned()),
                &ctx,
            );
        }
    }

    pub fn capture_screenshot(&self, path: &str, queue: WebQueue, ctx: egui::Context) {
        use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
        use windows::Win32::System::Com::STREAM_SEEK_SET;
        let stream = match unsafe { CreateStreamOnHGlobal(windows::Win32::Foundation::HGLOBAL::default(), true) } {
            Ok(stream) => stream,
            Err(err) => {
                push(
                    &queue,
                    WebEvent::Notice(format!("Не удалось создать поток для скриншота: {err}")),
                    &ctx,
                );
                return;
            },
        };
        let stream_cb = stream.clone();
        let path_text = path.to_owned();
        let queue_cb = queue.clone();
        let ctx_cb = ctx.clone();
        let handler = CapturePreviewCompletedHandler::create(Box::new(move |result| {
            let message = if result.is_ok() {
                let read = unsafe {
                    stream_cb.Seek(0, STREAM_SEEK_SET, None).ok();
                    read_stream(&stream_cb)
                };
                match read {
                    Some(bytes) if !bytes.is_empty() && std::fs::write(&path_text, &bytes).is_ok() => {
                        format!("Скриншот сохранён: {path_text}")
                    },
                    _ => "Не удалось сохранить скриншот".to_owned(),
                }
            } else {
                "Не удалось сделать скриншот".to_owned()
            };
            push(&queue_cb, WebEvent::Notice(message), &ctx_cb);
            Ok(())
        }));
        unsafe {
            if let Err(err) = self.core.CapturePreview(
                COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
                &stream,
                &handler,
            ) {
                push(
                    &queue,
                    WebEvent::Notice(format!("Не удалось сделать скриншот: {err}")),
                    &ctx,
                );
            }
        }
    }

    pub fn eval(&self, script: &str) {
        let _ = self.webview.evaluate_script(script);
    }

    pub fn cdp(
        &self,
        method: &str,
        params: &str,
        callback: impl FnOnce(std::result::Result<(), String>, String) + 'static,
    ) {
        let method = windows::core::HSTRING::from(method);
        let params = windows::core::HSTRING::from(params);
        let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(
            move |result, json| {
                callback(result.map_err(|error| format!("{error:?}")), json);
                Ok(())
            },
        ));
        unsafe {
            let _ = self
                .core
                .CallDevToolsProtocolMethod(&method, &params, &handler);
        }
    }

    /// Answer every resource request of this page with a tiny local HTML
    /// document, so a hidden import page can take on any origin without
    /// touching the network.
    pub fn intercept_resources_with_html(&self) {
        use windows::Win32::UI::Shell::SHCreateMemStream;
        let env = self.webview.environment();
        let html: &'static [u8] = b"<!doctype html><html><head><meta charset=\"utf-8\"><title>Waterwolf import</title></head><body></body></html>";
        unsafe {
            let filter = windows::core::HSTRING::from("*");
            if let Ok(core) = self.core.cast::<ICoreWebView2_22>() {
                let _ = core.AddWebResourceRequestedFilterWithRequestSourceKinds(
                    &filter,
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                    COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
                );
            } else {
                let _ = self
                    .core
                    .AddWebResourceRequestedFilter(&filter, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL);
            }
            let handler = WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else {
                    return Ok(());
                };
                let headers = windows::core::HSTRING::from(
                    "Content-Type: text/html; charset=utf-8\r\nCache-Control: no-store",
                );
                let status = windows::core::HSTRING::from("OK");
                let stream = SHCreateMemStream(Some(html));
                if let Ok(response) = env.CreateWebResourceResponse(
                    stream.as_ref(),
                    200,
                    &status,
                    &headers,
                ) {
                    let _ = args.SetResponse(&response);
                }
                Ok(())
            }));
            let _ = self
                .core
                .add_WebResourceRequested(&handler, std::ptr::null_mut());
        }
    }

    pub fn cookie_manager(&self) -> Option<ICoreWebView2CookieManager> {
        unsafe {
            let core: ICoreWebView2_2 = self.core.cast().ok()?;
            core.CookieManager().ok()
        }
    }

    fn install_adblock(&self) {
        use windows::Win32::UI::Shell::SHCreateMemStream;
        let env = self.webview.environment();
        let enabled = self.adblock_enabled.clone();
        unsafe {
            let filter = windows::core::HSTRING::from("*");
            let _ = self.core.AddWebResourceRequestedFilter(
                &filter,
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
            );
            let handler = WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else {
                    return Ok(());
                };
                if !enabled.load(Ordering::Relaxed) {
                    return Ok(());
                }
                let mut context = COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL;
                if args.ResourceContext(&mut context).is_err() {
                    return Ok(());
                }
                if context == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT {
                    return Ok(());
                }
                let Ok(request) = args.Request() else {
                    return Ok(());
                };
                let mut uri_ptr = PWSTR::null();
                if request.Uri(&mut uri_ptr).is_err() {
                    return Ok(());
                }
                let uri = pwstr_string(uri_ptr);
                windows::Win32::System::Com::CoTaskMemFree(Some(uri_ptr.0 as *const c_void));
                if !crate::adblock::is_blocked_url(&uri) {
                    return Ok(());
                }
                let headers = windows::core::HSTRING::from(
                    "Content-Type: text/plain\r\nContent-Length: 0\r\nCache-Control: no-store",
                );
                let status = windows::core::HSTRING::from("Forbidden");
                let empty: &'static [u8] = b"";
                let stream = SHCreateMemStream(Some(empty));
                if let Ok(response) =
                    env.CreateWebResourceResponse(stream.as_ref(), 403, &status, &headers)
                {
                    if args.SetResponse(&response).is_ok() {
                        crate::adblock::record_blocked();
                        if std::env::var_os("WATERWOLF_DEBUG_ADBLOCK").is_some() {
                            eprintln!("[adblock] blocked {uri}");
                        }
                    }
                }
                Ok(())
            }));
            let _ = self
                .core
                .add_WebResourceRequested(&handler, std::ptr::null_mut());
        }
    }

    pub fn apply_settings(self: &Rc<Self>, settings: &crate::settings::Settings) {
        self.apply_emulation(settings);
        self.update_dynamic_script(settings, None);
    }

    fn apply_emulation(&self, settings: &crate::settings::Settings) {
        self.adblock_enabled
            .store(settings.adblock_enabled, Ordering::Relaxed);
        self.apply_user_agent_override(&settings.page_language);
        self.cdp(
            "Emulation.setAutoDarkModeOverride",
            &serde_json::json!({"enabled": settings.force_dark_mode}).to_string(),
            |_, _| {},
        );
        let media = if settings.force_dark_mode {
            serde_json::json!({"features": [{"name": "prefers-color-scheme", "value": "dark"}]})
        } else {
            serde_json::json!({"features": []})
        };
        self.cdp("Emulation.setEmulatedMedia", &media.to_string(), |_, _| {});
        self.cdp(
            "Emulation.setLocaleOverride",
            &serde_json::json!({"locale": settings.page_language}).to_string(),
            |_, _| {},
        );
        let size = if settings.page_font_size > 0 {
            settings.page_font_size as f64
        } else {
            16.0
        };
        let fixed = (size * 0.8125).round().max(10.0);
        self.cdp(
            "Page.setFontSizes",
            &serde_json::json!({"fontSizes": {"standard": size, "fixed": fixed}}).to_string(),
            |_, _| {},
        );
        unsafe {
            if let Ok(core_settings) = self.core.Settings() {
                let _ = core_settings.SetAreDefaultContextMenusEnabled(settings.context_menu_enabled);
                let _ = core_settings.SetIsScriptEnabled(settings.javascript_enabled);
                if let Ok(settings4) = core_settings.cast::<ICoreWebView2Settings4>() {
                    let _ = settings4.SetIsPasswordAutosaveEnabled(settings.password_save);
                    let _ = settings4.SetIsGeneralAutofillEnabled(settings.autofill_enabled);
                }
            }
            if let Ok(core13) = self.core.cast::<ICoreWebView2_13>() {
                if let Ok(profile) = core13.Profile() {
                    let folder = settings.download_folder.trim();
                    if !folder.is_empty() {
                        let folder = windows::core::HSTRING::from(folder);
                        let _ = profile.SetDefaultDownloadFolderPath(&folder);
                    }
                    if let Ok(profile3) = profile.cast::<ICoreWebView2Profile3>() {
                        let level = match settings.tracking_prevention {
                            0 => COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_NONE,
                            1 => COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_BASIC,
                            3 => COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_STRICT,
                            _ => COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_BALANCED,
                        };
                        let _ = profile3.SetPreferredTrackingPreventionLevel(level);
                    }
                }
            }
        }
    }

    pub fn clear_site_data(&self, queue: WebQueue, ctx: egui::Context) {
        unsafe {
            let Ok(core13) = self.core.cast::<ICoreWebView2_13>() else {
                return;
            };
            let Ok(profile) = core13.Profile() else {
                return;
            };
            let Ok(profile2) = profile.cast::<ICoreWebView2Profile2>() else {
                return;
            };
            let kinds = COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_SITE
                | COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_DOM_STORAGE
                | COREWEBVIEW2_BROWSING_DATA_KINDS_COOKIES
                | COREWEBVIEW2_BROWSING_DATA_KINDS_LOCAL_STORAGE
                | COREWEBVIEW2_BROWSING_DATA_KINDS_INDEXED_DB
                | COREWEBVIEW2_BROWSING_DATA_KINDS_CACHE_STORAGE
                | COREWEBVIEW2_BROWSING_DATA_KINDS_SERVICE_WORKERS
                | COREWEBVIEW2_BROWSING_DATA_KINDS_FILE_SYSTEMS
                | COREWEBVIEW2_BROWSING_DATA_KINDS_WEB_SQL
                | COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE;
            let handler = ClearBrowsingDataCompletedHandler::create(Box::new(move |result| {
                if let Err(err) = result {
                    eprintln!("[clear] site data failed: {err:?}");
                }
                push(&queue, WebEvent::SiteDataCleared, &ctx);
                Ok(())
            }));
            let _ = profile2.ClearBrowsingData(kinds, &handler);
        }
    }

    pub fn fetch_favicon(&self, queue: WebQueue, ctx: egui::Context) {
        let Ok(core15) = self.core.cast::<ICoreWebView2_15>() else {
            return;
        };
        let tab_id = self.tab_id;
        let handler = GetFaviconCompletedHandler::create(Box::new(move |result, stream| {
            if result.is_ok() {
                if let Some(stream) = stream {
                    if let Some(bytes) = read_stream(&stream) {
                        if !bytes.is_empty() {
                            push(&queue, WebEvent::Favicon(tab_id, bytes), &ctx);
                        }
                    }
                }
            }
            Ok(())
        }));
        let _ = unsafe { core15.GetFavicon(COREWEBVIEW2_FAVICON_IMAGE_FORMAT_PNG, &handler) };
    }

    pub fn cancel_download(&self, url: &str) -> bool {
        let operation = self.downloads.borrow().get(url).cloned();
        if let Some(operation) = operation {
            unsafe {
                let _ = operation.Cancel();
            }
            return true;
        }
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
        unsafe {
            let _ = self.core.Stop();
        }
    }

    pub fn set_zoom(&self, factor: f32) {
        self.zoom.set(factor as f64);
        unsafe {
            let _ = self.controller.SetZoomFactor(factor as f64);
        }
    }

    pub fn focus_webview(&self) {
        unsafe {
            let _ = self
                .controller
                .MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
        }
    }

    pub fn set_background(&self, background: bool) {
        if self.background.get() == background {
            return;
        }
        self.background.set(background);
        if background {
            if let Ok(core19) = self.core.cast::<ICoreWebView2_19>() {
                unsafe {
                    let _ = core19.SetMemoryUsageTargetLevel(
                        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
                    );
                }
            }
        } else {
            if self.suspended.get() {
                if let Ok(core3) = self.core.cast::<ICoreWebView2_3>() {
                    unsafe {
                        let _ = core3.Resume();
                    }
                }
                self.suspended.set(false);
            }
            if let Ok(core19) = self.core.cast::<ICoreWebView2_19>() {
                unsafe {
                    let _ = core19.SetMemoryUsageTargetLevel(
                        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
                    );
                }
            }
        }
    }

    pub fn suspend(&self) {
        if self.suspended.get() {
            return;
        }
        if let Ok(core3) = self.core.cast::<ICoreWebView2_3>() {
            let suspended = Rc::new(Cell::new(false));
            let suspended_cb = suspended.clone();
            let handler = TrySuspendCompletedHandler::create(Box::new(move |result, ok| {
                if result.is_ok() && ok {
                    suspended_cb.set(true);
                }
                Ok(())
            }));
            unsafe {
                if core3.TrySuspend(&handler).is_ok() {
                    // Remember optimistically; Resume is harmless when not suspended.
                    self.suspended.set(true);
                }
            }
        }
    }

    pub fn place(
        &self,
        ctx: &egui::Context,
        output: Option<&egui::EmbeddedViewOutput>,
        block_input: bool,
    ) {
        let window_outer = ctx.input(|input| input.viewport().outer_rect);
        if window_outer != *self.last_outer.borrow() {
            *self.last_outer.borrow_mut() = window_outer;
            unsafe {
                let _ = self.controller.NotifyParentWindowPositionChanged();
            }
        }
        let placement = output.and_then(|output| self.compute_placement(ctx, output, block_input));
        if *self.placement.borrow() == placement {
            return;
        }
        match &placement {
            Some(placement) => self.apply_placement(placement),
            None => {
                unsafe {
                    let _ = self.controller.SetIsVisible(false);
                    let _ = ShowWindow(self.hwnd, SW_HIDE);
                }
            },
        }
        *self.placement.borrow_mut() = placement;
    }

    fn compute_placement(
        &self,
        ctx: &egui::Context,
        output: &egui::EmbeddedViewOutput,
        block_input: bool,
    ) -> Option<Placement> {
        if !output.visible.is_positive() {
            return None;
        }
        let ppp = ctx.pixels_per_point();
        let bounds = to_win32_rect(to_pixels(output.rect, ppp));
        let relative = |rect: egui::Rect| {
            let px = to_pixels(rect, ppp);
            to_win32_rect(px.translate(-egui::vec2(
                bounds.left as f32,
                bounds.top as f32,
            )))
        };
        let egui_areas: Vec<egui::Rect> = output
            .egui_input_areas
            .iter()
            .flat_map(|input| {
                output
                    .egui_paint_areas
                    .iter()
                    .map(move |paint| input.intersect(*paint))
            })
            .filter(|rect| rect.is_positive())
            .collect();
        let screen = ctx.content_rect();
        let border = 5.0 / ppp;
        let edges = [
            egui::Rect::from_min_max(
                screen.min,
                egui::pos2(screen.min.x + border, screen.max.y),
            ),
            egui::Rect::from_min_max(
                egui::pos2(screen.max.x - border, screen.min.y),
                screen.max,
            ),
            egui::Rect::from_min_max(
                screen.min,
                egui::pos2(screen.max.x, screen.min.y + border),
            ),
            egui::Rect::from_min_max(
                egui::pos2(screen.min.x, screen.max.y - border),
                screen.max,
            ),
        ];
        let mut cut = egui_areas;
        cut.extend(edges);
        let input_areas = output.visible.subtract(&cut);
        let takes_input = !block_input && !input_areas.is_empty();
        let region = if takes_input {
            input_areas.into_iter().map(relative).collect()
        } else {
            vec![relative(output.visible)]
        };
        Some(Placement {
            bounds,
            region,
            takes_input,
        })
    }

    fn apply_placement(&self, placement: &Placement) {
        let width = (placement.bounds.right - placement.bounds.left).max(1);
        let height = (placement.bounds.bottom - placement.bounds.top).max(1);
        if std::env::var_os("WATERWOLF_DEBUG_WEB").is_some() {
            eprintln!(
                "[place] tab={} bounds=({},{} {}x{}) takes_input={} regions={}",
                self.tab_id,
                placement.bounds.left,
                placement.bounds.top,
                width,
                height,
                placement.takes_input,
                placement.region.len()
            );
        }
        unsafe {
            let _ = self.controller.SetBounds(RECT {
                left: 0,
                top: 0,
                right: width,
                bottom: height,
            });
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOP),
                placement.bounds.left,
                placement.bounds.top,
                width,
                height,
                SWP_ASYNCWINDOWPOS | SWP_NOACTIVATE,
            );
            let _ = self.controller.SetIsVisible(true);
            let _ = EnableWindow(self.hwnd, placement.takes_input);
        }
        set_window_region(self.hwnd, &placement.region);
    }
}

fn attach_events(
    page: &Rc<Page>,
    queue: WebQueue,
    ctx: egui::Context,
    download_config: Arc<Mutex<DownloadConfig>>,
    owner_hwnd: isize,
) {
    let tab_id = page.tab_id;
    let mut token = 0i64;

    unsafe {
        if let Ok(core4) = page.core.cast::<ICoreWebView2_4>() {
            let q = queue.clone();
            let c = ctx.clone();
            let weak = Rc::downgrade(page);
            let handler = DownloadStartingEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else {
                    return Ok(());
                };
                let operation = args.DownloadOperation()?;
                let mut uri = PWSTR::null();
                let _ = operation.Uri(&mut uri);
                let url = pwstr_string(uri);
                let mut path_ptr = PWSTR::null();
                let _ = args.ResultFilePath(&mut path_ptr);
                let mut path = PathBuf::from(pwstr_string(path_ptr));
                let (ask_where, folder) = {
                    let config = download_config
                        .lock()
                        .unwrap_or_else(|err| err.into_inner());
                    (config.ask_where, config.folder.clone())
                };
                let folder = folder.trim();
                if !folder.is_empty() {
                    if let Some(name) = path.file_name() {
                        path = PathBuf::from(folder).join(name);
                    }
                }
                if ask_where {
                    let suggested = path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("download");
                    match crate::filedialog::pick_save_path_hwnd(owner_hwnd, suggested) {
                        Some(chosen) => path = chosen,
                        None => {
                            let _ = args.SetCancel(true);
                            return Ok(());
                        },
                    }
                }
                if let Some(parent) = path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let path_text = path.to_string_lossy().to_string();
                let path_h = windows::core::HSTRING::from(path_text.as_str());
                let _ = args.SetResultFilePath(&path_h);
                if let Some(page) = weak.upgrade() {
                    page.downloads
                        .borrow_mut()
                        .insert(url.clone(), operation.clone());
                }
                push(&q, WebEvent::DownloadStarted(url.clone(), path_text), &c);
                let q_bytes = q.clone();
                let c_bytes = c.clone();
                let url_bytes = url.clone();
                let mut bytes_token = 0i64;
                let _ = operation.add_BytesReceivedChanged(
                    &BytesReceivedChangedEventHandler::create(Box::new(move |operation, _| {
                        if let Some(operation) = operation {
                            let mut received = 0i64;
                            let mut total = 0i64;
                            let _ = operation.BytesReceived(&mut received);
                            let _ = operation.TotalBytesToReceive(&mut total);
                            push(
                                &q_bytes,
                                WebEvent::DownloadProgress(
                                    url_bytes.clone(),
                                    received.max(0) as u64,
                                    total.max(0) as u64,
                                ),
                                &c_bytes,
                            );
                        }
                        Ok(())
                    })),
                    &mut bytes_token,
                );
                let q_state = q.clone();
                let c_state = c.clone();
                let url_state = url.clone();
                let weak_state = weak.clone();
                let mut state_token = 0i64;
                let _ = operation.add_StateChanged(
                    &StateChangedEventHandler::create(Box::new(move |operation, _| {
                        if let Some(operation) = operation {
                            let mut state = COREWEBVIEW2_DOWNLOAD_STATE::default();
                            let _ = operation.State(&mut state);
                            if state != COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS {
                                if let Some(page) = weak_state.upgrade() {
                                    page.downloads.borrow_mut().remove(&url_state);
                                }
                                push(
                                    &q_state,
                                    WebEvent::DownloadCompleted(
                                        url_state.clone(),
                                        state == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED,
                                    ),
                                    &c_state,
                                );
                            }
                        }
                        Ok(())
                    })),
                    &mut state_token,
                );
                Ok(())
            }));
            let _ = core4.add_DownloadStarting(&handler, std::ptr::null_mut());
        }
        let q = queue.clone();
        let c = ctx.clone();
        let _ = page.core.add_SourceChanged(
            &SourceChangedEventHandler::create(Box::new(move |sender, _args| {
                if let Some(core) = sender {
                    let url = source_of(&core);
                    if !url.is_empty() {
                        push(&q, WebEvent::Url(tab_id, url), &c);
                    }
                }
                Ok(())
            })),
            &mut token,
        );

        let q = queue.clone();
        let c = ctx.clone();
        let _ = page.core.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |sender, args| {
                let mut uri = String::new();
                if let Some(args) = args {
                    let mut value = PWSTR::null();
                    if args.Uri(&mut value).is_ok() {
                        uri = pwstr_string(value);
                        windows::Win32::System::Com::CoTaskMemFree(Some(
                            value.0 as *const c_void,
                        ));
                    }
                }
                if uri.is_empty() {
                    if let Some(core) = sender {
                        uri = source_of(&core);
                    }
                }
                push(&q, WebEvent::LoadStarted(tab_id, uri), &c);
                Ok(())
            })),
            &mut token,
        );

        let q = queue.clone();
        let c = ctx.clone();
        let _ = page.core.add_NavigationCompleted(
            &NavigationCompletedEventHandler::create(Box::new(move |sender, args| {
                let success = args.as_ref().is_some_and(|args| {
                    query_bool(|out| args.IsSuccess(out))
                });
                let url = sender.as_ref().map(source_of).unwrap_or_default();
                push(&q, WebEvent::LoadFinished(tab_id, url, success), &c);
                Ok(())
            })),
            &mut token,
        );

        let q = queue.clone();
        let c = ctx.clone();
        let _ = page.core.add_HistoryChanged(
            &HistoryChangedEventHandler::create(Box::new(move |sender, _args| {
                if let Some(core) = sender {
                    let back = query_bool(|out| core.CanGoBack(out));
                    let forward = query_bool(|out| core.CanGoForward(out));
                    push(&q, WebEvent::History(tab_id, back, forward), &c);
                }
                Ok(())
            })),
            &mut token,
        );

        if let Ok(core12) = page.core.cast::<ICoreWebView2_12>() {
            let q = queue.clone();
            let c = ctx.clone();
            let _ = core12.add_StatusBarTextChanged(
                &StatusBarTextChangedEventHandler::create(Box::new(move |sender, _args| {
                    let status = sender.as_ref().and_then(status_of);
                    push(&q, WebEvent::Status(tab_id, status), &c);
                    Ok(())
                })),
                &mut token,
            );
        }

        let q = queue.clone();
        let c = ctx.clone();
        let _ = page.core.add_ContainsFullScreenElementChanged(
            &ContainsFullScreenElementChangedEventHandler::create(Box::new(move |sender, _args| {
                let full = sender.as_ref().is_some_and(|core| {
                    query_bool(|out| core.ContainsFullScreenElement(out))
                });
                push(&q, WebEvent::Fullscreen(tab_id, full), &c);
                Ok(())
            })),
            &mut token,
        );

        if let Ok(core15) = page.core.cast::<ICoreWebView2_15>() {
            let q = queue.clone();
            let c = ctx.clone();
            let _ = core15.add_FaviconChanged(
                &FaviconChangedEventHandler::create(Box::new(move |sender, _args| {
                    let Some(sender) = sender else {
                        return Ok(());
                    };
                    let Ok(core15) = sender.cast::<ICoreWebView2_15>() else {
                        return Ok(());
                    };
                    let q = q.clone();
                    let c = c.clone();
                    let handler = GetFaviconCompletedHandler::create(Box::new(move |result, stream| {
                        if result.is_ok() {
                            if let Some(stream) = stream {
                                if let Some(bytes) = read_stream(&stream) {
                                    if !bytes.is_empty() {
                                        push(&q, WebEvent::Favicon(tab_id, bytes), &c);
                                    }
                                }
                            }
                        }
                        Ok(())
                    }));
                    let _ = core15.GetFavicon(COREWEBVIEW2_FAVICON_IMAGE_FORMAT_PNG, &handler);
                    Ok(())
                })),
                &mut token,
            );
        }

        let q = queue.clone();
        let c = ctx.clone();
        let _ = page.core.add_WebMessageReceived(
            &WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else {
                    return Ok(());
                };
                let mut value = PWSTR::null();
                if args.TryGetWebMessageAsString(&mut value).is_ok() && !value.is_null() {
                    let text = pwstr_string(value);
                    windows::Win32::System::Com::CoTaskMemFree(Some(value.0 as *const c_void));
                    if debug_js() {
                        for line in text.lines() {
                            eprintln!("js {line}");
                        }
                    }
                    if !text.starts_with("wwlog ") {
                        push(&q, WebEvent::IpcMessage(tab_id, text), &c);
                    }
                }
                Ok(())
            })),
            &mut token,
        );

        let q = queue.clone();
        let c = ctx.clone();
        let _ = page.controller.add_GotFocus(
            &FocusChangedEventHandler::create(Box::new(move |_, _| {
                push(&q, WebEvent::Focus(tab_id, true), &c);
                Ok(())
            })),
            &mut token,
        );
        let q = queue.clone();
        let c = ctx.clone();
        let _ = page.controller.add_LostFocus(
            &FocusChangedEventHandler::create(Box::new(move |_, _| {
                push(&q, WebEvent::Focus(tab_id, false), &c);
                Ok(())
            })),
            &mut token,
        );

        let q = queue.clone();
        let c = ctx.clone();
        let _ = page.controller.add_AcceleratorKeyPressed(
            &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else {
                    return Ok(());
                };
                let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
                let _ = args.KeyEventKind(&mut kind);
                if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                    && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN
                {
                    return Ok(());
                }
                let mut vk = 0u32;
                let _ = args.VirtualKey(&mut vk);
                if let Some(action) = shortcut_action(vk) {
                    let _ = args.SetHandled(true);
                    push(&q, WebEvent::Accelerator(tab_id, action), &c);
                }
                Ok(())
            })),
            &mut token,
        );
    }
}

fn read_stream(stream: &IStream) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    let mut buffer = [0u8; 16384];
    loop {
        let mut read = 0u32;
        let result = unsafe {
            stream.Read(buffer.as_mut_ptr() as *mut c_void, buffer.len() as u32, Some(&mut read))
        };
        if result.is_err() || read == 0 {
            break;
        }
        data.extend_from_slice(&buffer[..read as usize]);
        if data.len() > 32 * 1024 * 1024 {
            break;
        }
    }
    if data.is_empty() { None } else { Some(data) }
}

