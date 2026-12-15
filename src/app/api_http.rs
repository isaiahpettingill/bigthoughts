//! Desktop-only HTTP transport. Map contents and mutations stay on the UI thread.
use eframe::egui;
use serde_json::{Value, json};
use std::{
    io::{self, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, SyncSender},
    },
    thread::{self, Thread},
    time::{Duration, Instant},
};

const DOCS: &str = include_str!("../../docs/local-api.md");
const HEADER_LIMIT: usize = 8192;
const BODY_LIMIT: usize = 128 * 1024;
const RESPONSE_LIMIT: usize = 4 * 1024 * 1024;
const IO_TIME: Duration = Duration::from_secs(2);
const UI_TIME: Duration = Duration::from_secs(2);
pub(super) type Result<T> = std::result::Result<T, Error>;
#[derive(Debug)]
pub(super) struct Error(pub u16, pub &'static str);
pub(super) struct Request {
    pub path: String,
    pub post: bool,
    pub query: std::collections::HashMap<String, String>,
    pub body: Value,
}
pub(super) struct Call {
    pub request: Request,
    pub deadline: Instant,
    pub reply: SyncSender<Result<Value>>,
}

pub(super) const DEFAULT_PORT: u16 = 43781;
pub(super) fn valid_token(token: &str) -> bool {
    (32..=256).contains(&token.len()) && token.bytes().all(|c| c.is_ascii_graphic())
}

pub(super) struct Server {
    listener: Arc<Mutex<Option<TcpListener>>>,
    token: Arc<Mutex<String>>,
    worker: Thread,
    pub incoming: Receiver<Call>,
    pub url: String,
}
impl Drop for Server {
    fn drop(&mut self) {
        // Stop accepting connections and release the port immediately. Any in-flight
        // request is bounded and can no longer reach the UI after this handle drops.
        self.listener.lock().unwrap().take();
        self.worker.unpark();
    }
}
impl Server {
    pub fn set_token(&self, token: &str) {
        *self.token.lock().unwrap() = token.to_owned();
    }
}

pub(super) fn start(
    ctx: &egui::Context,
    port: u16,
    token: &str,
) -> std::result::Result<Server, String> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
        .map_err(|e| format!("Cannot listen on localhost: {e}"))?;
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let host = listener
        .local_addr()
        .map_err(|e| e.to_string())?
        .to_string();
    let url = format!("http://{host}");
    let listener = Arc::new(Mutex::new(Some(listener)));
    let token = Arc::new(Mutex::new(token.to_owned()));
    let worker_listener = listener.clone();
    let worker_token = token.clone();
    let (tx, incoming) = mpsc::sync_channel::<Call>(1);
    let ctx = ctx.clone();
    let handle = thread::Builder::new()
        .name("bigthoughts-api".into())
        .spawn(move || {
            loop {
                let accepted = match worker_listener.lock().unwrap().as_ref() {
                    Some(listener) => listener.accept(),
                    None => break,
                };
                let mut stream = match accepted {
                    Ok((stream, _)) => stream,
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        thread::park_timeout(Duration::from_millis(35));
                        continue;
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                };
                if stream.set_nonblocking(false).is_err() {
                    continue;
                }
                let request = read_request(&mut stream, &host, |value| {
                    authorized(value, &worker_token.lock().unwrap())
                });
                if worker_listener.lock().unwrap().is_none() {
                    break;
                }
                let reply = match request {
                    Ok(None) => respond(
                        &mut stream,
                        200,
                        "text/plain; charset=utf-8",
                        DOCS.as_bytes(),
                    ),
                    Ok(Some(request)) => {
                        let (reply, result) = mpsc::sync_channel(1);
                        let deadline = Instant::now() + UI_TIME;
                        let response = match tx.try_send(Call {
                            request,
                            deadline,
                            reply,
                        }) {
                            Ok(()) => {
                                ctx.request_repaint();
                                result
                                    .recv_timeout(
                                        deadline.saturating_duration_since(Instant::now()),
                                    )
                                    .unwrap_or(Err(Error(503, "Editor did not respond")))
                            }
                            Err(mpsc::TrySendError::Full(_)) => Err(Error(503, "Editor is busy")),
                            Err(mpsc::TrySendError::Disconnected(_)) => break,
                        };
                        send_json(&mut stream, response)
                    }
                    Err(e) => send_json(&mut stream, Err(e)),
                };
                let _ = reply;
            }
        })
        .map_err(|e| e.to_string())?;
    eprintln!("BigThoughts API: {url}/docs");
    Ok(Server {
        listener,
        token,
        worker: handle.thread().clone(),
        incoming,
        url,
    })
}

fn read_more(stream: &mut TcpStream, buf: &mut [u8], deadline: Instant) -> Result<usize> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(Error(408, "Request timed out"));
    }
    stream
        .set_read_timeout(Some(remaining))
        .map_err(|_| Error(408, "Request timed out"))?;
    match stream.read(buf) {
        Ok(0) => Err(Error(400, "Incomplete request")),
        Ok(n) => Ok(n),
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
            ) =>
        {
            Err(Error(408, "Request timed out"))
        }
        Err(_) => Err(Error(400, "Could not read request")),
    }
}
fn authorized(value: &[u8], token: &str) -> bool {
    let Some(value) = value.strip_prefix(b"Bearer ") else {
        return false;
    };
    value.len() == token.len()
        && value
            .iter()
            .zip(token.bytes())
            .fold(0u8, |diff, (a, b)| diff | (a ^ b))
            == 0
}
fn decode(value: &str) -> Result<String> {
    percent_encoding::percent_decode_str(&value.replace('+', " "))
        .decode_utf8()
        .map(|s| s.into_owned())
        .map_err(|_| Error(400, "Invalid UTF-8 in query"))
}
fn read_request(
    stream: &mut TcpStream,
    host: &str,
    authorize: impl FnOnce(&[u8]) -> bool,
) -> Result<Option<Request>> {
    let deadline = Instant::now() + IO_TIME;
    let mut bytes = [0u8; HEADER_LIMIT];
    let mut len = 0;
    loop {
        if len == bytes.len() {
            return Err(Error(431, "Request headers too large"));
        }
        let from = len.saturating_sub(3);
        len += read_more(stream, &mut bytes[len..], deadline)?;
        if bytes[from..len].windows(4).any(|b| b == b"\r\n\r\n") {
            break;
        }
    }
    let mut headers = [httparse::EMPTY_HEADER; 32];
    let mut request = httparse::Request::new(&mut headers);
    let httparse::Status::Complete(end) = request
        .parse(&bytes[..len])
        .map_err(|_| Error(400, "Malformed HTTP request"))?
    else {
        return Err(Error(400, "Malformed HTTP request"));
    };
    let header = |name: &str| -> Result<Option<&[u8]>> {
        let mut matches = request
            .headers
            .iter()
            .filter(|h| h.name.eq_ignore_ascii_case(name));
        let value = matches.next().map(|h| h.value);
        if matches.next().is_some() {
            return Err(Error(400, "Duplicate request header"));
        }
        Ok(value)
    };
    if header("Host")? != Some(host.as_bytes()) || header("Origin")?.is_some() {
        return Err(Error(
            403,
            "Use the numeric loopback address and a local HTTP client",
        ));
    }
    let post = match request.method {
        Some("GET") => false,
        Some("POST") => true,
        _ => return Err(Error(405, "Use GET or POST")),
    };
    let target = request.path.unwrap_or_default();
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if !path.starts_with('/') || path.contains('#') {
        return Err(Error(400, "Invalid request target"));
    }
    if !post && matches!(path, "/" | "/docs") {
        return Ok(None);
    }
    if !header("Authorization")?.is_some_and(authorize) {
        return Err(Error(401, "Bearer token required"));
    }
    if header("Transfer-Encoding")?.is_some() || header("Expect")?.is_some() {
        return Err(Error(400, "Use a fixed Content-Length without Expect"));
    }
    let size = header("Content-Length")?
        .map(|s| {
            let s = std::str::from_utf8(s).map_err(|_| Error(400, "Invalid Content-Length"))?;
            if s.is_empty() || !s.bytes().all(|c| c.is_ascii_digit()) {
                return Err(Error(400, "Invalid Content-Length"));
            }
            s.parse::<usize>()
                .map_err(|_| Error(413, "Request body too large"))
        })
        .transpose()?
        .unwrap_or_default();
    if size > BODY_LIMIT {
        return Err(Error(413, "Request body too large"));
    }
    if size < len - end || (!post && size != 0) {
        return Err(Error(400, "Unexpected request body"));
    }
    let mut req = Request {
        path: path.into(),
        post,
        query: Default::default(),
        body: Value::Null,
    };
    for pair in query.split('&').filter(|s| !s.is_empty()) {
        let (k, v) = pair
            .split_once('=')
            .ok_or(Error(400, "Use key=value query parameters"))?;
        if req.query.insert(decode(k)?, decode(v)?).is_some() {
            return Err(Error(400, "Duplicate query parameter"));
        }
    }
    if post {
        let kind = header("Content-Type")?
            .and_then(|s| std::str::from_utf8(s).ok())
            .and_then(|s| s.split(';').next());
        if !kind.is_some_and(|s| s.trim().eq_ignore_ascii_case("application/json")) {
            return Err(Error(415, "Use Content-Type: application/json"));
        }
        let mut body = vec![0; size];
        let mut filled = len - end;
        body[..filled].copy_from_slice(&bytes[end..len]);
        while filled < size {
            filled += read_more(stream, &mut body[filled..], deadline)?;
        }
        req.body = serde_json::from_slice(&body).map_err(|_| Error(400, "Invalid JSON body"))?;
    }
    Ok(Some(req))
}

fn send_json(stream: &mut TcpStream, result: Result<Value>) -> io::Result<()> {
    let (status, body) = match result {
        Ok(value) => (200, value),
        Err(Error(status, error)) => (status, json!({"error":error})),
    };
    let bytes = serde_json::to_vec(&body).map_err(io::Error::other)?;
    if bytes.len() > RESPONSE_LIMIT {
        return respond(
            stream,
            413,
            "application/json; charset=utf-8",
            br#"{"error":"Response too large; request fewer nodes"}"#,
        );
    }
    respond(stream, status, "application/json; charset=utf-8", &bytes)
}
fn respond(stream: &mut TcpStream, status: u16, kind: &str, bytes: &[u8]) -> io::Result<()> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        409 => "Conflict",
        413 => "Content Too Large",
        415 => "Unsupported Media Type",
        431 => "Request Header Fields Too Large",
        503 => "Service Unavailable",
        _ => "Error",
    };
    stream.set_write_timeout(Some(IO_TIME))?;
    write!(
        stream,
        "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\nContent-Type: {kind}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n",
        bytes.len()
    )?;
    if status == 401 {
        stream.write_all(b"WWW-Authenticate: Bearer\r\n")?;
    }
    stream.write_all(b"\r\n")?;
    stream.write_all(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn parse(first_line: &str, headers: &str, body: &str) -> Result<Option<Request>> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let mut client = TcpStream::connect(addr).unwrap();
        write!(client, "{first_line} HTTP/1.1\r\n{headers}\r\n{body}").unwrap();
        client.shutdown(std::net::Shutdown::Write).unwrap();
        let (mut server, _) = listener.accept().unwrap();
        read_request(&mut server, "127.0.0.1:43781", |value| {
            authorized(value, "private-token")
        })
    }
    const HOST: &str = "Host: 127.0.0.1:43781\r\n";
    #[test]
    fn disabling_releases_the_listener_and_token_can_rotate_in_place() {
        let server = start(&egui::Context::default(), 0, "old-token").unwrap();
        let address = server.url.strip_prefix("http://").unwrap().to_owned();
        server.set_token("new-token");
        let request = |token: &str| {
            let mut stream = TcpStream::connect(&address).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            write!(
                stream,
                "GET /v1/state HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer {token}\r\n\r\n"
            )
            .unwrap();
            stream
        };
        let mut denied = String::new();
        request("old-token").read_to_string(&mut denied).unwrap();
        assert!(denied.starts_with("HTTP/1.1 401"));
        let mut active = request("new-token");
        let call = server
            .incoming
            .recv_timeout(Duration::from_secs(3))
            .unwrap();
        call.reply.send(Ok(json!({"version":1}))).unwrap();
        let mut result = String::new();
        active.read_to_string(&mut result).unwrap();
        assert!(result.starts_with("HTTP/1.1 200"));
        drop(server);
        assert!(TcpStream::connect(address).is_err());
    }
    #[test]
    fn docs_are_public_but_actions_require_authentication_and_numeric_host() {
        assert!(matches!(parse("GET /docs", HOST, ""), Ok(None)));
        assert!(matches!(
            parse("GET /v1/state", HOST, ""),
            Err(Error(401, _))
        ));
        assert!(matches!(
            parse("GET /docs", "Host: example.com\r\n", ""),
            Err(Error(403, _))
        ));
        assert!(matches!(
            parse(
                "GET /docs",
                &format!("{HOST}Origin: https://example.com\r\n"),
                ""
            ),
            Err(Error(403, _))
        ));
    }
    #[test]
    fn authenticated_requests_decode_queries_and_enforce_unambiguous_body() {
        let base = format!("{HOST}Authorization: Bearer private-token\r\n");
        let r = parse("GET /v1/search?q=caf%C3%A9+au+lait", &base, "")
            .unwrap()
            .unwrap();
        assert_eq!(r.query["q"], "café au lait");
        assert!(matches!(
            parse("GET /v1/search?q=a&q=b", &base, ""),
            Err(Error(400, _))
        ));
        let body = r#"{"op":"select"}"#;
        let headers = format!(
            "{base}Content-Type: application/json\r\nContent-Length: {}\r\n",
            body.len()
        );
        assert_eq!(
            parse("POST /v1/action", &headers, body)
                .unwrap()
                .unwrap()
                .body["op"],
            "select"
        );
        assert!(matches!(
            parse(
                "POST /v1/action",
                &format!("{headers}Content-Length: 0\r\n"),
                body
            ),
            Err(Error(400, _))
        ));
    }
}
