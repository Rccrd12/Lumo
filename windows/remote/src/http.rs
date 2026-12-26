// As much of HTTP/1.1 as the page needs: one request to a connection, its
// head read by httparse, its body only by Content-Length, both with a ceiling
// and a time limit. A request this server doesn't expect is refused rather
// than guessed at.

use std::fs::File;
use std::io::Read;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// The longest request head read.
const MAX_HEAD: usize = 16 * 1024;
/// The longest body read: a message typed or pasted on the device.
pub const MAX_BODY: usize = 512 * 1024;
/// How long a caller has to say what it wants, and to take the answer; and
/// for a body that may take longer, how long it may say nothing.
pub const PATIENCE: Duration = Duration::from_secs(15);
/// The bytes a second an answer goes at, at the slowest.
const SLOWEST: u64 = 60_000;
/// How long a caller already refused may say nothing before it is left.
const QUIET: Duration = Duration::from_secs(2);

#[derive(Debug, Default)]
pub struct Request {
    pub method: String,
    /// The path, its %xx read: always starts with a slash.
    pub path: String,
    query: String,
    /// Names in lowercase, in the order they came.
    headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }

    /// Every value of a header sent more than once, one after the other.
    pub fn header_all(&self, name: &str) -> Option<String> {
        let all: Vec<&str> = self.headers.iter().filter(|(n, _)| n == name).map(|(_, v)| v.as_str()).collect();
        (!all.is_empty()).then(|| all.join(","))
    }

    /// `name` in the address, after the question mark.
    pub fn query(&self, name: &str) -> Option<String> {
        self.query.split('&').find_map(|pair| {
            let (n, v) = pair.split_once('=').unwrap_or((pair, ""));
            (n == name).then(|| unescape(v)).flatten()
        })
    }

    /// The value of a cookie.
    pub fn cookie(&self, name: &str) -> Option<&str> {
        self.headers.iter().filter(|(n, _)| n == "cookie").flat_map(|(_, v)| v.split(';')).find_map(|pair| {
            let (n, v) = pair.trim().split_once('=')?;
            (n == name).then_some(v)
        })
    }

    #[cfg(test)]
    pub fn with(headers: &[(&str, &str)]) -> Self {
        Self { headers: headers.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect(), ..Self::default() }
    }
}

/// `text` with its %xx read; None when they are not text.
fn unescape(text: &str) -> Option<String> {
    let mut out = Vec::with_capacity(text.len());
    let mut bytes = text.bytes();
    while let Some(b) = bytes.next() {
        if b != b'%' {
            out.push(b);
            continue;
        }
        let digit = |c: Option<u8>| (c? as char).to_digit(16);
        out.push((digit(bytes.next())? * 16 + digit(bytes.next())?) as u8);
    }
    String::from_utf8(out).ok().filter(|t| !t.contains('\0'))
}

/// Why a request was not read.
#[derive(Debug, PartialEq, Eq)]
pub enum Unread {
    /// The caller left, or took too long: nobody to answer.
    Gone,
    /// Not something this server takes: the status that says so.
    Bad(u16),
}

/// A request's body, still on its way: who asks is known before it is read.
#[derive(Debug)]
pub struct Body {
    /// What came of it with the head.
    held: Vec<u8>,
    length: usize,
}

/// Reads a request up to its body.
pub async fn read<S: AsyncRead + Unpin>(stream: &mut S) -> Result<(Request, Body), Unread> {
    tokio::time::timeout(PATIENCE, read_head(stream)).await.unwrap_or(Err(Unread::Gone))
}

async fn read_head<S: AsyncRead + Unpin>(stream: &mut S) -> Result<(Request, Body), Unread> {
    let mut held = Vec::with_capacity(2048);
    let mut chunk = [0u8; 4096];
    let (request, head, length) = loop {
        match stream.read(&mut chunk).await {
            Ok(0) | Err(_) => return Err(Unread::Gone),
            Ok(n) => held.extend_from_slice(&chunk[..n]),
        }
        if let Some(read) = parse_head(&held)? {
            break read;
        }
        if held.len() > MAX_HEAD {
            return Err(Unread::Bad(431));
        }
    };
    let held = held.split_off(head);
    Ok((request, Body { held, length }))
}

impl Body {
    /// The body whole, at most `most` bytes of it, in at most `limit`.
    pub async fn read<S: AsyncRead + Unpin>(self, stream: &mut S, most: usize, limit: Duration) -> Result<Vec<u8>, Unread> {
        if self.length > most {
            return Err(Unread::Bad(413));
        }
        let (mut body, length) = (self.held, self.length);
        let rest = async {
            // Room for what has come, not for what it says will.
            let mut chunk = vec![0u8; (length - body.len().min(length)).min(64 * 1024)];
            while body.len() < length {
                match tokio::time::timeout(PATIENCE, stream.read(&mut chunk)).await {
                    Ok(Ok(n)) if n > 0 => body.extend_from_slice(&chunk[..n]),
                    _ => return Err(Unread::Gone),
                }
            }
            body.truncate(length);
            Ok(body)
        };
        tokio::time::timeout(limit, rest).await.unwrap_or(Err(Unread::Gone))
    }
}

/// The request's head in `held`, how long it is and how long its body will
/// be; None while it is not all there.
fn parse_head(held: &[u8]) -> Result<Option<(Request, usize, usize)>, Unread> {
    let mut slots = [httparse::EMPTY_HEADER; 64];
    let mut parsed = httparse::Request::new(&mut slots);
    let head = match parsed.parse(held) {
        Ok(httparse::Status::Complete(n)) => n,
        Ok(httparse::Status::Partial) => return Ok(None),
        Err(_) => return Err(Unread::Bad(400)),
    };
    let mut headers = Vec::with_capacity(parsed.headers.len());
    for h in parsed.headers.iter() {
        let value = std::str::from_utf8(h.value).map_err(|_| Unread::Bad(400))?;
        headers.push((h.name.to_ascii_lowercase(), value.trim().to_string()));
    }
    let count = |name: &str| headers.iter().filter(|(n, _)| n == name).count();
    // Two readings of one request are how a caller slips past a proxy: one only.
    if count("host") != 1 || count("content-length") > 1 || count("transfer-encoding") > 0 {
        return Err(Unread::Bad(400));
    }
    let length = match headers.iter().find(|(n, _)| n == "content-length") {
        Some((_, v)) if v.bytes().all(|c| c.is_ascii_digit()) => v.parse().map_err(|_| Unread::Bad(400))?,
        Some(_) => return Err(Unread::Bad(400)),
        None => 0,
    };
    let target = parsed.path.unwrap_or("");
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let path = unescape(path).filter(|p| p.starts_with('/')).ok_or(Unread::Bad(400))?;
    let request = Request { method: parsed.method.unwrap_or("").to_string(), path, query: query.to_string(), headers, body: Vec::new() };
    Ok(Some((request, head, length)))
}

#[derive(Debug)]
pub struct Response {
    pub status: u16,
    headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
    asks_ais: bool,
}

impl Response {
    pub fn new(status: u16, kind: &str, body: Vec<u8>) -> Self {
        Self { status, headers: vec![("Content-Type", kind.to_string())], body, asks_ais: false }
    }

    pub fn json(status: u16, body: &serde_json::Value) -> Self {
        Self::new(status, "application/json; charset=utf-8", body.to_string().into_bytes()).header("Cache-Control", "no-store")
    }

    /// The page may ask the AIs by itself (Settings → Other devices → With the PC off).
    pub fn asking_ais(mut self, yes: bool) -> Self {
        self.asks_ais = yes;
        self
    }

    pub fn header(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.headers.push((name, value.into()));
        self
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        204 => "No Content",
        304 => "Not Modified",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        413 => "Content Too Large",
        421 => "Misdirected Request",
        428 => "Precondition Required",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "Error",
    }
}

/// What the page may load: only what this server gives, and nothing from
/// anywhere else (an answer's image is a link there). No site may frame it.
/// `more`: where else it may ask, " https://…" each.
fn policy(more: &str) -> String {
    format!("default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self'; connect-src 'self'{more}; manifest-src 'self'; worker-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'")
}

/// The AIs a device asks by itself while the PC is off (src/remote/direct.ts), and nobody else.
const AIS: &str = " https://api.anthropic.com https://generativelanguage.googleapis.com";

fn head(status: u16, headers: &[(&'static str, String)], length: Option<usize>, more: &str) -> String {
    let mut out = format!("HTTP/1.1 {status} {}\r\nConnection: close\r\n", reason(status));
    for (name, value) in headers {
        // A value never starts a line of its own.
        let value: String = value.chars().filter(|c| !c.is_control()).collect();
        out.push_str(&format!("{name}: {value}\r\n"));
    }
    if let Some(length) = length {
        out.push_str(&format!("Content-Length: {length}\r\n"));
    }
    out.push_str(&format!("Content-Security-Policy: {}\r\n", policy(more)));
    out.push_str("X-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\nReferrer-Policy: no-referrer\r\nCross-Origin-Opener-Policy: same-origin\r\nCross-Origin-Resource-Policy: same-origin\r\n\r\n");
    out
}

/// Sends an answer whole.
pub async fn write<S: AsyncWrite + Unpin>(stream: &mut S, response: &Response, only_head: bool) -> std::io::Result<()> {
    let send = async {
        stream.write_all(head(response.status, &response.headers, Some(response.body.len()), if response.asks_ais { AIS } else { "" }).as_bytes()).await?;
        if !only_head {
            stream.write_all(&response.body).await?;
        }
        stream.flush().await?;
        stream.shutdown().await
    };
    // A long chat goes to a phone on a slow network too.
    let within = PATIENCE * 4 + Duration::from_secs(response.body.len() as u64 / SLOWEST);
    tokio::time::timeout(within, send).await.unwrap_or_else(|_| Err(std::io::ErrorKind::TimedOut.into()))
}

/// As much of a file as is read, and held, at once.
const PIECE: usize = 256 * 1024;

/// Sends an answer whose body is the first `size` bytes of `file`, a piece at a time:
/// a file of any size takes the room of one piece.
pub async fn write_file<S: AsyncWrite + Unpin>(stream: &mut S, response: &Response, mut file: File, size: u64, only_head: bool) -> std::io::Result<()> {
    let mut head = Some(head(response.status, &response.headers, usize::try_from(size).ok(), "").into_bytes());
    let mut left = if only_head { 0 } else { size };
    loop {
        let piece = match head.take() {
            Some(head) => head,
            None if left == 0 => break,
            None => {
                let most = left.min(PIECE as u64) as usize;
                let read = tokio::task::spawn_blocking(move || {
                    let mut piece = vec![0u8; most];
                    let n = file.read(&mut piece)?;
                    piece.truncate(n);
                    Ok::<_, std::io::Error>((file, piece))
                });
                let (back, piece) = read.await.map_err(std::io::Error::other)??;
                // Shorter than it was: the connection closes before the length said, and the browser knows it isn't whole.
                if piece.is_empty() {
                    return Err(std::io::ErrorKind::UnexpectedEof.into());
                }
                file = back;
                left -= piece.len() as u64;
                piece
            }
        };
        tokio::time::timeout(PATIENCE * 2, stream.write_all(&piece)).await.unwrap_or_else(|_| Err(std::io::ErrorKind::TimedOut.into()))?;
    }
    stream.flush().await?;
    stream.shutdown().await
}

/// The header that has a browser save an answer under `name`.
pub fn saved_as(name: &str) -> String {
    let plain: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ') { c } else { '_' }).collect();
    format!("attachment; filename=\"{plain}\"; filename*=UTF-8''{}", escape(name))
}

/// `text` with everything but plain letters, digits and `-._~` as %xx.
pub fn escape(text: &str) -> String {
    text.bytes().map(|b| if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// Waits for a caller refused before its request was all read to have its
/// answer: closed on what it is still sending, the connection breaks and the
/// answer goes with it. What comes is dropped, and not for long.
pub async fn see_off<S: AsyncRead + Unpin>(stream: &mut S) {
    let rest = async {
        let mut chunk = vec![0u8; 64 * 1024];
        while let Ok(Ok(n)) = tokio::time::timeout(QUIET, stream.read(&mut chunk)).await {
            if n == 0 {
                break;
            }
        }
    };
    let _ = tokio::time::timeout(PATIENCE, rest).await;
}

/// Starts an answer that goes on: events, as they come (`event`).
pub async fn start_events<S: AsyncWrite + Unpin>(stream: &mut S) -> std::io::Result<()> {
    let headers = [("Content-Type", "text/event-stream".to_string()), ("Cache-Control", "no-store".to_string())];
    stream.write_all(head(200, &headers, None, "").as_bytes()).await?;
    stream.flush().await
}

/// One event of an answer that goes on. `data` is JSON: it has no line breaks.
pub fn event(name: &str, data: &str) -> String {
    format!("event: {name}\ndata: {data}\n\n")
}

/// Sends a piece of an answer that goes on; an error when the device is gone.
pub async fn push<S: AsyncWrite + Unpin>(stream: &mut S, piece: &str) -> std::io::Result<()> {
    let send = async {
        stream.write_all(piece.as_bytes()).await?;
        stream.flush().await
    };
    tokio::time::timeout(PATIENCE, send).await.unwrap_or_else(|_| Err(std::io::ErrorKind::TimedOut.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_all(text: &str) -> Result<Request, Unread> {
        let rt = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
        rt.block_on(async {
            let mut from = text.as_bytes();
            let (mut request, body) = read(&mut from).await?;
            request.body = body.read(&mut from, MAX_BODY, PATIENCE).await?;
            Ok(request)
        })
    }

    #[test]
    fn a_request_is_read_whole() {
        let r = read_all("POST /api/chat%20x?chat=a%20b&n=1 HTTP/1.1\r\nHost: pc:4870\r\nCookie: a=1; lumo=two\r\nContent-Length: 5\r\n\r\nhello-and-more").unwrap();
        assert_eq!((r.method.as_str(), r.path.as_str()), ("POST", "/api/chat x"));
        assert_eq!(r.query("chat").as_deref(), Some("a b"));
        assert_eq!(r.query("m"), None);
        assert_eq!(r.cookie("lumo"), Some("two"));
        assert_eq!(r.cookie("a"), Some("1"));
        assert_eq!(r.cookie("b"), None);
        assert_eq!(r.body, b"hello");
    }

    #[test]
    fn what_could_be_read_two_ways_is_refused() {
        let bad = |text: &str| assert_eq!(read_all(text).unwrap_err(), Unread::Bad(400), "{text}");
        bad("GET / HTTP/1.1\r\n\r\n");
        bad("GET / HTTP/1.1\r\nHost: a\r\nHost: b\r\n\r\n");
        bad("POST / HTTP/1.1\r\nHost: a\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\nab");
        bad("POST / HTTP/1.1\r\nHost: a\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n");
        bad("POST / HTTP/1.1\r\nHost: a\r\nContent-Length: +1\r\n\r\na");
        bad("GET http://evil/ HTTP/1.1\r\nHost: a\r\n\r\n");
        bad("GET /%zz HTTP/1.1\r\nHost: a\r\n\r\n");
        bad("GET /%00 HTTP/1.1\r\nHost: a\r\n\r\n");
    }

    #[test]
    fn a_request_too_long_is_refused_and_one_cut_short_dropped() {
        let long = format!("GET / HTTP/1.1\r\nHost: a\r\nX: {}\r\n\r\n", "a".repeat(MAX_HEAD + 5000));
        assert_eq!(read_all(&long).unwrap_err(), Unread::Bad(431));
        assert_eq!(read_all(&format!("POST / HTTP/1.1\r\nHost: a\r\nContent-Length: {}\r\n\r\n", MAX_BODY + 1)).unwrap_err(), Unread::Bad(413));
        assert_eq!(read_all("POST / HTTP/1.1\r\nHost: a\r\nContent-Length: 9\r\n\r\nshort").unwrap_err(), Unread::Gone);
        assert_eq!(read_all("GET / HT").unwrap_err(), Unread::Gone);
    }

    #[test]
    fn a_file_goes_whole_and_one_cut_meanwhile_is_not_taken_for_whole() {
        let path = std::env::temp_dir().join(format!("lumo-http-{}", std::process::id()));
        let bytes: Vec<u8> = (0..PIECE + 7).map(|i| i as u8).collect();
        std::fs::write(&path, &bytes).unwrap();
        let rt = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
        let send = |size: u64| {
            let mut out = Vec::new();
            let sent = rt.block_on(write_file(&mut out, &Response::new(200, "application/octet-stream", Vec::new()), File::open(&path).unwrap(), size, false));
            (sent.is_ok(), out)
        };
        let (whole, out) = send(bytes.len() as u64);
        assert!(whole && out.ends_with(&bytes));
        assert!(String::from_utf8_lossy(&out[..400]).contains(&format!("Content-Length: {}\r\n", bytes.len())));
        assert!(!send(bytes.len() as u64 + 1).0);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_file_is_saved_under_its_own_name() {
        assert_eq!(saved_as("Bolletta à.pdf"), "attachment; filename=\"Bolletta _.pdf\"; filename*=UTF-8''Bolletta%20%C3%A0.pdf");
        assert_eq!(saved_as("a\"\r\n.txt"), "attachment; filename=\"a___.txt\"; filename*=UTF-8''a%22%0D%0A.txt");
    }

    #[test]
    fn a_header_never_makes_another() {
        let text = head(200, &[("Content-Type", "a\r\nSet-Cookie: x=1".into())], Some(0), "");
        assert!(text.contains("Content-Type: aSet-Cookie: x=1\r\n"));
        assert!(!text.contains("\r\nSet-Cookie"));
    }
}
