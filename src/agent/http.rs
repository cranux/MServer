//! Just enough HTTP/1.1 for MCP on this computer: requests with a body, answers with one.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

const HEADERS_LIMIT: usize = 64 * 1024;
const BODY_LIMIT: usize = 16 * 1024 * 1024;

pub struct Request {
    pub method: String,
    pub path: String,
    /// Names in lower case.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
}

pub struct Response {
    pub status: u16,
    pub content_type: &'static str,
    pub headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
}

impl Response {
    pub fn json(status: u16, v: &serde_json::Value) -> Self {
        Self {
            status,
            content_type: "application/json",
            headers: vec![],
            body: serde_json::to_vec(v).unwrap_or_default(),
        }
    }

    pub fn text(status: u16, text: &str) -> Self {
        Self {
            status,
            content_type: "text/plain; charset=utf-8",
            headers: vec![],
            body: text.as_bytes().to_vec(),
        }
    }

    pub fn empty(status: u16) -> Self {
        Self {
            body: vec![],
            ..Self::text(status, "")
        }
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        202 => "Accepted",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        413 => "Payload Too Large",
        _ => "Error",
    }
}

fn bad(text: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, text.to_string())
}

/// One line, without its end; `None` at the end of the stream.
fn line(r: &mut impl BufRead, budget: &mut usize) -> io::Result<Option<String>> {
    let mut buf = vec![];
    let n = r.take(*budget as u64 + 1).read_until(b'\n', &mut buf)?;
    if n == 0 {
        return Ok(None);
    }
    if n > *budget {
        return Err(bad("headers too long"));
    }
    *budget -= n;
    while buf.last().is_some_and(|b| *b == b'\n' || *b == b'\r') {
        buf.pop();
    }
    String::from_utf8(buf).map(Some).map_err(|_| bad("not UTF-8"))
}

/// The next request; `None` once the other side is done.
pub fn read_request(r: &mut impl BufRead, w: &mut impl Write) -> io::Result<Option<Request>> {
    let mut budget = HEADERS_LIMIT;
    let first = loop {
        match line(r, &mut budget)? {
            None => return Ok(None),
            // Some send an empty line after a body.
            Some(l) if l.is_empty() => continue,
            Some(l) => break l,
        }
    };
    let mut words = first.split(' ');
    let (Some(method), Some(path)) = (words.next(), words.next()) else {
        return Err(bad("bad request line"));
    };
    let mut headers = vec![];
    loop {
        let l = line(r, &mut budget)?.ok_or_else(|| bad("headers end early"))?;
        if l.is_empty() {
            break;
        }
        let (name, value) = l.split_once(':').ok_or_else(|| bad("bad header"))?;
        headers.push((name.trim().to_ascii_lowercase(), value.trim().to_string()));
    }
    let mut req = Request {
        method: method.to_string(),
        path: path.to_string(),
        headers,
        body: vec![],
    };
    if req.header("expect").is_some_and(|e| e.eq_ignore_ascii_case("100-continue")) {
        w.write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
        w.flush()?;
    }
    if req.header("transfer-encoding").is_some_and(|t| t.to_ascii_lowercase().contains("chunked")) {
        loop {
            let mut budget = 1024;
            let size = line(r, &mut budget)?.ok_or_else(|| bad("chunk ends early"))?;
            let size = size.split(';').next().unwrap_or_default().trim();
            let size = usize::from_str_radix(size, 16).map_err(|_| bad("bad chunk size"))?;
            if size == 0 {
                // Trailers, then the empty line.
                let mut budget = HEADERS_LIMIT;
                while line(r, &mut budget)?.is_some_and(|l| !l.is_empty()) {}
                break;
            }
            if req.body.len() + size > BODY_LIMIT {
                return Err(bad("body too large"));
            }
            let start = req.body.len();
            req.body.resize(start + size, 0);
            r.read_exact(&mut req.body[start..])?;
            let mut budget = 16;
            line(r, &mut budget)?;
        }
    } else if let Some(len) = req.header("content-length") {
        let len: usize = len.parse().map_err(|_| bad("bad length"))?;
        if len > BODY_LIMIT {
            return Err(bad("body too large"));
        }
        req.body = vec![0; len];
        r.read_exact(&mut req.body)?;
    }
    Ok(Some(req))
}

pub fn write_response(w: &mut impl Write, r: &Response, keep: bool) -> io::Result<()> {
    let mut head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: {}\r\n",
        r.status,
        reason(r.status),
        r.content_type,
        r.body.len(),
        if keep { "keep-alive" } else { "close" }
    );
    for (name, value) in &r.headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    w.write_all(head.as_bytes())?;
    w.write_all(&r.body)?;
    w.flush()
}

/// Answers the requests on one connection until it closes.
pub fn serve(stream: TcpStream, handle: impl Fn(&Request) -> Response) -> io::Result<()> {
    // An agent that went quiet holds nothing for long.
    stream.set_read_timeout(Some(Duration::from_secs(300)))?;
    let mut w = stream.try_clone()?;
    let mut r = BufReader::new(stream);
    loop {
        let req = match read_request(&mut r, &mut w) {
            Ok(Some(req)) => req,
            Ok(None) => return Ok(()),
            Err(e) if e.kind() == io::ErrorKind::InvalidData => {
                let status = if e.to_string().contains("too large") { 413 } else { 400 };
                return write_response(&mut w, &Response::text(status, &e.to_string()), false);
            }
            Err(e) => return Err(e),
        };
        let keep = !req.header("connection").is_some_and(|c| c.eq_ignore_ascii_case("close"));
        write_response(&mut w, &handle(&req), keep)?;
        if !keep {
            return Ok(());
        }
    }
}

fn host_name(host: &str) -> &str {
    let host = host.trim();
    if let Some(rest) = host.strip_prefix('[') {
        return rest.split(']').next().unwrap_or_default();
    }
    host.rsplit_once(':').map_or(host, |(h, _)| h)
}

fn is_local_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    matches!(name.as_str(), "localhost" | "127.0.0.1" | "::1")
}

/// The `Host` header of a request to this computer. Another name means a web page that had its
/// own name point here.
pub fn is_local_host(host: &str) -> bool {
    is_local_name(host_name(host))
}

/// Only pages on this computer may call, and programs, which send no `Origin`.
pub fn is_local_origin(origin: &str) -> bool {
    let rest = origin.split_once("://").map_or("", |(_, r)| r);
    is_local_name(host_name(rest.split('/').next().unwrap_or_default()))
}

pub fn bearer_is(req: &Request, token: &str) -> bool {
    let given = req.header("authorization").and_then(|a| {
        let (scheme, value) = a.split_once(' ')?;
        scheme.eq_ignore_ascii_case("bearer").then(|| value.trim())
    });
    // As long whatever is given, so that the time it takes tells nothing.
    given.is_some_and(|g| {
        g.len() == token.len() && g.bytes().zip(token.bytes()).fold(0, |acc, (a, b)| acc | (a ^ b)) == 0
    })
}

/// Sends a request to this computer and returns the status and body of the answer.
pub fn request(port: u16, method: &str, path: &str, token: Option<&str>, body: &[u8]) -> io::Result<(u16, Vec<u8>)> {
    let addr: SocketAddr = ([127, 0, 0, 1], port).into();
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(3))?;
    let mut head = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    if let Some(t) = token {
        head.push_str(&format!("Authorization: Bearer {t}\r\n"));
    }
    head.push_str("\r\n");
    s.write_all(head.as_bytes())?;
    s.write_all(body)?;
    s.flush()?;
    let mut r = BufReader::new(s);
    let mut budget = HEADERS_LIMIT;
    let first = line(&mut r, &mut budget)?.ok_or_else(|| bad("no answer"))?;
    let status: u16 = first
        .split(' ')
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| bad("bad status line"))?;
    let mut len = None;
    loop {
        let l = line(&mut r, &mut budget)?.ok_or_else(|| bad("headers end early"))?;
        if l.is_empty() {
            break;
        }
        if let Some((name, value)) = l.split_once(':') {
            if name.trim().eq_ignore_ascii_case("content-length") {
                len = value.trim().parse::<usize>().ok();
            }
        }
    }
    let mut out = vec![];
    match len {
        Some(n) => {
            out.resize(n, 0);
            r.read_exact(&mut out)?;
        }
        None => {
            r.read_to_end(&mut out)?;
        }
    }
    Ok((status, out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(raw: &str) -> io::Result<Option<Request>> {
        let mut w = vec![];
        read_request(&mut BufReader::new(raw.as_bytes()), &mut w)
    }

    #[test]
    fn requests_are_read() {
        let r = parse("POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:9393\r\nContent-Length: 4\r\nAUTHORIZATION: Bearer abc\r\n\r\n{}{}")
            .unwrap()
            .unwrap();
        assert_eq!((r.method.as_str(), r.path.as_str()), ("POST", "/mcp"));
        assert_eq!(r.body, b"{}{}");
        assert!(bearer_is(&r, "abc"));
        assert!(!bearer_is(&r, "abd"));
        assert!(!bearer_is(&r, "ab"));
        let r = parse("POST /mcp HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2;x=y\r\nde\r\n0\r\n\r\n")
            .unwrap()
            .unwrap();
        assert_eq!(r.body, b"abcde");
        assert!(parse("").unwrap().is_none());
        assert!(parse("GET\r\n\r\n").is_err());
        let huge = format!("POST / HTTP/1.1\r\nContent-Length: {}\r\n\r\n", BODY_LIMIT + 1);
        assert!(matches!(parse(&huge), Err(e) if e.to_string().contains("too large")));
    }

    #[test]
    fn only_this_computer() {
        assert!(is_local_host("127.0.0.1:9393"));
        assert!(is_local_host("localhost"));
        assert!(is_local_host("[::1]:9393"));
        assert!(!is_local_host("evil.example:9393"));
        assert!(is_local_origin("http://localhost:3000"));
        assert!(is_local_origin("http://[::1]:5173/x"));
        assert!(!is_local_origin("https://example.com"));
        assert!(!is_local_origin("null"));
    }

    #[test]
    fn a_round_trip() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (s, _) = listener.accept().unwrap();
            serve(s, |req| Response::json(200, &serde_json::json!({ "got": String::from_utf8_lossy(&req.body) })))
        });
        let (status, body) = request(port, "POST", "/mcp", Some("t"), b"hello").unwrap();
        assert_eq!(status, 200);
        let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["got"], "hello");
    }
}
