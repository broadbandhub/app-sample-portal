//! What the page shows, read from the gateway's data model through the
//! USP Broker. Standard TR-181 paths only, and nothing is written.

use std::time::Duration;
use usp::client::{Client, Found};

/// Rows kept of any one table, and characters of any one value. A home
/// has tens of devices; the bounds are for the gateway that reports
/// thousands, or a client that names itself with a megabyte.
const MAX_ROWS: usize = 256;
const MAX_VALUE: usize = 128;

const DEVICE: [(&str, &str); 4] = [
    ("Manufacturer", "Device.DeviceInfo.Manufacturer"),
    ("Model", "Device.DeviceInfo.ModelName"),
    ("Software version", "Device.DeviceInfo.SoftwareVersion"),
    ("Uptime", "Device.DeviceInfo.UpTime"),
];
const INTERFACES: &str = "Device.IP.Interface.";
const HOSTS: &str = "Device.Hosts.Host.";
const SSIDS: &str = "Device.WiFi.SSID.";

#[derive(Default, Debug, PartialEq)]
pub struct Interface {
    pub name: String,
    pub status: String,
    pub addresses: Vec<String>,
}

#[derive(Default, Debug, PartialEq)]
pub struct Host {
    pub name: String,
    pub address: String,
    pub active: bool,
}

#[derive(Default, Debug, PartialEq, Clone)]
pub struct Ssid {
    pub name: String,
    pub status: String,
}

/// One reading of the gateway. A section the gateway refused or does not
/// have is None, which the page says; it is not an empty list.
#[derive(Default, Debug, PartialEq)]
pub struct Snapshot {
    pub device: Vec<(&'static str, String)>,
    pub interfaces: Option<Vec<Interface>>,
    pub hosts: Option<Vec<Host>>,
    pub ssids: Option<Vec<Ssid>>,
}

fn clip(value: &str) -> String {
    value.chars().take(MAX_VALUE).collect()
}

/// The instance number and the rest of a path under a table:
/// `Device.Hosts.Host.3.HostName` under `Device.Hosts.Host.` is
/// `(3, "HostName")`.
fn row<'a>(table: &str, path: &'a str) -> Option<(u32, &'a str)> {
    let (instance, rest) = path.strip_prefix(table)?.split_once('.')?;
    Some((instance.parse().ok()?, rest))
}

/// The rows of a table from a Get's results, in instance order, each
/// built up by `put(row, name under the row, value)`. None when every
/// path asked of the table was refused.
fn rows<T: Default>(
    found: &[Found],
    table: &str,
    put: impl Fn(&mut T, &str, &str),
) -> Option<Vec<T>> {
    let of_table: Vec<&Found> = found
        .iter()
        .filter(|f| f.requested.starts_with(table))
        .collect();
    if of_table.iter().all(|f| f.error.is_some()) {
        return None;
    }
    let mut out: Vec<(u32, T)> = Vec::new();
    for (path, value) in of_table.iter().flat_map(|f| &f.params) {
        let Some((instance, name)) = row(table, path) else {
            continue;
        };
        let at = match out.iter().position(|(i, _)| *i == instance) {
            Some(at) => at,
            None if out.len() < MAX_ROWS => {
                out.push((instance, T::default()));
                out.len() - 1
            }
            None => continue,
        };
        put(&mut out[at].1, name, value);
    }
    out.sort_by_key(|(i, _)| *i);
    Some(out.into_iter().map(|(_, t)| t).collect())
}

pub fn snapshot(found: &[Found]) -> Snapshot {
    let value = |path: &str| {
        found
            .iter()
            .flat_map(|f| &f.params)
            .find(|(p, _)| p == path)
            .map(|(_, v)| clip(v))
    };
    let mut snapshot = Snapshot {
        device: DEVICE
            .iter()
            .filter_map(|(label, path)| Some((*label, value(path)?)))
            .collect(),
        interfaces: rows(found, INTERFACES, |i: &mut Interface, name, v| match name {
            "Name" => i.name = clip(v),
            "Status" => i.status = clip(v),
            _ if name.ends_with(".IPAddress") && !v.is_empty() && i.addresses.len() < 8 => {
                i.addresses.push(clip(v))
            }
            _ => {}
        }),
        hosts: rows(found, HOSTS, |h: &mut Host, name, v| match name {
            "HostName" => h.name = clip(v),
            "IPAddress" => h.address = clip(v),
            "Active" => h.active = v == "true" || v == "1",
            _ => {}
        }),
        ssids: rows(found, SSIDS, |s: &mut Ssid, name, v| match name {
            "SSID" => s.name = clip(v),
            "Status" => s.status = clip(v),
            _ => {}
        }),
    };
    // A data model lists interfaces that are placeholders, and the
    // loopback; neither is the subscriber's concern.
    if let Some(interfaces) = &mut snapshot.interfaces {
        interfaces.retain(|i| !i.name.is_empty() && i.name != "lo");
    }
    // The same network on two bands is two rows of the table and one
    // network to the subscriber.
    if let Some(ssids) = &mut snapshot.ssids {
        let mut seen: Vec<Ssid> = Vec::new();
        for s in ssids.drain(..) {
            if !s.name.is_empty() && !seen.contains(&s) {
                seen.push(s);
            }
        }
        *ssids = seen;
    }
    snapshot
}

/// Reads the gateway once. The connection is made for the read and
/// dropped after it, so a Broker that restarts costs one failed page.
pub fn read(socket: Option<&str>) -> Result<Snapshot, String> {
    let mut client =
        Client::connect(socket, "os::portal", Duration::from_secs(5)).map_err(|e| e.to_string())?;
    let mut paths: Vec<String> = DEVICE.iter().map(|(_, p)| p.to_string()).collect();
    for (table, names) in [
        (
            INTERFACES,
            &["Name", "Status", "IPv4Address.*.IPAddress"][..],
        ),
        (HOSTS, &["HostName", "IPAddress", "Active"][..]),
        (SSIDS, &["SSID", "Status"][..]),
    ] {
        paths.extend(names.iter().map(|n| format!("{table}*.{n}")));
    }
    let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
    client
        .get(&paths)
        .map(|found| snapshot(&found))
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(requested: &str, params: &[(&str, &str)]) -> Found {
        Found {
            requested: requested.into(),
            error: None,
            params: params
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        }
    }

    #[test]
    fn tables_are_grouped_by_instance_in_order() {
        let s = snapshot(&[
            found(
                "Device.Hosts.Host.*.HostName",
                &[
                    ("Device.Hosts.Host.2.HostName", "tv"),
                    ("Device.Hosts.Host.1.HostName", "phone"),
                ],
            ),
            found(
                "Device.Hosts.Host.*.Active",
                &[
                    ("Device.Hosts.Host.1.Active", "true"),
                    ("Device.Hosts.Host.2.Active", "false"),
                ],
            ),
            found(
                "Device.IP.Interface.*.IPv4Address.*.IPAddress",
                &[("Device.IP.Interface.1.IPv4Address.1.IPAddress", "192.0.2.1")],
            ),
            found(
                "Device.IP.Interface.*.Name",
                &[("Device.IP.Interface.1.Name", "eth1")],
            ),
            found(
                "Device.DeviceInfo.ModelName",
                &[("Device.DeviceInfo.ModelName", "Gateway")],
            ),
        ]);
        let hosts = s.hosts.unwrap();
        assert_eq!((hosts[0].name.as_str(), hosts[0].active), ("phone", true));
        assert_eq!((hosts[1].name.as_str(), hosts[1].active), ("tv", false));
        assert_eq!(s.interfaces.unwrap()[0].addresses, ["192.0.2.1"]);
        assert_eq!(s.device, [("Model", "Gateway".to_string())]);
    }

    #[test]
    fn placeholders_loopback_and_repeated_networks_are_left_out() {
        let s = snapshot(&[
            found(
                "Device.IP.Interface.*.Name",
                &[
                    ("Device.IP.Interface.1.Name", "lo"),
                    ("Device.IP.Interface.2.Name", "eth1"),
                    ("Device.IP.Interface.3.Name", ""),
                ],
            ),
            found(
                "Device.WiFi.SSID.*.SSID",
                &[
                    ("Device.WiFi.SSID.1.SSID", "home"),
                    ("Device.WiFi.SSID.2.SSID", "home"),
                    ("Device.WiFi.SSID.3.SSID", ""),
                ],
            ),
        ]);
        let names: Vec<String> = s.interfaces.unwrap().into_iter().map(|i| i.name).collect();
        assert_eq!(names, ["eth1"]);
        assert_eq!(s.ssids.unwrap().len(), 1);
    }

    #[test]
    fn a_refused_table_is_none_and_an_empty_one_is_empty() {
        let refused = Found {
            requested: "Device.WiFi.SSID.*.SSID".into(),
            error: Some((7026, "invalid path".into())),
            params: vec![],
        };
        let s = snapshot(&[refused, found("Device.Hosts.Host.*.HostName", &[])]);
        assert_eq!(s.ssids, None);
        assert_eq!(s.hosts, Some(vec![]));
    }

    #[test]
    fn rows_and_values_are_bounded() {
        let many: Vec<(String, String)> = (1..=300)
            .map(|i| (format!("Device.Hosts.Host.{i}.HostName"), "x".repeat(1000)))
            .collect();
        let s = snapshot(&[Found {
            requested: "Device.Hosts.Host.*.HostName".into(),
            error: None,
            params: many,
        }]);
        let hosts = s.hosts.unwrap();
        assert_eq!(hosts.len(), MAX_ROWS);
        assert_eq!(hosts[0].name.len(), MAX_VALUE);
    }
}
