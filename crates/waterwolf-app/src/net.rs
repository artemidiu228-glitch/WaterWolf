//! Small blocking HTTP GET helper built on WinHTTP (used by the update
//! checker and filter-list updater). Runs on background threads only.

#[cfg(target_os = "windows")]
pub fn http_get(url: &str, accept: Option<&str>, max_bytes: usize) -> Result<Vec<u8>, String> {
    http_get_with_headers(url, accept, max_bytes, &[])
}

#[cfg(target_os = "windows")]
pub fn http_get_with_headers(
    url: &str,
    accept: Option<&str>,
    max_bytes: usize,
    extra_headers: &[(&str, &str)],
) -> Result<Vec<u8>, String> {
    let mut header_text = String::new();
    if let Some(accept) = accept {
        header_text.push_str(&format!("Accept: {accept}\r\n"));
    }
    for (name, value) in extra_headers {
        header_text.push_str(&format!("{name}: {value}\r\n"));
    }
    http_get_inner(url, &header_text, max_bytes)
}

#[cfg(target_os = "windows")]
fn http_get_inner(url: &str, header_text: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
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

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    let parsed = url::Url::parse(url).map_err(|_| "некорректный адрес".to_owned())?;
    let host = parsed
        .host_str()
        .ok_or_else(|| "некорректный адрес".to_owned())?
        .to_owned();
    let secure = parsed.scheme() == "https";
    if !secure && parsed.scheme() != "http" {
        return Err("поддерживаются только http и https".to_owned());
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
    let agent = wide(&format!("Waterwolf/{}", crate::VERSION));
    let host_w = wide(&host);
    let verb = wide("GET");
    let object_w = wide(&object);
    let headers = if header_text.is_empty() {
        None
    } else {
        Some(wide(header_text))
    };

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
            return Err("не удалось запустить WinHTTP".to_owned());
        }
        WinHttpSetTimeouts(session, 5000, 10000, 10000, 30000);
        let connect = WinHttpConnect(session, host_w.as_ptr(), port, 0);
        if connect.is_null() {
            WinHttpCloseHandle(session);
            return Err("не удалось подключиться к серверу".to_owned());
        }
        let flags = if secure { WINHTTP_FLAG_SECURE } else { 0 };
        let request = WinHttpOpenRequest(
            connect,
            verb.as_ptr(),
            object_w.as_ptr(),
            null(),
            null(),
            null(),
            flags,
        );
        if request.is_null() {
            WinHttpCloseHandle(connect);
            WinHttpCloseHandle(session);
            return Err("не удалось создать запрос".to_owned());
        }
        let (header_ptr, header_len) = match &headers {
            Some(value) => (
                value.as_ptr() as *const u16,
                value.len().saturating_sub(1) as u32,
            ),
            None => (null(), 0),
        };
        let mut result = Ok(Vec::new());
        let sent = WinHttpSendRequest(request, header_ptr, header_len, null_mut(), 0, 0, 0) != 0
            && WinHttpReceiveResponse(request, null_mut()) != 0;
        if !sent {
            result = Err("сервер не отвечает".to_owned());
        } else {
            let mut status: u32 = 0;
            let mut status_len = std::mem::size_of::<u32>() as u32;
            let queried = WinHttpQueryHeaders(
                request,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                null(),
                (&mut status as *mut u32).cast(),
                &mut status_len,
                null_mut(),
            ) != 0;
            if queried && !(200..300).contains(&status) {
                result = Err(format!("сервер вернул ошибку HTTP {status}"));
            } else {
                let mut data = Vec::new();
                loop {
                    let mut available: u32 = 0;
                    if WinHttpQueryDataAvailable(request, &mut available) == 0 {
                        result = Err("соединение прервано".to_owned());
                        break;
                    }
                    if available == 0 {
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
                        result = Err("соединение прервано".to_owned());
                        break;
                    }
                    data.extend_from_slice(&chunk[..read as usize]);
                    if data.len() > max_bytes {
                        result = Err("ответ слишком большой".to_owned());
                        break;
                    }
                }
                if result.is_ok() {
                    result = Ok(data);
                }
            }
        }
        WinHttpCloseHandle(request);
        WinHttpCloseHandle(connect);
        WinHttpCloseHandle(session);
        result
    }
}

#[cfg(target_os = "macos")]
pub fn http_get(url: &str, accept: Option<&str>, max_bytes: usize) -> Result<Vec<u8>, String> {
    http_get_with_headers(url, accept, max_bytes, &[])
}

#[cfg(target_os = "macos")]
pub fn http_get_with_headers(
    url: &str,
    accept: Option<&str>,
    max_bytes: usize,
    extra_headers: &[(&str, &str)],
) -> Result<Vec<u8>, String> {
    use std::process::Command;
    let mut command = Command::new("/usr/bin/curl");
    command.args([
        "-fsSL",
        "--connect-timeout",
        "10",
        "--max-time",
        "60",
        "--max-filesize",
        &max_bytes.to_string(),
        "-A",
        &format!("Waterwolf/{}", crate::VERSION),
    ]);
    if let Some(accept) = accept {
        command.args(["-H", &format!("Accept: {accept}")]);
    }
    for (name, value) in extra_headers {
        command.args(["-H", &format!("{name}: {value}")]);
    }
    command.arg("--").arg(url);
    let output = command
        .output()
        .map_err(|err| format!("не удалось запустить curl: {err}"))?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(if detail.is_empty() {
            format!("curl завершился с ошибкой: {}", output.status)
        } else {
            format!("сервер не отвечает: {detail}")
        });
    }
    if output.stdout.len() > max_bytes {
        return Err("ответ слишком большой".to_owned());
    }
    Ok(output.stdout)
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub fn http_get(_url: &str, _accept: Option<&str>, _max_bytes: usize) -> Result<Vec<u8>, String> {
    Err("сетевые запросы доступны только в Windows- и macOS-сборках".to_owned())
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub fn http_get_with_headers(
    _url: &str,
    _accept: Option<&str>,
    _max_bytes: usize,
    _extra_headers: &[(&str, &str)],
) -> Result<Vec<u8>, String> {
    Err("сетевые запросы доступны только в Windows- и macOS-сборках".to_owned())
}
