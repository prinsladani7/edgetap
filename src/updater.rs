//! Privacy-respecting GitHub Releases updater using Windows `winhttp.dll` and `bcrypt.dll`.
//!
//! - Sends **zero** user data, IDs, telemetry, or system info (only `User-Agent: EdgeTap/<ver>`).
//! - Queries `/repos/prinsladani7/edgetap/releases?per_page=8` so published pre-releases are found.
//! - Enforces HTTPS + strict GitHub host allowlist on **every** redirect hop.
//! - Verifies SHA-256 of downloaded `EdgeTap.exe` via Windows `BCrypt` before launching.
//! - Never installs silently on its own; only runs when the user explicitly clicks Update.

use std::path::{Path, PathBuf};

pub const GITHUB_REPO_RELEASES_API: &str =
    "https://api.github.com/repos/prinsladani7/edgetap/releases?per_page=8";
pub const GITHUB_RELEASES_PAGE: &str = "https://github.com/prinsladani7/edgetap/releases";
pub const UPDATE_CHECK_INTERVAL_SECS: u64 = 6 * 60 * 60; // 6 hours ("a few times a day")
pub const MAX_SETUP_DOWNLOAD_BYTES: u64 = 25 * 1024 * 1024;
const MAX_JSON_BYTES: u64 = 512 * 1024;
const MAX_REDIRECTS: usize = 4;

const ALLOWED_UPDATE_HOSTS: &[&str] = &[
    "api.github.com",
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub tag_name: String,
    pub version: String,
    pub html_url: String,
    pub setup_url: Option<String>,
    pub setup_size: u64,
    pub setup_sha256: Option<String>,
    pub sha256_file_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateStatus {
    NotChecked,
    Checking,
    UpToDate {
        checked_at: String,
    },
    UpdateAvailable {
        info: ReleaseInfo,
        checked_at: String,
    },
    Downloading {
        version: String,
        percent: u8,
    },
    ReadyToInstall {
        version: String,
        path: PathBuf,
    },
    Error {
        message: String,
    },
}

/// Parse `v0.17.0` or `0.17.0` into `(0, 17, 0)`. Rejects pre-release suffixes with non-digits safely.
pub fn parse_semver(raw: &str) -> Option<(u32, u32, u32)> {
    let s = raw.trim().trim_start_matches(['v', 'V']);
    let core = s.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next()?.parse::<u32>().ok()?;
    let patch = parts.next()?.parse::<u32>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

pub fn is_newer_version(candidate: &str, current: &str) -> bool {
    match (parse_semver(candidate), parse_semver(current)) {
        (Some(c), Some(cur)) => c > cur,
        _ => false,
    }
}

/// Validate that a URL is strictly HTTPS targeting an allowlisted GitHub host.
pub fn parse_allowed_https_url(url: &str) -> Option<(String, String)> {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }
    let rest = trimmed.strip_prefix("https://").or_else(|| {
        trimmed
            .get(..8)
            .filter(|h| h.eq_ignore_ascii_case("https://"))
            .map(|_| &trimmed[8..])
    })?;
    let (host_port, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    let host = host_port.split(':').next()?.trim().to_ascii_lowercase();
    if host_port.contains(':') && !host_port.ends_with(":443") {
        return None;
    }
    if host.contains('@') || !ALLOWED_UPDATE_HOSTS.contains(&host.as_str()) {
        return None;
    }
    Some((host, path.to_string()))
}

pub fn parse_sha256_file(content: &str) -> Option<String> {
    let token = content.split_whitespace().next()?.trim();
    let hex = token
        .strip_prefix("sha256:")
        .or_else(|| token.strip_prefix("SHA256:"))
        .unwrap_or(token);
    if hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(hex.to_ascii_lowercase())
    } else {
        None
    }
}

/// Minimal strict JSON value AST (avoids pulling `serde_json` into the tiny native binary).
#[derive(Debug, Clone)]
enum JsonVal {
    Null,
    Bool(bool),
    Num(u64),
    Str(String),
    Arr(Vec<JsonVal>),
    Obj(Vec<(String, JsonVal)>),
}

impl JsonVal {
    fn get(&self, key: &str) -> Option<&JsonVal> {
        match self {
            Self::Obj(pairs) => pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s),
            _ => None,
        }
    }
    fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }
    fn as_u64(&self) -> Option<u64> {
        match self {
            Self::Num(n) => Some(*n),
            _ => None,
        }
    }
    fn as_arr(&self) -> Option<&[JsonVal]> {
        match self {
            Self::Arr(a) => Some(a),
            _ => None,
        }
    }
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            bytes: src.as_bytes(),
            pos: 0,
        }
    }

    fn skip_ws(&mut self) {
        while let Some(&b) = self.bytes.get(self.pos) {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn parse_val(&mut self, depth: usize) -> Option<JsonVal> {
        if depth > 24 {
            return None;
        }
        self.skip_ws();
        match *self.bytes.get(self.pos)? {
            b'"' => self.parse_str().map(JsonVal::Str),
            b'{' => self.parse_obj(depth + 1),
            b'[' => self.parse_arr(depth + 1),
            b't' => self.eat(b"true").map(|()| JsonVal::Bool(true)),
            b'f' => self.eat(b"false").map(|()| JsonVal::Bool(false)),
            b'n' => self.eat(b"null").map(|()| JsonVal::Null),
            b'-' | b'0'..=b'9' => self.parse_num(),
            _ => None,
        }
    }

    fn eat(&mut self, lit: &[u8]) -> Option<()> {
        if self.bytes.get(self.pos..self.pos + lit.len()) == Some(lit) {
            self.pos += lit.len();
            Some(())
        } else {
            None
        }
    }

    fn parse_str(&mut self) -> Option<String> {
        if *self.bytes.get(self.pos)? != b'"' {
            return None;
        }
        self.pos += 1;
        let mut out = String::new();
        while let Some(&b) = self.bytes.get(self.pos) {
            self.pos += 1;
            match b {
                b'"' => return Some(out),
                b'\\' => {
                    let esc = *self.bytes.get(self.pos)?;
                    self.pos += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000C}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let hex = self.bytes.get(self.pos..self.pos + 4)?;
                            let code = std::str::from_utf8(hex)
                                .ok()
                                .and_then(|h| u32::from_str_radix(h, 16).ok())?;
                            self.pos += 4;
                            if let Some(ch) = char::from_u32(code) {
                                out.push(ch);
                            }
                        }
                        _ => return None,
                    }
                }
                c if c < 0x80 => out.push(c as char),
                _ => {
                    let start = self.pos - 1;
                    while self
                        .bytes
                        .get(self.pos)
                        .is_some_and(|&x| (x & 0xC0) == 0x80)
                    {
                        self.pos += 1;
                    }
                    let slice = std::str::from_utf8(self.bytes.get(start..self.pos)?).ok()?;
                    out.push_str(slice);
                }
            }
        }
        None
    }

    fn parse_num(&mut self) -> Option<JsonVal> {
        let start = self.pos;
        let is_neg = self.bytes.get(self.pos) == Some(&b'-');
        if is_neg {
            self.pos += 1;
        }
        while let Some(&b) = self.bytes.get(self.pos) {
            if matches!(b, b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-') {
                self.pos += 1;
            } else {
                break;
            }
        }
        let s = std::str::from_utf8(self.bytes.get(start..self.pos)?).ok()?;
        let n = if is_neg {
            0
        } else {
            s.parse::<u64>().unwrap_or(0)
        };
        Some(JsonVal::Num(n))
    }

    fn parse_arr(&mut self, depth: usize) -> Option<JsonVal> {
        self.pos += 1; // '['
        let mut items = Vec::new();
        self.skip_ws();
        if self.bytes.get(self.pos) == Some(&b']') {
            self.pos += 1;
            return Some(JsonVal::Arr(items));
        }
        loop {
            items.push(self.parse_val(depth)?);
            self.skip_ws();
            match *self.bytes.get(self.pos)? {
                b',' => self.pos += 1,
                b']' => {
                    self.pos += 1;
                    return Some(JsonVal::Arr(items));
                }
                _ => return None,
            }
        }
    }

    fn parse_obj(&mut self, depth: usize) -> Option<JsonVal> {
        self.pos += 1; // '{'
        let mut pairs = Vec::new();
        self.skip_ws();
        if self.bytes.get(self.pos) == Some(&b'}') {
            self.pos += 1;
            return Some(JsonVal::Obj(pairs));
        }
        loop {
            self.skip_ws();
            let k = self.parse_str()?;
            self.skip_ws();
            if *self.bytes.get(self.pos)? != b':' {
                return None;
            }
            self.pos += 1;
            let v = self.parse_val(depth)?;
            pairs.push((k, v));
            self.skip_ws();
            match *self.bytes.get(self.pos)? {
                b',' => self.pos += 1,
                b'}' => {
                    self.pos += 1;
                    return Some(JsonVal::Obj(pairs));
                }
                _ => return None,
            }
        }
    }
}

/// Pick the highest-version published (non-draft) GitHub release from the Releases API JSON array.
pub fn parse_github_releases_json(json: &str) -> Option<ReleaseInfo> {
    let mut parser = JsonParser::new(json);
    let root = parser.parse_val(0)?;
    let arr = root.as_arr()?;
    let mut best: Option<((u32, u32, u32), ReleaseInfo)> = None;

    for item in arr {
        if item.get("draft").and_then(JsonVal::as_bool) == Some(true) {
            continue;
        }
        let Some(tag) = item.get("tag_name").and_then(JsonVal::as_str) else {
            continue;
        };
        let Some(ver) = parse_semver(tag) else {
            continue;
        };
        let html_url = item
            .get("html_url")
            .and_then(JsonVal::as_str)
            .filter(|u| parse_allowed_https_url(u).is_some())
            .unwrap_or(GITHUB_RELEASES_PAGE)
            .to_string();

        let mut setup_url = None;
        let mut setup_size = 0u64;
        let mut setup_sha256 = None;
        let mut sha256_file_url = None;
        if let Some(assets) = item.get("assets").and_then(JsonVal::as_arr) {
            for asset in assets {
                let Some(name) = asset.get("name").and_then(JsonVal::as_str) else {
                    continue;
                };
                let dl = asset
                    .get("browser_download_url")
                    .and_then(JsonVal::as_str)
                    .filter(|u| parse_allowed_https_url(u).is_some());
                if name.eq_ignore_ascii_case("EdgeTap.exe")
                    || (name.eq_ignore_ascii_case("EdgeTap-Setup.exe") && setup_url.is_none())
                {
                    setup_url = dl.map(str::to_string);
                    setup_size = asset.get("size").and_then(JsonVal::as_u64).unwrap_or(0);
                    setup_sha256 = asset
                        .get("digest")
                        .and_then(JsonVal::as_str)
                        .and_then(parse_sha256_file);
                } else if name.eq_ignore_ascii_case("EdgeTap.exe.sha256")
                    || (name.eq_ignore_ascii_case("EdgeTap-Setup.exe.sha256")
                        && sha256_file_url.is_none())
                {
                    sha256_file_url = dl.map(str::to_string);
                }
            }
        }

        let info = ReleaseInfo {
            tag_name: tag.to_string(),
            version: format!("{}.{}.{}", ver.0, ver.1, ver.2),
            html_url,
            setup_url,
            setup_size,
            setup_sha256,
            sha256_file_url,
        };
        if best.as_ref().is_none_or(|(bv, _)| ver > *bv) {
            best = Some((ver, info));
        }
    }
    best.map(|(_, info)| info)
}

#[cfg(windows)]
pub fn format_local_clock_now() -> String {
    use windows::Win32::System::SystemInformation::GetLocalTime;
    let st = unsafe { GetLocalTime() };
    let h24 = st.wHour;
    let (h12, ampm) = match h24 {
        0 => (12, "AM"),
        1..=11 => (h24, "AM"),
        12 => (12, "PM"),
        _ => (h24 - 12, "PM"),
    };
    format!("{h12}:{:02} {ampm}", st.wMinute)
}

#[cfg(not(windows))]
pub fn format_local_clock_now() -> String {
    "just now".to_string()
}

pub fn current_unix_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(windows)]
mod win_net {
    use super::*;
    use std::ffi::c_void;
    use std::fs::{self, File};
    use std::io::Write;
    use windows::Win32::Networking::WinHttp::{
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE,
        WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3,
        WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_NEVER,
        WINHTTP_OPTION_SECURE_PROTOCOLS, WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_FLAG_NUMBER,
        WINHTTP_QUERY_LOCATION, WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect,
        WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData,
        WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts,
    };
    use windows::Win32::Security::Cryptography::{
        BCRYPT_ALG_HANDLE, BCRYPT_HASH_HANDLE, BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS,
        BCRYPT_SHA256_ALGORITHM, BCryptCloseAlgorithmProvider, BCryptCreateHash, BCryptDestroyHash,
        BCryptFinishHash, BCryptHashData, BCryptOpenAlgorithmProvider,
    };
    use windows::core::PCWSTR;

    struct WinHttpHandle(*mut c_void);
    impl Drop for WinHttpHandle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                let _ = unsafe { WinHttpCloseHandle(self.0) };
            }
        }
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    fn query_u32_header(req: *mut c_void, level: u32) -> Option<u32> {
        let mut val = 0u32;
        let mut len = std::mem::size_of::<u32>() as u32;
        let mut idx = 0u32;
        unsafe {
            WinHttpQueryHeaders(
                req,
                level | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some((&mut val as *mut u32).cast()),
                &mut len,
                &mut idx,
            )
            .ok()?;
        }
        Some(val)
    }

    fn query_location_header(req: *mut c_void) -> Option<String> {
        let mut len = 0u32;
        let mut idx = 0u32;
        let _ = unsafe {
            WinHttpQueryHeaders(
                req,
                WINHTTP_QUERY_LOCATION,
                PCWSTR::null(),
                None,
                &mut len,
                &mut idx,
            )
        };
        if len == 0 || len > 8192 {
            return None;
        }
        let mut buf = vec![0u16; (len as usize / 2) + 2];
        idx = 0;
        unsafe {
            WinHttpQueryHeaders(
                req,
                WINHTTP_QUERY_LOCATION,
                PCWSTR::null(),
                Some(buf.as_mut_ptr().cast()),
                &mut len,
                &mut idx,
            )
            .ok()?;
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..end]))
    }

    fn https_get_stream<F>(
        initial_url: &str,
        accept: &str,
        max_bytes: u64,
        mut on_chunk: F,
    ) -> Result<u64, String>
    where
        F: FnMut(&[u8], u64, Option<u64>) -> Result<(), String>,
    {
        let ua = wide(&format!("EdgeTap/{}", env!("CARGO_PKG_VERSION")));
        let session = WinHttpHandle(unsafe {
            WinHttpOpen(
                PCWSTR(ua.as_ptr()),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            )
        });
        if session.0.is_null() {
            return Err("Could not open Windows HTTPS client.".to_string());
        }
        let _ = unsafe { WinHttpSetTimeouts(session.0, 8_000, 8_000, 10_000, 20_000) };
        let tls_flags = (WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2 | WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3)
            .to_le_bytes();
        let _ = unsafe {
            WinHttpSetOption(
                Some(session.0),
                WINHTTP_OPTION_SECURE_PROTOCOLS,
                Some(&tls_flags),
            )
        };

        let mut url = initial_url.to_string();
        for _ in 0..=MAX_REDIRECTS {
            let (host, path) = parse_allowed_https_url(&url)
                .ok_or_else(|| "Blocked non-GitHub or insecure update URL.".to_string())?;
            let host_w = wide(&host);
            let path_w = wide(&path);
            let verb_w = wide("GET");
            let conn = WinHttpHandle(unsafe {
                WinHttpConnect(session.0, PCWSTR(host_w.as_ptr()), 443, 0)
            });
            if conn.0.is_null() {
                return Err("Could not connect to GitHub.".to_string());
            }
            let req = WinHttpHandle(unsafe {
                WinHttpOpenRequest(
                    conn.0,
                    PCWSTR(verb_w.as_ptr()),
                    PCWSTR(path_w.as_ptr()),
                    PCWSTR::null(),
                    PCWSTR::null(),
                    std::ptr::null(),
                    WINHTTP_FLAG_SECURE,
                )
            });
            if req.0.is_null() {
                return Err("Could not open HTTPS request.".to_string());
            }
            let no_redirect = WINHTTP_OPTION_REDIRECT_POLICY_NEVER.to_le_bytes();
            let _ = unsafe {
                WinHttpSetOption(
                    Some(req.0),
                    WINHTTP_OPTION_REDIRECT_POLICY,
                    Some(&no_redirect),
                )
            };
            let hdrs: Vec<u16> = format!("Accept: {accept}\r\n").encode_utf16().collect();
            unsafe { WinHttpSendRequest(req.0, Some(&hdrs), None, 0, 0, 0) }.map_err(|_| {
                "Could not reach GitHub. Check your internet connection.".to_string()
            })?;
            unsafe { WinHttpReceiveResponse(req.0, std::ptr::null_mut()) }
                .map_err(|_| "No response received from GitHub.".to_string())?;

            let status = query_u32_header(req.0, WINHTTP_QUERY_STATUS_CODE).unwrap_or(0);
            if matches!(status, 301 | 302 | 303 | 307 | 308) {
                let loc = query_location_header(req.0)
                    .ok_or_else(|| "Update redirect missing Location header.".to_string())?;
                url = loc;
                continue;
            }
            if status != 200 {
                return Err(format!("GitHub returned status {status}."));
            }

            let content_len = query_u32_header(req.0, WINHTTP_QUERY_CONTENT_LENGTH).map(u64::from);
            if content_len.is_some_and(|n| n > max_bytes) {
                return Err("Update file exceeded maximum allowed size.".to_string());
            }

            let mut total = 0u64;
            let mut buf = vec![0u8; 32 * 1024];
            loop {
                let mut got = 0u32;
                unsafe {
                    WinHttpReadData(req.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut got)
                }
                .map_err(|_| "Connection interrupted while downloading.".to_string())?;
                if got == 0 {
                    break;
                }
                total = total.saturating_add(u64::from(got));
                if total > max_bytes {
                    return Err("Update file exceeded maximum allowed size.".to_string());
                }
                on_chunk(&buf[..got as usize], total, content_len)?;
            }
            return Ok(total);
        }
        Err("Too many redirects while contacting GitHub.".to_string())
    }

    pub fn https_get_string(url: &str, accept: &str, max_bytes: u64) -> Result<String, String> {
        let mut out = Vec::new();
        https_get_stream(url, accept, max_bytes, |chunk, _, _| {
            out.extend_from_slice(chunk);
            Ok(())
        })?;
        String::from_utf8(out).map_err(|_| "Invalid UTF-8 received from GitHub.".to_string())
    }

    struct Sha256Hasher {
        alg: BCRYPT_ALG_HANDLE,
        hash: BCRYPT_HASH_HANDLE,
    }
    impl Drop for Sha256Hasher {
        fn drop(&mut self) {
            unsafe {
                if !self.hash.0.is_null() {
                    let _ = BCryptDestroyHash(self.hash);
                }
                if !self.alg.0.is_null() {
                    let _ = BCryptCloseAlgorithmProvider(self.alg, 0);
                }
            }
        }
    }
    impl Sha256Hasher {
        fn new() -> Result<Self, String> {
            let mut alg = BCRYPT_ALG_HANDLE::default();
            let st = unsafe {
                BCryptOpenAlgorithmProvider(
                    &mut alg,
                    BCRYPT_SHA256_ALGORITHM,
                    PCWSTR::null(),
                    BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(0),
                )
            };
            if st.is_err() {
                return Err("Could not initialize SHA-256 verifier.".to_string());
            }
            let mut hash = BCRYPT_HASH_HANDLE::default();
            let st2 = unsafe { BCryptCreateHash(alg, &mut hash, None, None, 0) };
            if st2.is_err() {
                let _ = unsafe { BCryptCloseAlgorithmProvider(alg, 0) };
                return Err("Could not create SHA-256 hash context.".to_string());
            }
            Ok(Self { alg, hash })
        }
        fn update(&mut self, data: &[u8]) -> Result<(), String> {
            let st = unsafe { BCryptHashData(self.hash, data, 0) };
            if st.is_err() {
                return Err("SHA-256 verification failed.".to_string());
            }
            Ok(())
        }
        fn finish_hex(self) -> Result<String, String> {
            let mut digest = [0u8; 32];
            let st = unsafe { BCryptFinishHash(self.hash, &mut digest, 0) };
            if st.is_err() {
                return Err("SHA-256 finalization failed.".to_string());
            }
            Ok(digest.iter().map(|b| format!("{b:02x}")).collect())
        }
    }

    pub fn check_latest_release() -> Result<Option<ReleaseInfo>, String> {
        let body = https_get_string(
            GITHUB_REPO_RELEASES_API,
            "application/vnd.github+json",
            MAX_JSON_BYTES,
        )?;
        Ok(parse_github_releases_json(&body))
    }

    pub fn download_and_verify_installer(
        info: &ReleaseInfo,
        dest_dir: &Path,
        mut on_progress: impl FnMut(u8),
    ) -> Result<PathBuf, String> {
        let setup_url = info
            .setup_url
            .as_deref()
            .ok_or_else(|| "This release has no EdgeTap.exe asset.".to_string())?;
        let expected_sha = match &info.setup_sha256 {
            Some(h) => h.clone(),
            None => {
                let sha_url = info.sha256_file_url.as_deref().ok_or_else(|| {
                    "Release is missing SHA-256 checksum; refusing unverified download.".to_string()
                })?;
                let txt = https_get_string(sha_url, "application/octet-stream", 4096)?;
                parse_sha256_file(&txt).ok_or_else(|| {
                    "Release checksum file is invalid; refusing unverified download.".to_string()
                })?
            }
        };

        crate::config::ensure_not_reparse_point(dest_dir)
            .map_err(|e| format!("Unsafe update folder: {e}"))?;
        fs::create_dir_all(dest_dir).map_err(|e| format!("Could not create update folder: {e}"))?;
        let part_path = dest_dir.join(format!("EdgeTap-{}.exe.part", info.version));
        let final_path = dest_dir.join(format!("EdgeTap-{}.exe", info.version));
        let _ = fs::remove_file(&part_path);

        let mut file = File::create(&part_path)
            .map_err(|e| format!("Could not create update temp file: {e}"))?;
        let mut hasher = Sha256Hasher::new()?;
        let expected_total = if info.setup_size > 0 {
            Some(info.setup_size)
        } else {
            None
        };
        let mut last_pct = 0u8;

        let dl_res = https_get_stream(
            setup_url,
            "application/octet-stream",
            MAX_SETUP_DOWNLOAD_BYTES,
            |chunk, total, clen| {
                file.write_all(chunk)
                    .map_err(|e| format!("Failed writing update file: {e}"))?;
                hasher.update(chunk)?;
                if let Some(pct) = clen
                    .or(expected_total)
                    .and_then(|denom| (total.saturating_mul(100)).checked_div(denom))
                {
                    let pct = pct.min(99) as u8;
                    if pct != last_pct {
                        last_pct = pct;
                        on_progress(pct);
                    }
                }
                Ok(())
            },
        );
        drop(file);
        if let Err(e) = dl_res {
            let _ = fs::remove_file(&part_path);
            return Err(e);
        }

        let actual_sha = hasher.finish_hex()?;
        if !actual_sha.eq_ignore_ascii_case(&expected_sha) {
            let _ = fs::remove_file(&part_path);
            return Err("Downloaded file failed SHA-256 verification and was deleted.".to_string());
        }

        let _ = fs::remove_file(&final_path);
        fs::rename(&part_path, &final_path)
            .map_err(|e| format!("Could not finalize update file: {e}"))?;
        // Prune older downloaded update files so %LOCALAPPDATA%\EdgeTap\updates stays small.
        if let Ok(entries) = fs::read_dir(dest_dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p == final_path || !p.is_file() {
                    continue;
                }
                if let Some(name) = p.file_name().and_then(|s| s.to_str()) {
                    if name.starts_with("EdgeTap-")
                        && (name.ends_with(".exe") || name.ends_with(".exe.part"))
                    {
                        let _ = fs::remove_file(&p);
                    }
                }
            }
        }
        on_progress(100);
        Ok(final_path)
    }
}

#[cfg(windows)]
pub use win_net::{check_latest_release, download_and_verify_installer};

#[cfg(windows)]
pub fn launch_verified_update(setup_path: &Path) -> Result<bool, String> {
    use std::os::windows::process::CommandExt;
    let exe_path = std::env::current_exe().map_err(|e| e.to_string())?;
    let install_dir = exe_path
        .parent()
        .ok_or_else(|| "Could not determine install directory.".to_string())?;
    let is_installed = install_dir.join("Uninstall.exe").is_file();
    let mut cmd = std::process::Command::new(setup_path);
    if is_installed {
        cmd.args(["--silent", "--preserve-autostart", "--install-dir"])
            .arg(install_dir)
            .arg("--launch");
    }
    cmd.creation_flags(0x0000_0208)
        .spawn()
        .map_err(|e| format!("Could not launch installer: {e}"))?;
    Ok(is_installed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_compares_semver() {
        assert_eq!(parse_semver("v0.16.0"), Some((0, 16, 0)));
        assert_eq!(parse_semver("1.2.3"), Some((1, 2, 3)));
        assert_eq!(parse_semver("v0.17.0-rc.1"), Some((0, 17, 0)));
        assert_eq!(parse_semver("bad"), None);
        assert!(is_newer_version("v0.17.0", "0.16.0"));
        assert!(!is_newer_version("v0.16.0", "0.16.0"));
        assert!(!is_newer_version("v0.15.9", "0.16.0"));
    }

    #[test]
    fn enforces_https_github_host_allowlist() {
        assert!(parse_allowed_https_url(GITHUB_REPO_RELEASES_API).is_some());
        assert!(
            parse_allowed_https_url(
                "https://release-assets.githubusercontent.com/a/EdgeTap-Setup.exe"
            )
            .is_some()
        );
        assert!(parse_allowed_https_url("http://github.com/a/b").is_none());
        assert!(parse_allowed_https_url("https://evil.com/EdgeTap-Setup.exe").is_none());
        assert!(parse_allowed_https_url("https://github.com@evil.com/x").is_none());
        assert!(parse_allowed_https_url("https://github.com:8080/x").is_none());
    }

    #[test]
    fn parses_github_release_preferring_edgetap_exe() {
        let sample = r#"[
          {"tag_name":"v0.24.0","draft":false,"prerelease":true,"html_url":"https://github.com/prinsladani7/edgetap/releases/tag/v0.24.0","assets":[
            {"name":"EdgeTap-Setup.exe","size":100,"browser_download_url":"https://github.com/prinsladani7/edgetap/releases/download/v0.24.0/EdgeTap-Setup.exe"},
            {"name":"EdgeTap.exe","size":200,"digest":"sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef","browser_download_url":"https://github.com/prinsladani7/edgetap/releases/download/v0.24.0/EdgeTap.exe"},
            {"name":"EdgeTap.exe.sha256","size":77,"browser_download_url":"https://github.com/prinsladani7/edgetap/releases/download/v0.24.0/EdgeTap.exe.sha256"}
          ]}
        ]"#;
        let info = parse_github_releases_json(sample).expect("parsed release");
        assert_eq!(info.version, "0.24.0");
        assert_eq!(
            info.setup_url.as_deref(),
            Some("https://github.com/prinsladani7/edgetap/releases/download/v0.24.0/EdgeTap.exe")
        );
        assert_eq!(
            info.sha256_file_url.as_deref(),
            Some(
                "https://github.com/prinsladani7/edgetap/releases/download/v0.24.0/EdgeTap.exe.sha256"
            )
        );
        assert_eq!(info.setup_size, 200);
    }

    #[test]
    fn parses_github_releases_skipping_drafts_and_picking_highest() {
        let sample = r#"[
          {"tag_name":"v9.9.9","draft":true,"prerelease":true,"html_url":"https://github.com/prinsladani7/edgetap/releases/tag/v9.9.9","assets":[]},
          {"tag_name":"v0.16.0","draft":false,"prerelease":true,"html_url":"https://github.com/prinsladani7/edgetap/releases/tag/v0.16.0","assets":[
            {"name":"EdgeTap-Setup.exe","size":2179277,"digest":"sha256:cd66c0b90d6a2f982865d6f5ed96f528a2355371724951dd03dabead87c09760","browser_download_url":"https://github.com/prinsladani7/edgetap/releases/download/v0.16.0/EdgeTap-Setup.exe"},
            {"name":"EdgeTap-Setup.exe.sha256","size":85,"browser_download_url":"https://github.com/prinsladani7/edgetap/releases/download/v0.16.0/EdgeTap-Setup.exe.sha256"}
          ]},
          {"tag_name":"v0.15.0","draft":false,"prerelease":true,"html_url":"https://github.com/prinsladani7/edgetap/releases/tag/v0.15.0","assets":[]}
        ]"#;
        let info = parse_github_releases_json(sample).expect("parsed release");
        assert_eq!(info.tag_name, "v0.16.0");
        assert_eq!(info.version, "0.16.0");
        assert_eq!(info.setup_size, 2_179_277);
        assert_eq!(
            info.setup_sha256.as_deref(),
            Some("cd66c0b90d6a2f982865d6f5ed96f528a2355371724951dd03dabead87c09760")
        );
    }

    #[test]
    fn parses_sha256_file_strictly() {
        let h = "cd66c0b90d6a2f982865d6f5ed96f528a2355371724951dd03dabead87c09760";
        assert_eq!(
            parse_sha256_file(&format!("{h}  EdgeTap-Setup.exe")),
            Some(h.to_string())
        );
        assert_eq!(
            parse_sha256_file(&format!("sha256:{h}")),
            Some(h.to_string())
        );
        assert_eq!(parse_sha256_file("not-a-hash"), None);
    }
}
