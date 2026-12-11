//! The page, as HTML and as JSON. Everything shown came from the
//! gateway's data model, and some of it (a host's name, an SSID) was
//! chosen by whoever joined the network, so every value is escaped.

use crate::gateway::Snapshot;

pub const STYLE: &str = "body{font:16px/1.5 system-ui,sans-serif;margin:2rem auto;max-width:44rem;padding:0 1rem;color:#222}\
h1{font-size:1.5rem}h2{font-size:1.1rem;margin-top:2rem}table{border-collapse:collapse;width:100%}\
td,th{text-align:left;padding:.3rem .6rem .3rem 0;border-bottom:1px solid #ddd}.off{color:#888}p.note{color:#666}";

pub fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

pub fn json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Seconds as the two largest units: `3 days 4 hours`.
pub fn duration(seconds: u64) -> String {
    let units = [
        ("day", 86_400),
        ("hour", 3_600),
        ("minute", 60),
        ("second", 1),
    ];
    let mut parts = Vec::new();
    let mut left = seconds;
    for (name, size) in units {
        let n = left / size;
        left %= size;
        if n > 0 && parts.len() < 2 {
            parts.push(format!("{n} {name}{}", if n == 1 { "" } else { "s" }));
        }
    }
    if parts.is_empty() {
        "0 seconds".into()
    } else {
        parts.join(" ")
    }
}

fn section<T>(
    out: &mut String,
    title: &str,
    rows: &Option<Vec<T>>,
    head: &str,
    row: impl Fn(&T) -> String,
) {
    out.push_str(&format!("<h2>{title}</h2>"));
    match rows {
        None => out.push_str("<p class=\"note\">This gateway does not report it.</p>"),
        Some(rows) if rows.is_empty() => out.push_str("<p class=\"note\">None.</p>"),
        Some(rows) => {
            out.push_str(&format!("<table><tr>{head}</tr>"));
            for r in rows {
                out.push_str(&row(r));
            }
            out.push_str("</table>");
        }
    }
}

pub fn html(title: &str, reading: &Result<Snapshot, String>, refresh: u64) -> String {
    let title = html_escape(title);
    let mut out = format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
<meta http-equiv=\"refresh\" content=\"{refresh}\"><title>{title}</title><link rel=\"stylesheet\" href=\"/style.css\"></head><body><h1>{title}</h1>"
    );
    match reading {
        Err(_) => {
            out.push_str("<p class=\"note\">The gateway's data model cannot be read from here.</p>")
        }
        Ok(s) => {
            out.push_str("<h2>Gateway</h2><table>");
            for (label, value) in &s.device {
                let shown = match (*label, value.parse::<u64>()) {
                    ("Uptime", Ok(seconds)) => duration(seconds),
                    _ => html_escape(value),
                };
                out.push_str(&format!("<tr><th>{label}</th><td>{shown}</td></tr>"));
            }
            out.push_str("</table>");
            section(
                &mut out,
                "Interfaces",
                &s.interfaces,
                "<th>Name</th><th>Status</th><th>Address</th>",
                |i| {
                    format!(
                        "<tr><td>{}</td><td>{}</td><td>{}</td></tr>",
                        html_escape(&i.name),
                        html_escape(&i.status),
                        html_escape(&i.addresses.join(", "))
                    )
                },
            );
            section(
                &mut out,
                "Devices",
                &s.hosts,
                "<th>Name</th><th>Address</th><th></th>",
                |h| {
                    let (class, state) = if h.active {
                        ("", "Connected")
                    } else {
                        (" class=\"off\"", "Not connected")
                    };
                    format!(
                        "<tr{class}><td>{}</td><td>{}</td><td>{state}</td></tr>",
                        html_escape(&h.name),
                        html_escape(&h.address)
                    )
                },
            );
            section(
                &mut out,
                "Wi-Fi networks",
                &s.ssids,
                "<th>Name</th><th>Status</th>",
                |w| {
                    format!(
                        "<tr><td>{}</td><td>{}</td></tr>",
                        html_escape(&w.name),
                        html_escape(&w.status)
                    )
                },
            );
        }
    }
    out.push_str("</body></html>");
    out
}

fn list<T>(rows: &Option<Vec<T>>, row: impl Fn(&T) -> String) -> String {
    match rows {
        None => "null".into(),
        Some(rows) => format!("[{}]", rows.iter().map(row).collect::<Vec<_>>().join(",")),
    }
}

pub fn json(reading: &Result<Snapshot, String>) -> String {
    match reading {
        Err(e) => format!("{{\"error\":{}}}", json_string(e)),
        Ok(s) => format!(
            "{{\"gateway\":{{{}}},\"interfaces\":{},\"devices\":{},\"wifi\":{}}}",
            s.device
                .iter()
                .map(|(k, v)| format!("{}:{}", json_string(k), json_string(v)))
                .collect::<Vec<_>>()
                .join(","),
            list(&s.interfaces, |i| format!(
                "{{\"name\":{},\"status\":{},\"addresses\":[{}]}}",
                json_string(&i.name),
                json_string(&i.status),
                i.addresses
                    .iter()
                    .map(|a| json_string(a))
                    .collect::<Vec<_>>()
                    .join(",")
            )),
            list(&s.hosts, |h| format!(
                "{{\"name\":{},\"address\":{},\"active\":{}}}",
                json_string(&h.name),
                json_string(&h.address),
                h.active
            )),
            list(&s.ssids, |w| format!(
                "{{\"name\":{},\"status\":{}}}",
                json_string(&w.name),
                json_string(&w.status)
            )),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gateway::{Host, Ssid};

    #[test]
    fn a_hostile_name_cannot_leave_its_cell_or_its_string() {
        let s = Snapshot {
            hosts: Some(vec![Host {
                name: "<script>alert(1)</script>\"'&".into(),
                address: "192.0.2.9".into(),
                active: true,
            }]),
            ssids: Some(vec![Ssid {
                name: "a\"b\\c\n".into(),
                status: "Up".into(),
            }]),
            ..Default::default()
        };
        let page = html("My <connection>", &Ok(s), 30);
        assert!(!page.contains("<script>"));
        assert!(page.contains("&lt;script&gt;alert(1)&lt;/script&gt;&quot;&#39;&amp;"));
        assert!(page.contains("<title>My &lt;connection&gt;</title>"));
        let s = Snapshot {
            ssids: Some(vec![Ssid {
                name: "a\"b\\c\n".into(),
                status: "Up".into(),
            }]),
            ..Default::default()
        };
        assert!(json(&Ok(s)).contains(r#"{"name":"a\"b\\c\u000a","status":"Up"}"#));
    }

    #[test]
    fn a_missing_section_says_so_and_is_null_in_json() {
        let page = html(
            "t",
            &Ok(Snapshot {
                hosts: Some(vec![]),
                ..Default::default()
            }),
            30,
        );
        assert!(page.contains(
            "<h2>Wi-Fi networks</h2><p class=\"note\">This gateway does not report it.</p>"
        ));
        assert!(page.contains("<h2>Devices</h2><p class=\"note\">None.</p>"));
        assert_eq!(
            json(&Ok(Snapshot::default())),
            r#"{"gateway":{},"interfaces":null,"devices":null,"wifi":null}"#
        );
    }

    #[test]
    fn no_broker_is_said_plainly_without_the_reason() {
        let reading = Err("No such file or directory (os error 2)".to_string());
        let page = html("t", &reading, 30);
        assert!(page.contains("cannot be read from here") && !page.contains("os error"));
        assert_eq!(
            json(&reading),
            r#"{"error":"No such file or directory (os error 2)"}"#
        );
    }

    #[test]
    fn durations_take_two_units() {
        assert_eq!(duration(0), "0 seconds");
        assert_eq!(duration(61), "1 minute 1 second");
        assert_eq!(duration(3 * 86_400 + 4 * 3_600 + 59), "3 days 4 hours");
    }
}
