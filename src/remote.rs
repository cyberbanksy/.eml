//! Fetch remote images in-process and inline them, so a tracking pixel can be
//! dropped without asking the browser to contact the sender.
//!
//! Blocking is conservative. A real picture is kept. The only images removed
//! without a fetch are those with an explicit width or height of 0 to 2 px, and
//! URLs that match an exact open-tracking endpoint. After a fetch, only a
//! decoded image of 2×2 px or smaller is dropped.
//!
//! The browser never loads a remote URL. An image whose fetch fails or times out
//! is left out and counted, because the browser checks neither the tracker list
//! nor the address, and opening the page to the web for one failed image would
//! open it for every other URL in the message. A private, loopback, or
//! link-local address is never requested.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use base64::Engine;

use crate::html::MAX_INLINE_IMAGE_BYTES;

/// How remote images are handled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, clap::ValueEnum)]
pub enum RemoteMode {
    /// Fetch images, drop tracking pixels, and inline the rest.
    #[default]
    #[value(name = "block-trackers")]
    BlockTrackers,
    /// Fetch and keep every image, including tracking pixels.
    All,
    /// Do not fetch, and do not let the browser fetch either.
    None,
}

pub(crate) struct Prepared {
    pub fragment: String,
    pub blocked: usize,
    /// Images left out because the fetch failed or timed out.
    pub failed: usize,
}

struct Endpoint {
    host: &'static str,
    path_prefix: &'static str,
}

struct FetchCfg {
    allow_loopback: bool,
    /// Test-only: resolve this host to this address instead of DNS.
    overrides: Vec<(String, SocketAddr)>,
    deadline: Instant,
}

impl FetchCfg {
    fn production() -> Self {
        Self {
            allow_loopback: false,
            overrides: Vec::new(),
            deadline: Instant::now() + Duration::from_secs(20),
        }
    }
}

enum Fail {
    /// Refused: not http(s), or a private, loopback, or link-local address.
    Strip,
    /// The fetch failed or timed out. The image is left out and counted.
    Leave,
}

pub(crate) fn prepare(fragment: &str, mode: RemoteMode) -> Prepared {
    rewrite(fragment, mode, &FetchCfg::production())
}

fn rewrite(fragment: &str, mode: RemoteMode, cfg: &FetchCfg) -> Prepared {
    if mode == RemoteMode::None {
        return Prepared {
            fragment: fragment.to_string(),
            blocked: 0,
            failed: 0,
        };
    }
    let refs = image_refs(fragment);
    if refs.is_empty() {
        return Prepared {
            fragment: fragment.to_string(),
            blocked: 0,
            failed: 0,
        };
    }
    // A URL used at a real size is kept, even if another tag draws it at 1 px.
    let shown_large: std::collections::HashSet<&str> = refs
        .iter()
        .filter(|r| !r.tiny)
        .map(|r| r.url.as_str())
        .collect();
    let mut cache: Vec<(String, DecisionOwned)> = Vec::new();
    let mut blocked = 0usize;
    let mut failed = 0usize;
    let mut reps: Vec<(usize, usize, String)> = Vec::new();
    for r in &refs {
        let tiny = r.tiny && !shown_large.contains(r.url.as_str());
        let mut first_use = false;
        let decision = if let Some((_, found)) = cache.iter().find(|(u, _)| u == &r.url) {
            found.clone_text()
        } else {
            first_use = true;
            let d = decide(&r.url, tiny, mode, cfg);
            let copy = d.clone_text();
            cache.push((r.url.clone(), copy));
            d
        };
        if decision.blocked {
            blocked += 1;
        }
        // One picture named in both `src` and `srcset` is one failure.
        if decision.failed && first_use {
            failed += 1;
        }
        if decision.replacement != r.raw {
            reps.push((r.start, r.end, decision.replacement));
        }
    }
    reps.sort_by_key(|(s, _, _)| *s);
    let mut out = String::with_capacity(fragment.len());
    let mut cursor = 0usize;
    for (start, end, replacement) in reps {
        if start < cursor || end > fragment.len() || start > end {
            continue;
        }
        out.push_str(&fragment[cursor..start]);
        out.push_str(&replacement);
        cursor = end;
    }
    out.push_str(&fragment[cursor..]);
    Prepared {
        fragment: out,
        blocked,
        failed,
    }
}

struct DecisionOwned {
    replacement: String,
    blocked: bool,
    failed: bool,
}

impl DecisionOwned {
    fn clone_text(&self) -> DecisionOwned {
        DecisionOwned {
            replacement: self.replacement.clone(),
            blocked: self.blocked,
            failed: self.failed,
        }
    }
}

fn decide(url: &str, tiny: bool, mode: RemoteMode, cfg: &FetchCfg) -> DecisionOwned {
    let block_pixels = mode == RemoteMode::BlockTrackers;
    if block_pixels && (tiny || is_tracking_endpoint(url)) {
        return DecisionOwned {
            replacement: "data:,".into(),
            blocked: true,
            failed: false,
        };
    }
    match fetch_image(url, cfg) {
        Ok(bytes) => {
            if block_pixels && decoded_is_pixel(&bytes) {
                return DecisionOwned {
                    replacement: "data:,".into(),
                    blocked: true,
                    failed: false,
                };
            }
            let mime = sniff_mime(&bytes);
            DecisionOwned {
                replacement: format!(
                    "data:{mime};base64,{}",
                    base64::engine::general_purpose::STANDARD.encode(&bytes)
                ),
                blocked: false,
                failed: false,
            }
        }
        Err(Fail::Strip) => DecisionOwned {
            replacement: "data:,".into(),
            blocked: false,
            failed: false,
        },
        Err(Fail::Leave) => DecisionOwned {
            replacement: "data:,".into(),
            blocked: false,
            failed: true,
        },
    }
}

struct ImgRef {
    start: usize,
    end: usize,
    /// URL as it appears in the HTML, replaced in place.
    raw: String,
    /// URL used for matching and fetching.
    url: String,
    tiny: bool,
}

fn image_refs(html: &str) -> Vec<ImgRef> {
    let mut refs = Vec::new();
    collect_tags(
        html,
        &["img", "source", "td", "table", "body", "div"],
        &mut refs,
    );
    collect_css_urls(html, &mut refs);
    refs
}

fn collect_tags(html: &str, names: &[&str], out: &mut Vec<ImgRef>) {
    let bytes = html.as_bytes();
    let mut i = 0usize;
    while i + 1 < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        let rest = &html[i + 1..];
        let name_end = rest
            .find(|c: char| c.is_ascii_whitespace() || c == '>' || c == '/')
            .unwrap_or(rest.len());
        let name = &rest[..name_end];
        if !names.iter().any(|n| name.eq_ignore_ascii_case(n)) {
            i += 1;
            continue;
        }
        let Some(rel_end) = html[i..].find('>') else {
            break;
        };
        let end = i + rel_end + 1;
        let tag = &html[i..end];
        let tiny = tag_dimension_is_tiny(tag);
        if let Some((vs, ve, raw)) = attr_value(tag, "src") {
            push_ref(out, i + vs, i + ve, raw, tiny);
        }
        if let Some((vs, ve, raw)) = attr_value(tag, "background") {
            push_ref(out, i + vs, i + ve, raw, tiny);
        }
        if let Some((vs, ve, raw)) = attr_value(tag, "poster") {
            push_ref(out, i + vs, i + ve, raw, tiny);
        }
        if let Some((vs, _ve, raw)) = attr_value(tag, "srcset") {
            for (s, e, url) in srcset_parts(&raw) {
                push_ref(out, i + vs + s, i + vs + e, url, tiny);
            }
        }
        if let Some((vs, _ve, raw)) = attr_value(tag, "style") {
            for (s, e, url) in css_urls(&raw) {
                push_ref(out, i + vs + s, i + vs + e, url, tiny);
            }
        }
        i = end;
    }
}

fn collect_css_urls(html: &str, out: &mut Vec<ImgRef>) {
    let lower = html.to_ascii_lowercase();
    let mut search = 0usize;
    while let Some(rel) = lower[search..].find("<style") {
        let start = search + rel;
        let Some(open) = html[start..].find('>') else {
            break;
        };
        let body = start + open + 1;
        let Some(close_rel) = lower[body..].find("</style") else {
            break;
        };
        let style = &html[body..body + close_rel];
        for (s, e, url) in css_urls(style) {
            let abs_s = body + s;
            let abs_e = body + e;
            if out.iter().any(|r| r.start == abs_s) {
                continue;
            }
            push_ref(out, abs_s, abs_e, url, false);
        }
        search = body + close_rel;
    }
}

fn push_ref(out: &mut Vec<ImgRef>, start: usize, end: usize, raw: String, tiny: bool) {
    let url = normalize_url(&decode_entities(&raw));
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return;
    }
    if is_font_or_stylesheet(&url) {
        return;
    }
    out.push(ImgRef {
        start,
        end,
        raw,
        url,
        tiny,
    });
}

fn is_font_or_stylesheet(url: &str) -> bool {
    let path = url_path(url).to_ascii_lowercase();
    [".woff", ".woff2", ".ttf", ".otf", ".eot", ".css"]
        .iter()
        .any(|ext| path.ends_with(ext))
}

fn tag_dimension_is_tiny(tag: &str) -> bool {
    attr_value(tag, "width").is_some_and(|(_, _, v)| dim_is_tiny(&v))
        || attr_value(tag, "height").is_some_and(|(_, _, v)| dim_is_tiny(&v))
}

fn dim_is_tiny(value: &str) -> bool {
    let value = value.trim();
    let mut chars = value.chars().peekable();
    if !chars.peek().is_some_and(|c| c.is_ascii_digit()) {
        return false;
    }
    let mut n: u32 = 0;
    while let Some(c) = chars.peek().copied() {
        if let Some(d) = c.to_digit(10) {
            n = n.saturating_mul(10).saturating_add(d);
            chars.next();
        } else {
            break;
        }
    }
    let rest: String = chars.collect();
    let rest = rest.trim();
    if rest.starts_with('%') || rest.starts_with("em") || rest.starts_with("rem") {
        return false;
    }
    if !rest.is_empty() && !rest.eq_ignore_ascii_case("px") {
        return false;
    }
    n <= 2
}

fn attr_value(tag: &str, name: &str) -> Option<(usize, usize, String)> {
    let lower = tag.to_ascii_lowercase();
    let key = format!("{name}=");
    let mut search = 0usize;
    while let Some(rel) = lower[search..].find(&key) {
        let i = search + rel;
        if i > 0 {
            let prev = tag.as_bytes()[i - 1];
            if !prev.is_ascii_whitespace() && prev != b'<' {
                search = i + key.len();
                continue;
            }
        }
        let mut j = i + key.len();
        let bytes = tag.as_bytes();
        if j >= bytes.len() {
            return None;
        }
        if bytes[j] == b'"' || bytes[j] == b'\'' {
            let q = bytes[j];
            j += 1;
            let vs = j;
            while j < bytes.len() && bytes[j] != q {
                j += 1;
            }
            return Some((vs, j, tag[vs..j].to_string()));
        }
        let vs = j;
        while j < bytes.len() && !bytes[j].is_ascii_whitespace() && bytes[j] != b'>' {
            j += 1;
        }
        return Some((vs, j, tag[vs..j].to_string()));
    }
    None
}

fn srcset_parts(raw: &str) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    let mut offset = 0usize;
    for part in raw.split(',') {
        let part_at = raw[offset..]
            .find(part)
            .map(|p| offset + p)
            .unwrap_or(offset);
        let trimmed = part.trim();
        if let Some(token) = trimmed.split_whitespace().next()
            && !token.is_empty()
            && let Some(rel) = part.find(token)
        {
            let start = part_at + rel;
            out.push((start, start + token.len(), token.to_string()));
        }
        offset = part_at + part.len();
        if offset < raw.len() && raw.as_bytes().get(offset) == Some(&b',') {
            offset += 1;
        }
    }
    out
}

fn css_urls(css: &str) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    let lower = css.to_ascii_lowercase();
    let mut search = 0usize;
    while let Some(rel) = lower[search..].find("url(") {
        let start = search + rel + 4;
        let mut j = start;
        let bytes = css.as_bytes();
        while j < bytes.len() && bytes[j].is_ascii_whitespace() {
            j += 1;
        }
        if j >= bytes.len() {
            break;
        }
        let (vs, ve) = if bytes[j] == b'"' || bytes[j] == b'\'' {
            let q = bytes[j];
            j += 1;
            let vs = j;
            while j < bytes.len() && bytes[j] != q {
                j += 1;
            }
            (vs, j)
        } else {
            let vs = j;
            while j < bytes.len() && bytes[j] != b')' && !bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            (vs, j)
        };
        if ve > vs {
            out.push((vs, ve, css[vs..ve].to_string()));
        }
        search = ve;
    }
    out
}

fn decode_entities(raw: &str) -> String {
    raw.replace("&amp;", "&").replace("&#38;", "&")
}

fn normalize_url(url: &str) -> String {
    let url = url.trim();
    if let Some(rest) = url.strip_prefix("//") {
        return format!("https://{rest}");
    }
    url.to_string()
}

fn is_tracking_endpoint(url: &str) -> bool {
    let Some((host, path)) = host_and_path(url) else {
        return false;
    };
    ENDPOINTS.iter().any(|e| {
        (host.eq_ignore_ascii_case(e.host)
            || host.to_ascii_lowercase().ends_with(&format!(".{}", e.host)))
            && path_matches(&path, e.path_prefix)
    })
}

fn path_matches(path: &str, prefix: &str) -> bool {
    let path = path.to_ascii_lowercase();
    let prefix = prefix.to_ascii_lowercase();
    if !path.starts_with(&prefix) {
        return false;
    }
    let rest = &path[prefix.len()..];
    rest.is_empty() || rest.starts_with(['/', '?', '.']) || prefix.ends_with('/')
}

fn host_and_path(url: &str) -> Option<(String, String)> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let authority = authority.split('@').next_back().unwrap_or(authority);
    let host = authority.split(':').next().unwrap_or(authority);
    if host.is_empty() {
        return None;
    }
    let path = match path.find('?') {
        Some(i) => &path[..i],
        None => path,
    };
    Some((host.to_string(), path.to_string()))
}

fn url_path(url: &str) -> String {
    host_and_path(url).map(|(_, p)| p).unwrap_or_default()
}

static ENDPOINTS: LazyLock<Vec<Endpoint>> = LazyLock::new(|| {
    include_str!("trackers/endpoints.txt")
        .lines()
        .filter(|l| {
            let t = l.trim();
            !t.is_empty() && !t.starts_with('#')
        })
        .filter_map(|l| {
            let mut parts = l.split_whitespace();
            Some(Endpoint {
                host: parts.next()?,
                path_prefix: parts.next()?,
            })
        })
        .collect()
});

fn fetch_image(url: &str, cfg: &FetchCfg) -> Result<Vec<u8>, Fail> {
    if Instant::now() >= cfg.deadline {
        return Err(Fail::Leave);
    }
    let mut current = url.to_string();
    for _ in 0..5 {
        if Instant::now() >= cfg.deadline {
            return Err(Fail::Leave);
        }
        current = request_safe(&current).ok_or(Fail::Strip)?;
        let https = if current.starts_with("https://") {
            true
        } else if current.starts_with("http://") {
            false
        } else {
            return Err(Fail::Strip);
        };
        let (host, port) = host_port(&current).ok_or(Fail::Strip)?;
        let addr = public_addr(&host, port, cfg)?;
        let path = path_and_query(&current);
        let response = http_get(addr, https, &host, port, &path, cfg.deadline)?;
        if matches!(response.status, 301 | 302 | 303 | 307 | 308) {
            let Some(loc) = response.header("location") else {
                return Err(Fail::Leave);
            };
            current = resolve_redirect(&current, loc);
            continue;
        }
        if !(200..300).contains(&response.status) {
            return Err(Fail::Leave);
        }
        if response.body.len() > MAX_INLINE_IMAGE_BYTES {
            return Err(Fail::Leave);
        }
        return Ok(response.body);
    }
    Err(Fail::Leave)
}

/// The URL as it may go on a request line, or `None` if it cannot.
///
/// Tabs and line breaks are dropped and a space becomes `%20`, as a browser
/// does. Any other control character is refused, so a URL from the message or
/// from a redirect cannot add a header or a second request.
fn request_safe(url: &str) -> Option<String> {
    let url: String = url
        .chars()
        .filter(|c| !matches!(c, '\t' | '\r' | '\n'))
        .collect();
    if url.chars().any(|c| c.is_control()) {
        return None;
    }
    Some(url.replace(' ', "%20"))
}

struct HttpResponse {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl HttpResponse {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// Keeps one download inside the fetch deadline. A socket timeout alone only
/// bounds each read, so a server that sends one byte every few seconds could
/// hold a conversion for hours. Before every read and write the timeout is cut
/// to what is left of the deadline, and nothing is read once it has passed.
struct Clock {
    /// A second handle on the connection; socket timeouts are shared with it.
    socket: std::net::TcpStream,
    deadline: Instant,
}

impl Clock {
    /// The longest one read or write may block.
    const STEP: Duration = Duration::from_secs(8);

    fn arm(&self) -> Result<(), Fail> {
        let left = self.deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(Fail::Leave);
        }
        let step = Some(left.min(Self::STEP));
        self.socket
            .set_read_timeout(step)
            .and_then(|()| self.socket.set_write_timeout(step))
            .map_err(|_| Fail::Leave)
    }
}

fn http_get(
    addr: std::net::SocketAddr,
    https: bool,
    host: &str,
    port: u16,
    path_query: &str,
    deadline: Instant,
) -> Result<HttpResponse, Fail> {
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Err(Fail::Leave);
    }
    let mut tcp = std::net::TcpStream::connect_timeout(&addr, left.min(Duration::from_secs(5)))
        .map_err(|_| Fail::Leave)?;
    let clock = Clock {
        socket: tcp.try_clone().map_err(|_| Fail::Leave)?,
        deadline,
    };
    let host_header = if (https && port == 443) || (!https && port == 80) {
        host.to_string()
    } else {
        format!("{host}:{port}")
    };
    if https {
        let name =
            rustls::pki_types::ServerName::try_from(host.to_string()).map_err(|_| Fail::Leave)?;
        let mut conn =
            rustls::ClientConnection::new(tls_config().clone(), name).map_err(|_| Fail::Leave)?;
        let mut tls = rustls::Stream::new(&mut conn, &mut tcp);
        read_http(&mut tls, &clock, &host_header, path_query)
    } else {
        read_http(&mut tcp, &clock, &host_header, path_query)
    }
}

fn tls_config() -> &'static std::sync::Arc<rustls::ClientConfig> {
    static CFG: LazyLock<std::sync::Arc<rustls::ClientConfig>> = LazyLock::new(|| {
        let mut roots = rustls::RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        std::sync::Arc::new(
            rustls::ClientConfig::builder()
                .with_root_certificates(roots)
                .with_no_client_auth(),
        )
    });
    &CFG
}

fn read_http(
    stream: &mut (impl std::io::Read + std::io::Write),
    clock: &Clock,
    host_header: &str,
    path_query: &str,
) -> Result<HttpResponse, Fail> {
    let req = format!(
        "GET {path_query} HTTP/1.1\r\nHost: {host_header}\r\nUser-Agent: doteml\r\nAccept: */*\r\nConnection: close\r\n\r\n"
    );
    clock.arm()?;
    stream.write_all(req.as_bytes()).map_err(|_| Fail::Leave)?;
    let mut buf = Vec::new();
    let mut tmp = [0u8; 8192];
    let header_at = loop {
        if buf.len() > 64 * 1024 {
            return Err(Fail::Leave);
        }
        let n = read_some(stream, clock, &mut tmp)?;
        if n == 0 {
            return Err(Fail::Leave);
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i;
        }
    };
    let header_text = String::from_utf8_lossy(&buf[..header_at]).into_owned();
    let mut lines = header_text.split("\r\n");
    let status = lines
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse().ok())
        .ok_or(Fail::Leave)?;
    let headers: Vec<(String, String)> = lines
        .filter_map(|line| {
            let (name, value) = line.split_once(':')?;
            Some((name.trim().to_string(), value.trim().to_string()))
        })
        .collect();
    if matches!(status, 301 | 302 | 303 | 307 | 308) {
        return Ok(HttpResponse {
            status,
            headers,
            body: Vec::new(),
        });
    }
    let chunked = headers.iter().any(|(n, v)| {
        n.eq_ignore_ascii_case("transfer-encoding") && v.to_ascii_lowercase().contains("chunked")
    });
    let length = headers
        .iter()
        .find_map(|(n, v)| {
            n.eq_ignore_ascii_case("content-length")
                .then(|| v.parse::<usize>().ok())
                .flatten()
        })
        .filter(|_| !chunked);
    if length.is_some_and(|len| len > MAX_INLINE_IMAGE_BYTES) {
        return Err(Fail::Leave);
    }
    let mut body = buf[header_at + 4..].to_vec();
    while body.len() <= MAX_INLINE_IMAGE_BYTES {
        // The declared length is the end of the body. Waiting for the server to
        // close as well stalls on one that keeps the connection open.
        if length.is_some_and(|len| body.len() >= len) {
            break;
        }
        let n = read_some(stream, clock, &mut tmp)?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    if body.len() > MAX_INLINE_IMAGE_BYTES {
        return Err(Fail::Leave);
    }
    if chunked {
        body = decode_chunks(&body)?;
    } else if let Some(len) = length {
        if body.len() < len {
            return Err(Fail::Leave);
        }
        body.truncate(len);
    }
    if body.len() > MAX_INLINE_IMAGE_BYTES {
        return Err(Fail::Leave);
    }
    Ok(HttpResponse {
        status,
        headers,
        body,
    })
}

fn read_some(
    stream: &mut impl std::io::Read,
    clock: &Clock,
    tmp: &mut [u8],
) -> Result<usize, Fail> {
    clock.arm()?;
    match stream.read(tmp) {
        Ok(n) => Ok(n),
        // Many servers close the socket without the TLS goodbye (close_notify),
        // which rustls reports as an unexpected end. It is the end of the
        // response: the caller still checks the body against its declared
        // length, or its last chunk, before using it.
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => Ok(0),
        // A timeout and any other read error end the fetch.
        Err(_) => Err(Fail::Leave),
    }
}

fn decode_chunks(data: &[u8]) -> Result<Vec<u8>, Fail> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < data.len() {
        let Some(rel) = data[i..].windows(2).position(|w| w == b"\r\n") else {
            return Err(Fail::Leave);
        };
        let line_end = i + rel;
        let size_line = std::str::from_utf8(&data[i..line_end]).map_err(|_| Fail::Leave)?;
        let size = usize::from_str_radix(size_line.split(';').next().unwrap_or("").trim(), 16)
            .map_err(|_| Fail::Leave)?;
        if size == 0 {
            return Ok(out);
        }
        // Checked before any arithmetic: a size near usize::MAX would wrap.
        if size > MAX_INLINE_IMAGE_BYTES - out.len() {
            return Err(Fail::Leave);
        }
        let start = line_end + 2;
        let end = start + size;
        if end + 2 > data.len() {
            return Err(Fail::Leave);
        }
        out.extend_from_slice(&data[start..end]);
        i = end + 2;
    }
    Err(Fail::Leave)
}

fn resolve_redirect(base: &str, location: &str) -> String {
    let location = location.trim();
    if location.starts_with("http://") || location.starts_with("https://") {
        return location.to_string();
    }
    if let Some(rest) = location.strip_prefix("//") {
        let scheme = if base.starts_with("https") {
            "https"
        } else {
            "http"
        };
        return format!("{scheme}://{rest}");
    }
    let Some(scheme_end) = base.find("://") else {
        return location.to_string();
    };
    let after = &base[scheme_end + 3..];
    let host_end = after.find('/').unwrap_or(after.len());
    let origin = &base[..scheme_end + 3 + host_end];
    if location.starts_with('/') {
        format!("{origin}{location}")
    } else {
        format!("{origin}/{location}")
    }
}

fn public_addr(host: &str, port: u16, cfg: &FetchCfg) -> Result<std::net::SocketAddr, Fail> {
    let addrs = if let Some((_, addr)) = cfg
        .overrides
        .iter()
        .find(|(h, _)| h.eq_ignore_ascii_case(host))
    {
        vec![*addr]
    } else {
        lookup(host, port)?
    };
    if addrs.is_empty() {
        return Err(Fail::Leave);
    }
    if addrs
        .iter()
        .any(|a| ip_is_blocked(a.ip(), cfg.allow_loopback))
    {
        return Err(Fail::Strip);
    }
    Ok(addrs[0])
}

fn lookup(host: &str, port: u16) -> Result<Vec<std::net::SocketAddr>, Fail> {
    let host = host.to_string();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let found = (host.as_str(), port)
            .to_socket_addrs()
            .map(|it| it.collect());
        let _ = tx.send(found);
    });
    match rx.recv_timeout(Duration::from_secs(3)) {
        Ok(Ok(addrs)) => Ok(addrs),
        _ => Err(Fail::Leave),
    }
}

fn host_port(url: &str) -> Option<(String, u16)> {
    let https = url.starts_with("https://");
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let authority = rest.split('/').next().unwrap_or(rest);
    let authority = authority.split('@').next_back().unwrap_or(authority);
    let (host, port) = if let Some(rest) = authority.strip_prefix('[') {
        let (host, tail) = rest.split_once(']')?;
        let port = tail.strip_prefix(':').and_then(|p| p.parse().ok());
        (host.to_string(), port)
    } else if let Some((host, port)) = authority.rsplit_once(':')
        && !host.is_empty()
        && port.chars().all(|c| c.is_ascii_digit())
    {
        (host.to_string(), port.parse().ok())
    } else {
        (authority.to_string(), None)
    };
    if host.is_empty() {
        return None;
    }
    Some((host, port.unwrap_or(if https { 443 } else { 80 })))
}

fn path_and_query(url: &str) -> String {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url);
    match rest.find('/') {
        Some(i) if !rest[..i].is_empty() => rest[i..].to_string(),
        _ => "/".to_string(),
    }
}

fn ip_is_blocked(ip: IpAddr, allow_loopback: bool) -> bool {
    match ip {
        IpAddr::V4(v) => ipv4_blocked(v, allow_loopback),
        IpAddr::V6(v) => {
            if let Some(v4) = v.to_ipv4_mapped() {
                return ipv4_blocked(v4, allow_loopback);
            }
            if allow_loopback && v.is_loopback() {
                return false;
            }
            if let Some(v4) = embedded_v4(v) {
                return ipv4_blocked(v4, false);
            }
            v.is_loopback()
                || v.is_unspecified()
                || v.is_multicast()
                || is_v6_link_local(v)
                || is_v6_site_local(v)
                || is_v6_unique_local(v)
        }
    }
}

fn ipv4_blocked(v: Ipv4Addr, allow_loopback: bool) -> bool {
    if allow_loopback && v.is_loopback() {
        return false;
    }
    let [a, b, c, _] = v.octets();
    v.is_private()
        || v.is_loopback()
        || v.is_link_local()
        || v.is_multicast()
        // 0.0.0.0/8, "this network"
        || a == 0
        // 100.64.0.0/10, carrier-grade NAT and overlay networks
        || (a == 100 && (b & 0xc0) == 64)
        // 192.0.0.0/24, protocol assignments
        || (a == 192 && b == 0 && c == 0)
        // 198.18.0.0/15, benchmarking
        || (a == 198 && (b & 0xfe) == 18)
        // 240.0.0.0/4, reserved, and the broadcast address
        || a >= 240
}

/// The IPv4 address an IPv6 address stands for, when a gateway would forward
/// it there: NAT64 (`64:ff9b::/96`), 6to4 (`2002::/16`), and the old
/// IPv4-compatible form (`::a.b.c.d`).
fn embedded_v4(v: Ipv6Addr) -> Option<Ipv4Addr> {
    let s = v.segments();
    let (hi, lo) = if s[0] == 0x64 && s[1] == 0xff9b && s[2..6] == [0; 4] {
        (s[6], s[7])
    } else if s[0] == 0x2002 {
        (s[1], s[2])
    } else if s[..6] == [0; 6] {
        (s[6], s[7])
    } else {
        return None;
    };
    Some(Ipv4Addr::from((u32::from(hi) << 16) | u32::from(lo)))
}

fn is_v6_link_local(v: Ipv6Addr) -> bool {
    (v.segments()[0] & 0xffc0) == 0xfe80
}

fn is_v6_site_local(v: Ipv6Addr) -> bool {
    (v.segments()[0] & 0xffc0) == 0xfec0
}

fn is_v6_unique_local(v: Ipv6Addr) -> bool {
    (v.segments()[0] & 0xfe00) == 0xfc00
}

fn decoded_is_pixel(bytes: &[u8]) -> bool {
    image_size(bytes).is_some_and(|(w, h)| w <= 2 && h <= 2)
}

fn image_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") && bytes.len() >= 24 {
        let w = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
        let h = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
        return Some((w, h));
    }
    if (bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) && bytes.len() >= 10 {
        let w = u16::from_le_bytes(bytes[6..8].try_into().ok()?) as u32;
        let h = u16::from_le_bytes(bytes[8..10].try_into().ok()?) as u32;
        return Some((w, h));
    }
    jpeg_size(bytes)
}

fn jpeg_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 4 || bytes[0] != 0xff || bytes[1] != 0xd8 {
        return None;
    }
    let mut i = 2usize;
    while i + 8 < bytes.len() {
        if bytes[i] != 0xff {
            i += 1;
            continue;
        }
        let marker = bytes[i + 1];
        if marker == 0xc0 || marker == 0xc1 || marker == 0xc2 {
            let h = u16::from_be_bytes(bytes[i + 5..i + 7].try_into().ok()?) as u32;
            let w = u16::from_be_bytes(bytes[i + 7..i + 9].try_into().ok()?) as u32;
            return Some((w, h));
        }
        if i + 3 >= bytes.len() {
            break;
        }
        let len = u16::from_be_bytes(bytes[i + 2..i + 4].try_into().ok()?) as usize;
        if len < 2 {
            break;
        }
        i += 2 + len;
    }
    None
}

/// An SVG document: XML text whose first element is `<svg`, after an optional
/// byte-order mark, XML declaration, comments, or doctype.
fn looks_like_svg(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(2048)];
    let head = head.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(head);
    let text = String::from_utf8_lossy(head);
    let mut rest = text.trim_start();
    loop {
        let skipped = if let Some(after) = rest.strip_prefix("<?") {
            after.split_once("?>")
        } else if let Some(after) = rest.strip_prefix("<!--") {
            after.split_once("-->")
        } else if let Some(after) = rest.strip_prefix("<!") {
            after.split_once('>')
        } else {
            break;
        };
        match skipped {
            Some((_, after)) => rest = after.trim_start(),
            None => return false,
        }
    }
    rest.get(..4)
        .is_some_and(|tag| tag.eq_ignore_ascii_case("<svg"))
        && rest[4..].starts_with(|c: char| c.is_ascii_whitespace() || c == '>' || c == '/')
}

fn sniff_mime(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        "image/gif"
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        "image/jpeg"
    } else if bytes.starts_with(b"RIFF") && bytes.len() > 12 && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else if looks_like_svg(bytes) {
        // Without its own type a browser does not draw an SVG from a data: URL.
        // In an <img> or a CSS background it is drawn as a still picture: its
        // scripts do not run and it cannot load anything.
        "image/svg+xml"
    } else {
        "application/octet-stream"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn svg_keeps_its_type() {
        for svg in [
            &b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1 1\"/>"[..],
            b"\xef\xbb\xbf<?xml version=\"1.0\"?>\n<!-- logo -->\n<!DOCTYPE svg PUBLIC \"x\" \"y\">\n<SVG width=\"1\">",
            b"  <svg>",
        ] {
            assert_eq!(sniff_mime(svg), "image/svg+xml", "{}", String::from_utf8_lossy(svg));
        }
        for other in [
            &b"<html><body><svg></svg></body></html>"[..],
            b"<?xml version=\"1.0\"?><rss></rss>",
            b"<svgfoo>",
            b"<?xml never closed",
            b"plain text",
            b"",
        ] {
            assert_eq!(
                sniff_mime(other),
                "application/octet-stream",
                "{}",
                String::from_utf8_lossy(other)
            );
        }
        assert_eq!(sniff_mime(&png(4, 4)), "image/png");
    }

    #[test]
    fn endpoint_match_is_exact() {
        assert!(is_tracking_endpoint(
            "https://us3.list-manage.com/track/open.php?id=1"
        ));
        assert!(is_tracking_endpoint(
            "https://u1.ct.sendgrid.net/wf/open?upn=abc"
        ));
        assert!(!is_tracking_endpoint(
            "https://mcusercontent.com/track/open.png"
        ));
        assert!(!is_tracking_endpoint(
            "https://cdn.example.com/photos/pixel-banner.png"
        ));
        assert!(!is_tracking_endpoint("https://www.facebook.com/travel"));
        assert!(is_tracking_endpoint("https://www.facebook.com/tr?id=1"));
    }

    #[test]
    fn dimensions_reject_percentages() {
        assert!(dim_is_tiny("1"));
        assert!(dim_is_tiny("2px"));
        assert!(dim_is_tiny("0"));
        assert!(!dim_is_tiny("3"));
        assert!(!dim_is_tiny("153"));
        assert!(!dim_is_tiny("100%"));
    }

    /// One byte every 300 ms would keep a plain read timeout happy forever.
    #[test]
    fn a_slow_download_stops_at_the_deadline() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut request = [0u8; 2048];
            let _ = socket.read(&mut request);
            let _ = socket.write_all(b"HTTP/1.1 200 OK\r\n\r\n");
            for _ in 0..40 {
                std::thread::sleep(Duration::from_millis(300));
                if socket.write_all(b"x").is_err() {
                    break;
                }
            }
        });
        let cfg = FetchCfg {
            allow_loopback: true,
            overrides: Vec::new(),
            deadline: Instant::now() + Duration::from_secs(1),
        };
        let started = Instant::now();
        let result = fetch_image(&format!("http://127.0.0.1:{port}/slow.png"), &cfg);
        assert!(result.is_err());
        assert!(
            started.elapsed() < Duration::from_secs(4),
            "took {:?} with a 1 s deadline",
            started.elapsed()
        );
    }

    /// A server that sends the whole body and then keeps the connection open.
    #[test]
    fn a_download_ends_at_its_declared_length() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut request = [0u8; 2048];
            let _ = socket.read(&mut request);
            let _ = socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello");
            std::thread::sleep(Duration::from_secs(6));
        });
        let started = Instant::now();
        let body = fetch_image(
            &format!("http://127.0.0.1:{port}/kept.png"),
            &cfg_loopback(),
        );
        assert_eq!(body.ok().as_deref(), Some(&b"hello"[..]));
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "waited {:?} for a close that was not needed",
            started.elapsed()
        );
    }

    /// A body shorter than its declared length is not used.
    #[test]
    fn a_truncated_download_is_refused() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut request = [0u8; 2048];
            let _ = socket.read(&mut request);
            let _ = socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 50\r\n\r\nhello");
        });
        let body = fetch_image(&format!("http://127.0.0.1:{port}/cut.png"), &cfg_loopback());
        assert!(body.is_err());
    }

    #[test]
    fn a_url_cannot_add_to_the_request() {
        assert_eq!(
            request_safe("http://h.example/a.png\r\nX-Injected: 1").as_deref(),
            Some("http://h.example/a.pngX-Injected:%201")
        );
        assert_eq!(
            request_safe("http://h.example/a b.png").as_deref(),
            Some("http://h.example/a%20b.png")
        );
        assert_eq!(request_safe("http://h.example/a\u{0}.png"), None);
        assert_eq!(request_safe("http://h.example/a\u{7f}.png"), None);
    }

    #[test]
    fn a_line_break_in_a_url_reaches_the_server_as_one_request() {
        let server = Server::start(vec![("/banner.png", png(8, 8), None)]);
        let url = format!(
            "{}/banner.png?a=1\r\nX-Injected: 1\r\n\r\nGET /second",
            server.base
        );
        assert!(fetch_image(&url, &cfg_loopback()).is_ok());
        let hits = server.hits.lock().unwrap().clone();
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert!(!hits[0].contains(' '), "{hits:?}");
    }

    #[test]
    fn reserved_and_embedded_private_addresses_are_blocked() {
        for ip in [
            "0.1.2.3",
            "100.64.0.1",
            "100.127.255.254",
            "192.0.0.8",
            "198.18.0.1",
            "198.19.255.254",
            "240.0.0.1",
            "255.255.255.255",
            "64:ff9b::a00:1",
            "2002:c0a8:101::1",
            "::10.0.0.1",
            "::1",
            "fec0::1",
        ] {
            assert!(ip_is_blocked(ip.parse().unwrap(), false), "{ip}");
        }
        for ip in [
            "8.8.8.8",
            "100.63.255.255",
            "100.128.0.1",
            "198.17.255.255",
            "198.20.0.1",
            "64:ff9b::808:808",
            "2002:808:808::1",
            "2606:4700::1111",
        ] {
            assert!(!ip_is_blocked(ip.parse().unwrap(), false), "{ip}");
        }
        assert!(!ip_is_blocked("::1".parse().unwrap(), true));
    }

    #[test]
    fn an_oversized_chunk_is_an_error_not_a_crash() {
        let wrapped = b"1\r\na\r\nffffffffffffffff\r\nzzzz";
        assert!(decode_chunks(wrapped).is_err());
        assert_eq!(
            decode_chunks(b"3\r\nabc\r\n0\r\n\r\n").ok(),
            Some(b"abc".to_vec())
        );
    }

    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut data = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut data, w, h);
            enc.set_color(png::ColorType::Rgb);
            enc.set_depth(png::BitDepth::Eight);
            let mut writer = enc.write_header().unwrap();
            let mut pixels = Vec::new();
            for y in 0..h {
                for x in 0..w {
                    pixels.extend_from_slice(&[(x * 20) as u8, (y * 20) as u8, 180]);
                }
            }
            writer.write_image_data(&pixels).unwrap();
        }
        data
    }

    const GIF_1X1: &[u8] = &[
        0x47, 0x49, 0x46, 0x38, 0x39, 0x61, 0x01, 0x00, 0x01, 0x00, 0x80, 0x00, 0x00, 0xff, 0xff,
        0xff, 0x00, 0x00, 0x00, 0x21, 0xf9, 0x04, 0x01, 0x00, 0x00, 0x00, 0x00, 0x2c, 0x00, 0x00,
        0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0x02, 0x02, 0x44, 0x01, 0x00, 0x3b,
    ];

    struct Server {
        base: String,
        hits: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
        _stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    }

    impl Server {
        fn start(routes: Vec<(&str, Vec<u8>, Option<&str>)>) -> Self {
            let routes: Vec<(String, Vec<u8>, Option<String>)> = routes
                .into_iter()
                .map(|(p, b, r)| (p.to_string(), b, r.map(str::to_string)))
                .collect();
            let http = tiny_http::Server::http("127.0.0.1:0").unwrap();
            let base = format!("http://{}", http.server_addr());
            let hits = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
            let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let (h, s) = (hits.clone(), stop.clone());
            std::thread::spawn(move || {
                while !s.load(std::sync::atomic::Ordering::Relaxed) {
                    let Ok(Some(req)) = http.recv_timeout(Duration::from_millis(50)) else {
                        continue;
                    };
                    let url = req.url().to_string();
                    h.lock().unwrap().push(url.clone());
                    if url.starts_with("/redir") {
                        let resp = tiny_http::Response::empty(302).with_header(
                            tiny_http::Header::from_bytes(
                                b"Location",
                                b"http://10.1.2.3/secret.png",
                            )
                            .unwrap(),
                        );
                        let _ = req.respond(resp);
                        continue;
                    }
                    let path = url.split('?').next().unwrap_or(&url);
                    if let Some((_, body, redir)) = routes.iter().find(|(p, _, _)| p == path) {
                        if let Some(to) = redir {
                            let resp = tiny_http::Response::empty(302).with_header(
                                tiny_http::Header::from_bytes(b"Location", to.as_bytes()).unwrap(),
                            );
                            let _ = req.respond(resp);
                        } else {
                            let resp = tiny_http::Response::from_data(body.clone());
                            let _ = req.respond(resp);
                        }
                    } else {
                        let _ = req.respond(tiny_http::Response::empty(404));
                    }
                }
            });
            Server {
                base,
                hits,
                _stop: stop,
            }
        }
    }

    fn cfg_loopback() -> FetchCfg {
        FetchCfg {
            allow_loopback: true,
            overrides: Vec::new(),
            deadline: Instant::now() + Duration::from_secs(10),
        }
    }

    #[test]
    fn sized_pixel_is_not_contacted_and_a_picture_is_inlined() {
        let banner = png(40, 30);
        let server = Server::start(vec![
            ("/banner.png", banner, None),
            ("/pixel.gif", GIF_1X1.to_vec(), None),
        ]);
        let html = format!(
            r#"<img src="{b}/banner.png" width="40" height="30"><img src="{b}/pixel.gif" width="1" height="1"><img src="https://us1.list-manage.com/track/open.php?u=1" width="40">"#,
            b = server.base
        );
        let prepared = rewrite(&html, RemoteMode::BlockTrackers, &cfg_loopback());
        assert!(
            prepared.fragment.contains("data:image/png;base64,"),
            "{}",
            prepared.fragment
        );
        assert!(
            !prepared.fragment.contains("/pixel.gif"),
            "{}",
            prepared.fragment
        );
        assert!(
            !prepared.fragment.contains("list-manage.com"),
            "{}",
            prepared.fragment
        );
        assert!(prepared.blocked >= 2, "{}", prepared.blocked);
        let hits = server.hits.lock().unwrap().clone();
        assert!(hits.iter().any(|h| h.contains("/banner.png")), "{hits:?}");
        assert!(!hits.iter().any(|h| h.contains("pixel")), "{hits:?}");
        assert!(!hits.iter().any(|h| h.contains("track")), "{hits:?}");
    }

    #[test]
    fn unsized_one_pixel_file_is_fetched_then_dropped() {
        let server = Server::start(vec![("/dot.gif", GIF_1X1.to_vec(), None)]);
        let html = format!(r#"<img src="{}/dot.gif">"#, server.base);
        let prepared = rewrite(&html, RemoteMode::BlockTrackers, &cfg_loopback());
        assert!(
            !prepared.fragment.contains("/dot.gif"),
            "{}",
            prepared.fragment
        );
        assert!(
            !prepared.fragment.contains("data:image/gif"),
            "{}",
            prepared.fragment
        );
        assert_eq!(prepared.blocked, 1);
        assert!(
            server
                .hits
                .lock()
                .unwrap()
                .iter()
                .any(|h| h.contains("/dot.gif"))
        );
    }

    #[test]
    fn path_word_pixel_is_not_enough_to_block() {
        let banner = png(24, 24);
        let server = Server::start(vec![("/photos/pixel-banner.png", banner, None)]);
        let html = format!(
            r#"<img src="{}/photos/pixel-banner.png" width="24" height="24">"#,
            server.base
        );
        let prepared = rewrite(&html, RemoteMode::BlockTrackers, &cfg_loopback());
        assert!(
            prepared.fragment.contains("data:image/png;base64,"),
            "{}",
            prepared.fragment
        );
        assert_eq!(prepared.blocked, 0);
    }

    #[test]
    fn redirect_to_a_private_address_is_removed() {
        let server = Server::start(vec![("/go", Vec::new(), Some("/redir"))]);
        // /go is not in routes as a body; Server treats /redir as 302 to 10.1.2.3.
        let html = format!(
            r#"<img src="{}/redir" width="80" height="40">"#,
            server.base
        );
        let prepared = rewrite(&html, RemoteMode::BlockTrackers, &cfg_loopback());
        assert!(
            !prepared.fragment.contains("10.1.2.3"),
            "{}",
            prepared.fragment
        );
        assert!(
            !prepared.fragment.contains("data:image"),
            "{}",
            prepared.fragment
        );
        assert_eq!(
            prepared.failed, 0,
            "a refused address is not a failed fetch"
        );
    }

    #[test]
    fn none_mode_makes_no_requests() {
        let banner = png(10, 10);
        let server = Server::start(vec![("/banner.png", banner, None)]);
        let html = format!(r#"<img src="{}/banner.png">"#, server.base);
        let prepared = rewrite(&html, RemoteMode::None, &cfg_loopback());
        assert!(prepared.fragment.contains("/banner.png"));
        assert_eq!(prepared.failed, 0);
        std::thread::sleep(Duration::from_millis(80));
        assert!(server.hits.lock().unwrap().is_empty());
    }

    #[test]
    fn allow_all_keeps_a_one_pixel_image() {
        let server = Server::start(vec![("/dot.gif", GIF_1X1.to_vec(), None)]);
        let html = format!(
            r#"<img src="{}/dot.gif" width="1" height="1">"#,
            server.base
        );
        let prepared = rewrite(&html, RemoteMode::All, &cfg_loopback());
        assert!(
            prepared.fragment.contains("data:image/gif;base64,"),
            "{}",
            prepared.fragment
        );
        assert_eq!(prepared.blocked, 0);
    }

    #[test]
    fn marketing_layouts_keep_every_real_image() {
        let files = [
            ("/only.png", png(60, 40)),
            ("/slice1.png", png(30, 20)),
            ("/slice2.png", png(30, 20)),
            ("/bg.png", png(50, 10)),
            ("/set-a.png", png(20, 20)),
            ("/set-b.png", png(40, 40)),
            ("/css.png", png(16, 16)),
            ("/mc.png", png(80, 40)),
            ("/kl.png", png(70, 30)),
            ("/hs.png", png(64, 32)),
            ("/style.png", png(22, 12)),
        ];
        let routes: Vec<(&str, Vec<u8>, Option<&str>)> =
            files.iter().map(|(p, b)| (*p, b.clone(), None)).collect();
        let server = Server::start(routes);
        let b = &server.base;
        let html = format!(
            r#"
            <img src="{b}/only.png" alt="">
            <img src="{b}/slice1.png" width="30"><img src="{b}/slice2.png" width="30">
            <td background="{b}/bg.png" width="50"></td>
            <img srcset="{b}/set-a.png 1x, {b}/set-b.png 2x">
            <picture><source srcset="{b}/set-b.png 2x"></picture>
            <div style="background-image:url('{b}/css.png')"></div>
            <style>.hero {{ background-image: url("{b}/style.png"); }}</style>
            <img src="{b}/mc.png" width="80" style="display:none">
            <img src="{b}/kl.png">
            <img src="{b}/hs.png" width="64" height="32">
            <img src="{b}/pixel-looking.png" width="1" height="1">
            <img src="https://trk.klaviyo.com/wf/open?u=1" width="200" height="50">
            <img src="https://mcusercontent.com/abc/images/hero.png" width="600">
            "#
        );
        let mut cfg = cfg_loopback();
        cfg.overrides
            .push(("mcusercontent.com".into(), "127.0.0.1:1".parse().unwrap()));
        let prepared = rewrite(&html, RemoteMode::BlockTrackers, &cfg);
        for path in [
            "/only.png",
            "/slice1.png",
            "/slice2.png",
            "/bg.png",
            "/set-a.png",
            "/set-b.png",
            "/css.png",
            "/mc.png",
            "/kl.png",
            "/hs.png",
            "/style.png",
        ] {
            assert!(
                server.hits.lock().unwrap().iter().any(|h| h.contains(path)),
                "missing fetch {path}: {:?}",
                server.hits.lock().unwrap()
            );
        }
        assert!(
            prepared.fragment.matches("data:image/png;base64,").count() >= 9,
            "{}",
            prepared.fragment
        );
        assert!(
            !prepared.fragment.contains("klaviyo.com"),
            "{}",
            prepared.fragment
        );
        assert!(
            !prepared.fragment.contains("mcusercontent.com"),
            "an image that could not be fetched must not be left for the browser: {}",
            prepared.fragment
        );
        assert_eq!(prepared.failed, 1);
        assert!(
            !prepared.fragment.contains("pixel-looking"),
            "{}",
            prepared.fragment
        );
    }

    #[test]
    fn failed_fetch_is_left_out_and_counted_once() {
        let server = Server::start(vec![("/ok.png", png(20, 20), None)]);
        let b = &server.base;
        // One image that fails, next to URLs this module does not rewrite.
        let html = format!(
            r#"<img src="{b}/missing.png" srcset="{b}/missing.png 1x" width="50"><img src="{b}/ok.png" width="20"><p style="background-image:url(https://us1.list-manage.com/track/open.php?u=1)">x</p><span style="background:url(http://192.168.1.1/cgi?reboot=1)">y</span>"#
        );
        for mode in [RemoteMode::BlockTrackers, RemoteMode::All] {
            let prepared = rewrite(&html, mode, &cfg_loopback());
            assert_eq!(prepared.failed, 1, "{mode:?}");
            assert!(
                !prepared.fragment.contains("/missing.png"),
                "{mode:?}: {}",
                prepared.fragment
            );
            assert!(
                prepared.fragment.contains("data:image/png;base64,"),
                "{mode:?}: {}",
                prepared.fragment
            );
        }
    }
}
