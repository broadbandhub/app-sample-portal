//! A read-only status page for the subscriber, served from the gateway.
//!
//! It answers GET on three paths: the page, the same reading as JSON, and
//! a stylesheet. What it shows it reads from the gateway's data model
//! through the USP Broker, as a client, and it writes nothing: there is
//! no request that changes the gateway, and no code that could make one.

mod gateway;
mod http;
mod page;

use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

struct Config {
    port: u16,
    title: String,
    password: Option<String>,
    refresh: u64,
    socket: Option<String>,
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

impl Config {
    fn from_env() -> Result<Config, String> {
        let number =
            |name: &str, default: u64, range: std::ops::RangeInclusive<u64>| match env(name) {
                None => Ok(default),
                Some(v) => v
                    .parse()
                    .ok()
                    .filter(|n| range.contains(n))
                    .ok_or_else(|| format!("{name} is {} to {}", range.start(), range.end())),
            };
        Ok(Config {
            port: number("PORTAL_PORT", 8080, 1..=65535)? as u16,
            title: env("PORTAL_TITLE").unwrap_or_else(|| "My connection".into()),
            password: env("PORTAL_PASSWORD"),
            refresh: number("PORTAL_REFRESH_SECONDS", 15, 5..=3600)?,
            socket: env("PORTAL_USP_SOCKET"),
        })
    }
}

/// The last reading and when it was taken. However many people look, the
/// gateway is read at most once a refresh period.
struct Cache {
    taken: Option<Instant>,
    reading: Result<gateway::Snapshot, String>,
}

impl Cache {
    fn current(&mut self, cfg: &Config) -> &Result<gateway::Snapshot, String> {
        let stale = self
            .taken
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(cfg.refresh));
        if stale {
            self.reading = gateway::read(cfg.socket.as_deref());
            if let Err(e) = &self.reading {
                eprintln!("portal: gateway: {e}");
            }
            self.taken = Some(Instant::now());
        }
        &self.reading
    }
}

fn serve(stream: &mut TcpStream, cfg: &Config, cache: &mut Cache) {
    let Some(request) = http::read(stream) else {
        return http::respond(
            stream,
            "400 Bad Request",
            "text/plain",
            "",
            "Bad request.\n",
        );
    };
    if request.method != "GET" {
        return http::respond(
            stream,
            "405 Method Not Allowed",
            "text/plain",
            "Allow: GET\r\n",
            "This page is read-only.\n",
        );
    }
    if let Some(wanted) = &cfg.password {
        if !request
            .password
            .as_deref()
            .is_some_and(|given| http::same(given, wanted))
        {
            let ask = "WWW-Authenticate: Basic realm=\"gateway\", charset=\"UTF-8\"\r\n";
            return http::respond(
                stream,
                "401 Unauthorized",
                "text/plain",
                ask,
                "A password is needed.\n",
            );
        }
    }
    match request.path.as_str() {
        "/" => http::respond(
            stream,
            "200 OK",
            "text/html; charset=utf-8",
            "",
            &page::html(&cfg.title, cache.current(cfg), cfg.refresh),
        ),
        "/status.json" => http::respond(
            stream,
            "200 OK",
            "application/json",
            "",
            &page::json(cache.current(cfg)),
        ),
        "/style.css" => http::respond(stream, "200 OK", "text/css", "", page::STYLE),
        _ => http::respond(stream, "404 Not Found", "text/plain", "", "Not found.\n"),
    }
}

fn main() {
    let cfg = match Config::from_env() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("portal: {e}");
            std::process::exit(2);
        }
    };
    let mut cache = Cache {
        taken: None,
        reading: Err("not read yet".into()),
    };
    if std::env::args().any(|a| a == "--once") {
        println!("{}", page::json(cache.current(&cfg)));
        return;
    }
    let listener = match TcpListener::bind(("0.0.0.0", cfg.port)) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("portal: port {}: {e}", cfg.port);
            std::process::exit(1);
        }
    };
    eprintln!("portal: listening on port {}", cfg.port);
    // One connection at a time. A page for one home has no need of more,
    // and nothing a slow client does can cost more than its timeout.
    for mut stream in listener.incoming().flatten() {
        serve(&mut stream, &cfg, &mut cache);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    /// Sends one request to a server holding a fixed reading and returns
    /// the whole response.
    fn ask(request: &str, password: Option<&str>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let password = password.map(str::to_string);
        std::thread::spawn(move || {
            let cfg = Config {
                port: 0,
                title: "Home".into(),
                password,
                refresh: 3600,
                socket: None,
            };
            let reading = Ok(gateway::Snapshot {
                device: vec![("Model", "Gateway".into())],
                ..Default::default()
            });
            let mut cache = Cache {
                taken: Some(Instant::now()),
                reading,
            };
            let (mut stream, _) = listener.accept().unwrap();
            serve(&mut stream, &cfg, &mut cache);
        });
        let mut s = TcpStream::connect(addr).unwrap();
        // A request the server gives up on is closed with some of it
        // unread, which can reset the connection: what arrived is what
        // counts.
        let _ = s.write_all(request.as_bytes());
        let mut out = Vec::new();
        let _ = s.read_to_end(&mut out);
        String::from_utf8_lossy(&out).into_owned()
    }

    #[test]
    fn serves_the_page_the_json_and_the_stylesheet() {
        let page = ask("GET / HTTP/1.1\r\n\r\n", None);
        assert!(
            page.starts_with("HTTP/1.1 200 OK\r\n")
                && page.contains("<th>Model</th><td>Gateway</td>")
        );
        assert!(page.contains("Content-Security-Policy: default-src 'none'; style-src 'self'\r\n"));
        assert!(ask("GET /status.json HTTP/1.1\r\n\r\n", None).ends_with(
            r#"{"gateway":{"Model":"Gateway"},"interfaces":null,"devices":null,"wifi":null}"#
        ));
        assert!(ask("GET /style.css HTTP/1.1\r\n\r\n", None).contains("Content-Type: text/css\r\n"));
    }

    #[test]
    fn anything_but_a_get_of_a_known_path_is_refused() {
        assert!(
            ask("POST / HTTP/1.1\r\nContent-Length: 0\r\n\r\n", None).starts_with("HTTP/1.1 405 ")
        );
        assert!(ask("DELETE /status.json HTTP/1.1\r\n\r\n", None).starts_with("HTTP/1.1 405 "));
        assert!(ask("GET /../etc/passwd HTTP/1.1\r\n\r\n", None).starts_with("HTTP/1.1 404 "));
        assert!(ask("garbage\r\n\r\n", None).starts_with("HTTP/1.1 400 "));
        assert!(
            ask(&format!("GET /{} HTTP/1.1\r\n\r\n", "a".repeat(5000)), None)
                .starts_with("HTTP/1.1 400 ")
        );
    }

    #[test]
    fn a_password_guards_every_path() {
        assert!(ask("GET / HTTP/1.1\r\n\r\n", Some("s3cret")).starts_with("HTTP/1.1 401 "));
        assert!(ask("GET /style.css HTTP/1.1\r\n\r\n", Some("s3cret")).starts_with("HTTP/1.1 401 "));
        // "home:wrong", then "home:s3cret"
        assert!(ask(
            "GET / HTTP/1.1\r\nAuthorization: Basic aG9tZTp3cm9uZw==\r\n\r\n",
            Some("s3cret")
        )
        .starts_with("HTTP/1.1 401 "));
        assert!(ask(
            "GET / HTTP/1.1\r\nAuthorization: Basic aG9tZTpzM2NyZXQ=\r\n\r\n",
            Some("s3cret")
        )
        .starts_with("HTTP/1.1 200 "));
    }
}
