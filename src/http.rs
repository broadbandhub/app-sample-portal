//! The smallest HTTP server the page needs: GET of three fixed paths,
//! one connection at a time, every read and write bounded.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

/// A request's head is read up to this size and no further.
const MAX_HEAD: usize = 4096;
const IO_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Debug, PartialEq)]
pub struct Request {
    pub method: String,
    pub path: String,
    /// The password from an `Authorization: Basic` header, decoded.
    pub password: Option<String>,
}

fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0);
    for c in text.trim_end_matches('=').bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

/// Parses a request's head. The path is taken without its query.
pub fn parse(head: &str) -> Option<Request> {
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let (method, target, version) = (first.next()?, first.next()?, first.next()?);
    if !version.starts_with("HTTP/1.") || !target.starts_with('/') {
        return None;
    }
    let password = lines
        .filter_map(|l| l.split_once(':'))
        .find(|(name, _)| name.eq_ignore_ascii_case("authorization"))
        .and_then(|(_, value)| value.trim().strip_prefix("Basic "))
        .and_then(base64_decode)
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .and_then(|login| login.split_once(':').map(|(_, p)| p.to_string()));
    Some(Request {
        method: method.to_string(),
        path: target.split('?').next()?.to_string(),
        password,
    })
}

/// Reads a request's head from a connection, or None if it is not one
/// within the size and time allowed.
pub fn read(stream: &mut TcpStream) -> Option<Request> {
    stream.set_read_timeout(Some(IO_TIMEOUT)).ok()?;
    stream.set_write_timeout(Some(IO_TIMEOUT)).ok()?;
    let mut buf = [0u8; MAX_HEAD];
    let mut len = 0;
    while !buf[..len].windows(4).any(|w| w == b"\r\n\r\n") {
        if len == buf.len() {
            return None;
        }
        match stream.read(&mut buf[len..]) {
            Ok(0) | Err(_) => return None,
            Ok(n) => len += n,
        }
    }
    parse(std::str::from_utf8(&buf[..len]).ok()?)
}

/// Whether two strings are equal, in time that depends on their lengths
/// only.
pub fn same(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0, |acc, (x, y)| acc | (x ^ y))
            == 0
}

pub fn respond(stream: &mut TcpStream, status: &str, content_type: &str, extra: &str, body: &str) {
    // Nothing on the page needs a script, a frame or another origin, so
    // the browser is told to allow none.
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\
Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\nReferrer-Policy: no-referrer\r\n\
Content-Security-Policy: default-src 'none'; style-src 'self'\r\n{extra}\r\n",
        body.len()
    );
    let _ = stream
        .write_all(head.as_bytes())
        .and_then(|_| stream.write_all(body.as_bytes()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_get_and_drops_the_query() {
        let r = parse("GET /status.json?x=1 HTTP/1.1\r\nHost: gateway\r\n\r\n").unwrap();
        assert_eq!(
            (r.method.as_str(), r.path.as_str(), r.password),
            ("GET", "/status.json", None)
        );
        assert_eq!(parse("GET http://elsewhere/ HTTP/1.1\r\n\r\n"), None);
        assert_eq!(parse("GET / SPDY/3\r\n\r\n"), None);
        assert_eq!(parse("nonsense"), None);
    }

    #[test]
    fn reads_the_password_of_a_basic_login() {
        // "home:s3cret:with:colons"
        let r = parse(
            "GET / HTTP/1.1\r\nauthorization: Basic aG9tZTpzM2NyZXQ6d2l0aDpjb2xvbnM=\r\n\r\n",
        )
        .unwrap();
        assert_eq!(r.password.as_deref(), Some("s3cret:with:colons"));
        assert_eq!(
            parse("GET / HTTP/1.1\r\nAuthorization: Basic !!!\r\n\r\n")
                .unwrap()
                .password,
            None
        );
        assert_eq!(
            parse("GET / HTTP/1.1\r\nAuthorization: Bearer abc\r\n\r\n")
                .unwrap()
                .password,
            None
        );
    }

    #[test]
    fn same_compares_whole_strings() {
        assert!(same("s3cret", "s3cret"));
        assert!(!same("s3cret", "s3creT") && !same("s3cret", "s3cre") && !same("", "x"));
    }
}
