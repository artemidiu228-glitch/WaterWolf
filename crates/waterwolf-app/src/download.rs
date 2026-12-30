//! Background file downloads for "Сохранить ссылку как…" and "Сохранить
//! изображение как…" (WinHTTP streaming to disk), with progress shared with
//! the UI thread and a cancel flag. The shell performs the transfer itself and
//! keeps a journal in `downloads.json`.

#[cfg(target_os = "windows")]
use std::fs::File;
#[cfg(target_os = "windows")]
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, PartialEq)]
pub enum DownloadState {
    Active,
    Done,
    Failed(String),
    Cancelled,
}

#[derive(Clone)]
pub struct DownloadHandle {
    pub received: Arc<AtomicU64>,
    pub total: Arc<AtomicU64>,
    pub cancel: Arc<AtomicBool>,
    pub paused: Arc<AtomicBool>,
    pub state: Arc<Mutex<DownloadState>>,
}

impl DownloadHandle {
    pub fn state(&self) -> DownloadState {
        self.state
            .lock()
            .map(|state| state.clone())
            .unwrap_or_else(|_| DownloadState::Failed("ошибка".to_owned()))
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn pause(&self) {
        self.paused.store(true, Ordering::Relaxed);
    }

    pub fn resume(&self) {
        self.paused.store(false, Ordering::Relaxed);
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }
}

/// File name to suggest in the "Сохранить как" dialog: last path segment of
/// the URL, percent-decoded and stripped of characters Windows rejects.
pub fn suggested_filename(url: &str) -> String {
    let parsed = url::Url::parse(url).ok();
    let segment = parsed
        .as_ref()
        .and_then(|url| url.path_segments())
        .and_then(|mut segments| segments.next_back())
        .filter(|segment| !segment.is_empty())
        .map(percent_decode);
    let name = segment.map(|name| sanitize(&name)).unwrap_or_default();
    if !name.is_empty() {
        return name;
    }
    let host = parsed
        .as_ref()
        .and_then(|url| url.host_str())
        .map(|host| sanitize(host.trim_start_matches("www.")))
        .unwrap_or_default();
    if host.is_empty() {
        "download".to_owned()
    } else {
        host
    }
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let Ok(value) = u8::from_str_radix(&input[index + 1..index + 3], 16) {
                out.push(value);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn sanitize(name: &str) -> String {
    name.chars()
        .filter(|ch| !matches!(ch, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') && !ch.is_control())
        .collect::<String>()
        .trim()
        .trim_end_matches('.')
        .to_owned()
}

/// Spawn a background download. Progress is published through the returned
/// handle; the event loop is woken as data arrives.
pub fn spawn_download(
    url: &str,
    dest: PathBuf,
    wake: egui::Context,
) -> DownloadHandle {
    spawn_download_resume(url, dest, false, wake)
}

/// Spawn a background download. With `resume = true` an existing partial file
/// is continued with an HTTP Range request (falling back to a full restart
/// when the server ignores Range).
pub fn spawn_download_resume(
    url: &str,
    dest: PathBuf,
    resume: bool,
    wake: egui::Context,
) -> DownloadHandle {
    let handle = DownloadHandle {
        received: Arc::new(AtomicU64::new(0)),
        total: Arc::new(AtomicU64::new(0)),
        cancel: Arc::new(AtomicBool::new(false)),
        paused: Arc::new(AtomicBool::new(false)),
        state: Arc::new(Mutex::new(DownloadState::Active)),
    };
    let worker = handle.clone();
    let url = url.to_owned();
    let _ = std::thread::Builder::new()
        .name("download".into())
        .spawn(move || {
            let outcome = fetch_to_file(&url, &dest, &worker, &wake, resume);
            let state = match outcome {
                Ok(()) => DownloadState::Done,
                Err(Outcome::Cancelled) => {
                    let _ = std::fs::remove_file(&dest);
                    DownloadState::Cancelled
                },
                Err(Outcome::Failed(message)) => DownloadState::Failed(message),
            };
            if let Ok(mut slot) = worker.state.lock() {
                *slot = state;
            }
            wake.request_repaint();
        });
    handle
}

enum Outcome {
    Cancelled,
    Failed(String),
}

#[cfg(target_os = "windows")]
fn fetch_to_file(
    url: &str,
    dest: &PathBuf,
    handle: &DownloadHandle,
    wake: &egui::Context,
    resume: bool,
) -> Result<(), Outcome> {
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
    const WINHTTP_QUERY_CONTENT_LENGTH: u32 = 5;
    const WINHTTP_QUERY_FLAG_NUMBER: u32 = 0x2000_0000;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    let parsed = url::Url::parse(url).map_err(|_| Outcome::Failed("некорректный адрес".to_owned()))?;
    let host = parsed
        .host_str()
        .ok_or_else(|| Outcome::Failed("некорректный адрес".to_owned()))?
        .to_owned();
    let secure = parsed.scheme() == "https";
    if !secure && parsed.scheme() != "http" {
        return Err(Outcome::Failed("поддерживаются только http и https".to_owned()));
    }
    let port = parsed.port().unwrap_or(if secure { 443 } else { 80 });
    let mut object = parsed.path().to_owned();
    if object.is_empty() {
        object.push('/');
    }
    if let Some(query) = parsed.query() {
        object.push('?');
        object.push_str(query);
    }

    let agent = wide("Mozilla/5.0 (Windows NT 10.0; Win64; x64) Waterwolf/0.1");
    let host_w = wide(&host);
    let verb = wide("GET");
    let object_w = wide(&object);
    let resume_offset = if resume {
        std::fs::metadata(dest).map(|meta| meta.len()).unwrap_or(0)
    } else {
        0
    };

    unsafe {
        let mut session = WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, null(), null(), 0);
        if session.is_null() {
            session = WinHttpOpen(agent.as_ptr(), 0, null(), null(), 0);
        }
        if session.is_null() {
            return Err(Outcome::Failed("не удалось запустить WinHTTP".to_owned()));
        }
        WinHttpSetTimeouts(session, 5000, 10000, 10000, 30000);
        let connect = WinHttpConnect(session, host_w.as_ptr(), port, 0);
        if connect.is_null() {
            WinHttpCloseHandle(session);
            return Err(Outcome::Failed("не удалось подключиться к серверу".to_owned()));
        }
        let flags = if secure { WINHTTP_FLAG_SECURE } else { 0 };
        let request = WinHttpOpenRequest(connect, verb.as_ptr(), object_w.as_ptr(), null(), null(), null(), flags);
        if request.is_null() {
            WinHttpCloseHandle(connect);
            WinHttpCloseHandle(session);
            return Err(Outcome::Failed("не удалось создать запрос".to_owned()));
        }

        let mut outcome = Ok(());
        let range_header = if resume_offset > 0 {
            wide(&format!("Range: bytes={resume_offset}-\r\n"))
        } else {
            Vec::new()
        };
        let sent = WinHttpSendRequest(
            request,
            if range_header.is_empty() { null() } else { range_header.as_ptr() },
            if range_header.is_empty() { 0 } else { (range_header.len() - 1) as u32 },
            null_mut(),
            0,
            0,
            0,
        ) != 0
            && WinHttpReceiveResponse(request, null_mut()) != 0;
        if !sent {
            outcome = Err(Outcome::Failed("сервер не отвечает".to_owned()));
        } else {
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
            if queried && !(200..300).contains(&status) {
                outcome = Err(Outcome::Failed(format!("сервер вернул ошибку HTTP {status}")));
            } else {
                let mut offset = resume_offset;
                if status == 200 && offset > 0 {
                    offset = 0;
                }
                let mut file = if offset > 0 {
                    std::fs::OpenOptions::new()
                        .append(true)
                        .open(dest)
                        .map_err(|error| Outcome::Failed(format!("не удалось открыть файл: {error}")))?
                } else {
                    File::create(dest).map_err(|error| Outcome::Failed(format!("не удалось создать файл: {error}")))?
                };
                handle.received.store(offset, Ordering::Relaxed);
                let mut length: u64 = 0;
                let mut length_len: u32 = std::mem::size_of::<u64>() as u32;
                if WinHttpQueryHeaders(
                    request,
                    WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER,
                    null(),
                    (&mut length as *mut u64).cast(),
                    &mut length_len,
                    null_mut(),
                ) != 0
                {
                    handle.total.store(if status == 206 { length + offset } else { length }, Ordering::Relaxed);
                }
                let _ = file.flush();
                let mut last_wake = std::time::Instant::now();
                loop {
                    if handle.cancel.load(Ordering::Relaxed) {
                        outcome = Err(Outcome::Cancelled);
                        break;
                    }
                    if handle.paused.load(Ordering::Relaxed) {
                        wake.request_repaint();
                        std::thread::sleep(std::time::Duration::from_millis(120));
                        continue;
                    }
                    let mut available: u32 = 0;
                    if WinHttpQueryDataAvailable(request, &mut available) == 0 {
                        outcome = Err(Outcome::Failed("соединение прервано".to_owned()));
                        break;
                    }
                    if available == 0 {
                        break;
                    }
                    let mut chunk = vec![0u8; available.min(64 * 1024) as usize];
                    let mut read: u32 = 0;
                    if WinHttpReadData(request, chunk.as_mut_ptr().cast(), chunk.len() as u32, &mut read) == 0 || read == 0 {
                        outcome = Err(Outcome::Failed("соединение прервано".to_owned()));
                        break;
                    }
                    if let Err(error) = file.write_all(&chunk[..read as usize]) {
                        outcome = Err(Outcome::Failed(format!("ошибка записи: {error}")));
                        break;
                    }
                    handle.received.fetch_add(read as u64, Ordering::Relaxed);
                    if last_wake.elapsed().as_millis() >= 120 {
                        last_wake = std::time::Instant::now();
                        wake.request_repaint();
                    }
                }
            }
        }
        WinHttpCloseHandle(request);
        WinHttpCloseHandle(connect);
        WinHttpCloseHandle(session);
        outcome
    }
}

#[cfg(target_os = "macos")]
fn fetch_to_file(
    url: &str,
    dest: &PathBuf,
    handle: &DownloadHandle,
    wake: &egui::Context,
    resume: bool,
) -> Result<(), Outcome> {
    use std::process::{Command, Stdio};
    use std::time::Duration;
    let mut args: Vec<String> = vec!["-fsSL".to_owned()];
    if resume && std::fs::metadata(dest).map(|meta| meta.len() > 0).unwrap_or(false) {
        args.push("-C".to_owned());
        args.push("-".to_owned());
    }
    args.extend([
            "--connect-timeout".to_owned(),
            "15".to_owned(),
            "--retry".to_owned(),
            "2".to_owned(),
            "-A".to_owned(),
            format!("Waterwolf/{}", crate::VERSION),
            "-o".to_owned(),
            dest.to_string_lossy().into_owned(),
            "--".to_owned(),
            url.to_owned(),
        ]);
    let mut child = Command::new("/usr/bin/curl")
        .args(&args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| Outcome::Failed(format!("не удалось запустить curl: {err}")))?;
    loop {
        if handle.cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Outcome::Cancelled);
        }
        if let Ok(meta) = std::fs::metadata(dest) {
            let size = meta.len();
            handle.received.store(size, Ordering::Relaxed);
            if handle.total.load(Ordering::Relaxed) == 0 && size > 0 {
                handle.total.store(size, Ordering::Relaxed);
            }
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                if status.success() {
                    if let Ok(meta) = std::fs::metadata(dest) {
                        handle.received.store(meta.len(), Ordering::Relaxed);
                        handle.total.store(meta.len(), Ordering::Relaxed);
                    }
                    return Ok(());
                }
                return Err(Outcome::Failed("загрузка не удалась".to_owned()));
            },
            Ok(None) => {
                wake.request_repaint();
                std::thread::sleep(Duration::from_millis(200));
            },
            Err(err) => return Err(Outcome::Failed(err.to_string())),
        }
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn fetch_to_file(
    _url: &str,
    _dest: &PathBuf,
    _handle: &DownloadHandle,
    _wake: &egui::Context,
    _resume: bool,
) -> Result<(), Outcome> {
    Err(Outcome::Failed("загрузки поддерживаются только в Windows- и macOS-сборках".to_owned()))
}
