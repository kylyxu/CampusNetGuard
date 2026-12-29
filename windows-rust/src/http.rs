use std::ffi::c_void;
use std::ptr::{null, null_mut};
use windows_sys::Win32::{Foundation::*, Networking::WinHttp::*, System::Registry::*};

use crate::adapter;

type Result<T> = std::result::Result<T, String>;

pub struct Handle(*mut c_void);
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}
impl Handle {
    fn new(raw: *mut c_void) -> Result<Self> {
        if raw.is_null() {
            Err(last_error())
        } else {
            Ok(Self(raw))
        }
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}

fn last_error() -> String {
    last_error_code(unsafe { GetLastError() })
}

fn last_error_code(code: u32) -> String {
    match code {
        12002 => "连接超时 (WinHTTP 12002)".into(),
        12007 => "无法解析域名 (WinHTTP 12007)".into(),
        12029 => "无法连接服务器 (WinHTTP 12029)".into(),
        12030 | 12031 | 12032 | 12152 | 12157 | 10053 | 10054 | 10061 => {
            format!("无法连接: 服务器关闭了连接 (错误 {code})")
        }
        _ => format!("HTTP连接错误({code})"),
    }
}

fn ensure(ok: i32) -> Result<()> {
    if ok == 0 {
        Err(last_error())
    } else {
        Ok(())
    }
}
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

struct ProxyConfig {
    enabled: bool,
    http_proxy: String,
    https_proxy: String,
    bypass: String,
}

fn read_reg_string(key: HKEY, name: windows_sys::core::PCWSTR) -> Option<String> {
    unsafe {
        let mut ty = 0u32;
        let mut size = 0u32;
        if RegQueryValueExW(key, name, null(), &mut ty, null_mut(), &mut size) != 0 {
            return None;
        }
        let mut buf = vec![0u16; (size as usize / 2) + 2];
        if RegQueryValueExW(
            key,
            name,
            null(),
            &mut ty,
            buf.as_mut_ptr().cast(),
            &mut size,
        ) != 0
        {
            return None;
        }
        let mut len = (size as usize) / 2;
        while len > 0 && buf[len - 1] == 0 {
            len -= 1;
        }
        Some(String::from_utf16_lossy(&buf[..len]))
    }
}

unsafe fn read_reg_dword(key: HKEY, name: windows_sys::core::PCWSTR) -> Option<u32> {
    let mut ty = 0u32;
    let mut value = 0u32;
    let mut size = 4u32;
    if RegQueryValueExW(
        key,
        name,
        null(),
        &mut ty,
        (&mut value as *mut u32).cast(),
        &mut size,
    ) == 0
    {
        Some(value)
    } else {
        None
    }
}

fn system_proxy() -> ProxyConfig {
    let mut out = ProxyConfig {
        enabled: false,
        http_proxy: String::new(),
        https_proxy: String::new(),
        bypass: String::new(),
    };
    unsafe {
        let mut key: HKEY = null_mut();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            wide("Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings").as_ptr(),
            0,
            KEY_READ,
            &mut key,
        ) == 0
        {
            let enabled = read_reg_dword(key, wide("ProxyEnable").as_ptr()).unwrap_or(0) != 0;
            if enabled {
                if let Some(server) = read_reg_string(key, wide("ProxyServer").as_ptr()) {
                    out.enabled = true;
                    if server.contains('=') {
                        for part in server.split(';') {
                            if let Some((k, v)) = part.split_once('=') {
                                match k.trim().to_ascii_lowercase().as_str() {
                                    "http" => out.http_proxy = v.trim().to_string(),
                                    "https" => out.https_proxy = v.trim().to_string(),
                                    _ => {}
                                }
                            }
                        }
                        if out.https_proxy.is_empty() {
                            out.https_proxy = out.http_proxy.clone();
                        }
                    } else {
                        out.http_proxy = server.clone();
                        out.https_proxy = server;
                    }
                }
                if let Some(bypass) = read_reg_string(key, wide("ProxyOverride").as_ptr()) {
                    out.bypass = bypass;
                }
            }
            RegCloseKey(key);
        }
    }
    out
}

fn env_var_ci(names: &[&str]) -> Option<String> {
    std::env::vars().find_map(|(k, v)| {
        let kl = k.to_ascii_lowercase();
        if names.iter().any(|n| *n == kl) && !v.trim().is_empty() {
            Some(v.trim().to_string())
        } else {
            None
        }
    })
}

fn host_matches(host_port: &str, pattern: &str) -> bool {
    let host_only = host_port
        .split(':')
        .next()
        .unwrap_or(host_port)
        .trim_matches(|c| c == '[' || c == ']')
        .to_ascii_lowercase();
    let p = pattern.trim().to_ascii_lowercase();
    if p.is_empty() {
        return false;
    }
    let p_host = p.split(':').next().unwrap_or(&p);
    if p_host == "*" || p_host == host_only {
        return true;
    }
    if let Some(suf) = p_host.strip_prefix("*.") {
        return host_only.ends_with(&format!(".{suf}"));
    }
    if let Some(suf) = p_host.strip_prefix('.') {
        return host_only == suf || host_only.ends_with(&format!(".{suf}"));
    }
    host_only.ends_with(&format!(".{p_host}"))
}

pub(crate) fn proxy_for_url(url: &str) -> Option<String> {
    let is_https = url.to_ascii_lowercase().starts_with("https://");
    let rest = url.split_once("://").map(|x| x.1).unwrap_or(url);
    let host_port = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host_port.split(':').next().unwrap_or(host_port);
    if host.eq_ignore_ascii_case("localhost") {
        return None;
    }

    let no_proxy = env_var_ci(&["no_proxy"]);
    let sys = system_proxy();
    if let Some(np) = no_proxy {
        if np.trim() == "*" {
            return None;
        }
        if np.split(',').any(|p| host_matches(host_port, p)) {
            return None;
        }
    } else if sys.bypass.split(';').any(|p| host_matches(host_port, p)) {
        return None;
    }
    // Windows <local> 规则：不含点的短主机名直连
    if sys.bypass.contains("<local>") && !host.contains('.') {
        return None;
    }

    let env_proxy = if is_https {
        env_var_ci(&["https_proxy"]).or_else(|| env_var_ci(&["http_proxy"]))
    } else {
        env_var_ci(&["http_proxy"])
    };
    if env_proxy.is_some() {
        return env_proxy;
    }
    if sys.enabled {
        let s = if is_https && !sys.https_proxy.is_empty() {
            sys.https_proxy
        } else {
            sys.http_proxy
        };
        if !s.is_empty() {
            return Some(s);
        }
    }
    None
}

pub struct Session {
    handle: Handle,
}

struct Response {
    status: u32,
    url: String,
    location: Option<String>,
    content_type: Option<String>,
    bytes: Vec<u8>,
}

pub struct HeadInfo {
    pub status: u32,
    pub location: Option<String>,
    pub content_type: Option<String>,
}

enum StepError {
    Http(String),
    Other(String),
}

fn last_code() -> u32 {
    unsafe { GetLastError() }
}

impl Session {
    pub fn new() -> Result<Self> {
        Self::with_timeout(5000)
    }

    pub fn with_timeout(ms: i32) -> Result<Self> {
        unsafe {
            let handle = Handle::new(WinHttpOpen(
                wide("Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/120.0.0.0").as_ptr(),
                WINHTTP_ACCESS_TYPE_NO_PROXY,
                null(),
                null(),
                0,
            ))?;
            ensure(WinHttpSetTimeouts(handle.0, ms, ms, ms, ms))?;
            Ok(Self { handle })
        }
    }

    fn request(
        &self,
        method: &str,
        url: &str,
        body: &str,
        headers: &str,
        allow_redirects: bool,
    ) -> Result<Response> {
        if url.chars().any(char::is_control) || url.len() > 16384 {
            return Err("Invalid URL".into());
        }
        let mut current_method = method.to_string();
        let mut current_body = body.to_string();
        let mut current = url.to_string();
        let mut redirect_count: u32 = 0;

        loop {
            match self.single_hop(
                &current_method,
                &current,
                &current_body,
                headers,
                allow_redirects,
            ) {
                Ok(resp) => {
                    if allow_redirects && matches!(resp.status, 301 | 302 | 303 | 307 | 308) {
                        if let Some(loc) = resp.location.clone() {
                            if !loc.is_empty() {
                                if redirect_count >= 30 {
                                    return Err("TooManyRedirects".into());
                                }
                                redirect_count += 1;
                                current = resolve_url(&current, &loc);
                                if (resp.status == 301 || resp.status == 302 || resp.status == 303)
                                    && current_method != "HEAD"
                                {
                                    current_method = "GET".into();
                                    current_body.clear();
                                }
                                continue;
                            }
                        }
                    }
                    return Ok(resp);
                }
                // requests' HTTPAdapter uses Retry(0, read=False) by default. A failed
                // probe must reach check_internet immediately; retrying here can hide an
                // outage when a later attempt reaches a captive-portal response.
                Err(StepError::Http(msg)) => return Err(msg),
                Err(StepError::Other(msg)) => return Err(msg),
            }
        }
    }

    fn single_hop(
        &self,
        current_method: &str,
        current: &str,
        current_body: &str,
        headers: &str,
        _allow_redirects: bool,
    ) -> std::result::Result<Response, StepError> {
        unsafe {
            let url_w = wide(current);
            let mut parts = URL_COMPONENTS {
                dwStructSize: size_of::<URL_COMPONENTS>() as u32,
                dwHostNameLength: u32::MAX,
                dwUrlPathLength: u32::MAX,
                dwExtraInfoLength: u32::MAX,
                ..Default::default()
            };
            if WinHttpCrackUrl(url_w.as_ptr(), 0, 0, &mut parts) == 0 {
                return Err(StepError::Other("Invalid URL".into()));
            }
            if parts.dwHostNameLength == 0 {
                return Err(StepError::Other("Invalid URL".into()));
            }
            let mut host: Vec<u16> =
                std::slice::from_raw_parts(parts.lpszHostName, parts.dwHostNameLength as usize)
                    .to_vec();
            host.push(0);

            let path_raw =
                std::slice::from_raw_parts(parts.lpszUrlPath, parts.dwUrlPathLength as usize)
                    .to_vec();
            let extra_raw =
                std::slice::from_raw_parts(parts.lpszExtraInfo, parts.dwExtraInfoLength as usize)
                    .to_vec();
            let mut path: Vec<u16> = path_raw.into_iter().chain(extra_raw).collect();
            if let Some(pos) = path.iter().position(|v| *v == b'#' as u16) {
                path.truncate(pos);
            }
            if path.first() != Some(&(b'/' as u16)) {
                path.insert(0, b'/' as u16);
            }
            path.push(0);

            let flags = match parts.nScheme {
                WINHTTP_INTERNET_SCHEME_HTTPS => WINHTTP_FLAG_SECURE,
                WINHTTP_INTERNET_SCHEME_HTTP => 0,
                _ => return Err(StepError::Other(format!("InvalidSchema: {current}"))),
            };
            let connection =
                Handle::new(WinHttpConnect(self.handle.0, host.as_ptr(), parts.nPort, 0)).map_err(
                    |_| {
                        StepError::Http(format!(
                            "创建连接句柄失败: {}",
                            last_error_code(last_code())
                        ))
                    },
                )?;
            let method_w = wide(current_method);
            let request = Handle::new(WinHttpOpenRequest(
                connection.0,
                method_w.as_ptr(),
                path.as_ptr(),
                null(),
                null(),
                null(),
                flags,
            ))
            .map_err(|_| {
                StepError::Http(format!(
                    "创建请求句柄失败: {}",
                    last_error_code(last_code())
                ))
            })?;

            let policy = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
            if WinHttpSetOption(
                request.0,
                WINHTTP_OPTION_REDIRECT_POLICY,
                (&raw const policy).cast(),
                4,
            ) == 0
            {
                return Err(StepError::Http(format!(
                    "设置禁止重定向失败: {}",
                    last_error_code(last_code())
                )));
            }
            // Enable automatic decompression (GZIP / DEFLATE) like requests.
            let decomp: u32 = WINHTTP_DECOMPRESSION_FLAG_GZIP | WINHTTP_DECOMPRESSION_FLAG_DEFLATE;
            if WinHttpSetOption(
                request.0,
                WINHTTP_OPTION_DECOMPRESSION,
                (&raw const decomp).cast(),
                4,
            ) == 0
            {
                return Err(StepError::Http(format!(
                    "启用响应解压失败: {}",
                    last_error_code(last_code())
                )));
            }

            let proxy_server_w = proxy_for_url(current).map(|s| wide(&s));
            let access_type: u32 = if proxy_server_w.is_some() {
                WINHTTP_ACCESS_TYPE_NAMED_PROXY
            } else {
                WINHTTP_ACCESS_TYPE_NO_PROXY
            };
            let info = WINHTTP_PROXY_INFO {
                dwAccessType: access_type,
                lpszProxy: proxy_server_w
                    .as_ref()
                    .map_or(null_mut(), |v| v.as_ptr() as *mut u16),
                lpszProxyBypass: null_mut(),
            };
            if WinHttpSetOption(
                request.0,
                WINHTTP_OPTION_PROXY,
                (&raw const info).cast(),
                size_of::<WINHTTP_PROXY_INFO>() as u32,
            ) == 0
            {
                return Err(StepError::Http(format!(
                    "设置 HTTP 代理失败: {}",
                    last_error_code(last_code())
                )));
            }

            let headers_w = wide(headers);
            let len = current_body.len() as u32;
            if WinHttpSendRequest(
                request.0,
                headers_w.as_ptr(),
                headers_w.len() as u32 - 1,
                if len == 0 {
                    null()
                } else {
                    current_body.as_ptr().cast()
                },
                len,
                len,
                0,
            ) == 0
            {
                let c = last_code();
                return Err(StepError::Http(format!(
                    "发送请求失败: {}",
                    last_error_code(c)
                )));
            }
            if WinHttpReceiveResponse(request.0, null_mut()) == 0 {
                let c = last_code();
                return Err(StepError::Http(format!(
                    "接收响应失败: {}",
                    last_error_code(c)
                )));
            }

            let mut status = 0u32;
            let mut status_len = 4u32;
            if WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                null(),
                (&raw mut status).cast(),
                &mut status_len,
                null_mut(),
            ) == 0
            {
                return Err(StepError::Http(format!(
                    "读取 HTTP 状态码失败: {}",
                    last_error_code(last_code())
                )));
            }
            if status == 0 {
                return Err(StepError::Http("读取 HTTP 状态码失败: 状态码为 0".into()));
            }

            let location = header_value(request.0, WINHTTP_QUERY_LOCATION);
            let content_type = header_value(request.0, WINHTTP_QUERY_CONTENT_TYPE);

            let bytes = read_body(&request)
                .map_err(|error| StepError::Other(format!("读取响应内容失败: {error}")))?;

            let mut final_url = current.to_string();
            let mut final_buf = vec![0u16; 16384];
            let mut final_len = (final_buf.len() * 2) as u32;
            if WinHttpQueryOption(
                request.0,
                WINHTTP_OPTION_URL,
                final_buf.as_mut_ptr().cast(),
                &mut final_len,
            ) != 0
            {
                let chars = (final_len as usize / 2).min(final_buf.len());
                final_url = String::from_utf16_lossy(&final_buf[..chars])
                    .trim_end_matches('\0')
                    .to_string();
            }

            Ok(Response {
                status,
                url: final_url,
                location,
                content_type,
                bytes,
            })
        }
    }

    pub fn post_raw(
        &self,
        url: &str,
        body: &str,
        extra_headers: &str,
        chrome_ua: bool,
    ) -> Result<(u32, Vec<u8>)> {
        let ua = if chrome_ua {
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/120.0.0.0"
        } else {
            "python-requests/2.34.2"
        };
        let headers = format!("User-Agent: {ua}\r\nAccept-Encoding: gzip, deflate\r\nAccept: */*\r\nConnection: keep-alive\r\nContent-Type: application/x-www-form-urlencoded\r\n{extra_headers}");
        let response = self.request("POST", url, body, &headers, true)?;
        Ok((response.status, response.bytes))
    }

    pub fn head(&self, url: &str) -> Result<HeadInfo> {
        let headers = "User-Agent: python-requests/2.34.2\r\nAccept-Encoding: gzip, deflate\r\nAccept: */*\r\nConnection: keep-alive\r\n";
        let response = self.request("HEAD", url, "", headers, false)?;
        Ok(HeadInfo {
            status: response.status,
            location: response.location,
            content_type: response.content_type,
        })
    }

    pub fn redirected(&self, url: &str) -> Result<String> {
        let response = self.request(
            "GET",
            url,
            "",
            "User-Agent: python-requests/2.34.2\r\nAccept-Encoding: gzip, deflate\r\nAccept: */*\r\nConnection: keep-alive\r\n",
            true,
        )?;
        Ok(response.url)
    }
}

unsafe fn header_value(request: *mut c_void, index: u32) -> Option<String> {
    let mut len = 0u32;
    if WinHttpQueryHeaders(request, index, null(), null_mut(), &mut len, null_mut()) == 0
        && GetLastError() != ERROR_INSUFFICIENT_BUFFER
    {
        return None;
    }
    let mut buf = vec![0u16; (len as usize / 2) + 1];
    if WinHttpQueryHeaders(
        request,
        index,
        null(),
        buf.as_mut_ptr().cast(),
        &mut len,
        null_mut(),
    ) != 0
    {
        Some(
            String::from_utf16_lossy(&buf[..(len as usize / 2)])
                .trim_end_matches('\0')
                .to_string(),
        )
    } else {
        None
    }
}

fn read_body(request: &Handle) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut buffer = [0u8; 4096];
    unsafe {
        loop {
            let mut n = 0;
            ensure(WinHttpReadData(
                request.0,
                buffer.as_mut_ptr().cast(),
                buffer.len() as u32,
                &mut n,
            ))?;
            if n == 0 {
                break;
            }
            if bytes.len() + n as usize > 8 * 1024 * 1024 {
                return Err("响应过大".into());
            }
            bytes.extend_from_slice(&buffer[..n as usize]);
        }
    }
    Ok(bytes)
}

fn resolve_url(base: &str, loc: &str) -> String {
    if loc.starts_with("http://") || loc.starts_with("https://") {
        return loc.to_string();
    }
    let Some(scheme_end) = base.find("://") else {
        return loc.to_string();
    };
    let authority_end = base[scheme_end + 3..]
        .find('/')
        .map(|i| scheme_end + 3 + i)
        .unwrap_or(base.len());
    let authority = &base[..authority_end];
    if loc.starts_with('/') {
        return format!("{authority}{loc}");
    }
    let path = &base[authority_end..];
    let dir = path.rfind('/').map(|i| &path[..=i]).unwrap_or("/");
    format!("{authority}{dir}{loc}")
}

pub fn decode_login(bytes: Vec<u8>) -> String {
    adapter::gbk_strict(&bytes).unwrap_or_else(|| String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::time::{Duration, Instant};

    #[test]
    fn head_failure_is_not_retried() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let started = Instant::now();
            let mut accepted = 0;
            while started.elapsed() < Duration::from_millis(800) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        accepted += 1;
                        drop(stream);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
            accepted
        });

        let session = Session::with_timeout(300).unwrap();
        let result = session.head(&format!("http://127.0.0.1:{port}/probe"));
        assert!(result.is_err());
        assert_eq!(server.join().unwrap(), 1);
    }
}
