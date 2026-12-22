//! Womit sich dieses Gerät verbinden soll: ein gefundenes Gerät oder eine eingetippte Adresse.

use std::net::{IpAddr, Ipv6Addr, SocketAddr, ToSocketAddrs};
use std::time::Duration;

use serde::Deserialize;
use weile_core::tr;

use super::failure::{SyncFailure, SyncFailureKind};

/// So lange darf die Namensauflösung dauern.
const LOOKUP: Duration = Duration::from_secs(10);

/// Ziel von `Manager::connect_new`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "SyncTarget"))]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum Target {
    /// Aus `SyncStatus::found`.
    Found { device_id: String },
    /// Eingetippt, siehe [`parse_address`].
    Address { text: String },
}

/// Rechnername oder IP-Adresse mit Port.
#[derive(Debug, Clone, PartialEq)]
pub struct Address {
    pub host: String,
    pub port: u16,
}

/// IPv4, IPv6 (mit Port in eckigen Klammern) oder Rechnername, jeweils mit oder ohne Port.
pub fn parse_address(text: &str, default_port: u16) -> Result<Address, SyncFailure> {
    let bad = || {
        SyncFailure::new(
            SyncFailureKind::BadAddress,
            tr!(
                "Das ist keine Adresse. Beispiele: 192.168.1.5, 192.168.1.5:47331 oder mac.local",
                "This is not an address. Examples: 192.168.1.5, 192.168.1.5:47331 or mac.local"
            ),
        )
    };
    let text = text.trim();
    let address = |host: &str, port| Address {
        host: host.to_string(),
        port,
    };
    if let Ok(ip) = text.parse::<Ipv6Addr>() {
        return Ok(address(&ip.to_string(), default_port));
    }
    let port = |p: &str| p.parse::<u16>().ok().filter(|p| *p > 0).ok_or_else(bad);
    if let Some(rest) = text.strip_prefix('[') {
        let (ip, after) = rest.split_once(']').ok_or_else(bad)?;
        ip.parse::<Ipv6Addr>().map_err(|_| bad())?;
        return Ok(match after.strip_prefix(':') {
            Some(p) => address(ip, port(p)?),
            None if after.is_empty() => address(ip, default_port),
            None => return Err(bad()),
        });
    }
    let (host, port) = match text.split_once(':') {
        Some((host, p)) => (host, port(p)?),
        None => (text, default_port),
    };
    let label = |l: &str| {
        (1..=63).contains(&l.len())
            && l.chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
    };
    let name = host.strip_suffix('.').unwrap_or(host);
    if name.len() > 253 || !name.split('.').all(label) {
        return Err(bad());
    }
    // Nur Ziffern und Punkte, aber keine IPv4-Adresse: vertippt. Manche Systeme läsen es anders.
    let digits = name.chars().all(|c| c.is_ascii_digit() || c == '.');
    if digits && name.parse::<IpAddr>().is_err() {
        return Err(bad());
    }
    Ok(address(name, port))
}

impl Address {
    /// Alle Adressen dazu; leer, wenn der Name nicht bekannt ist.
    pub async fn lookup(self) -> Vec<SocketAddr> {
        let find = tokio::task::spawn_blocking(move || {
            let found = (self.host.as_str(), self.port).to_socket_addrs();
            found.map(Iterator::collect).unwrap_or_default()
        });
        match tokio::time::timeout(LOOKUP, find).await {
            Ok(Ok(found)) => found,
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_parsed() {
        let ok = |text: &str| {
            let a = parse_address(text, 47_333).unwrap_or_else(|e| panic!("{text}: {e}"));
            (a.host, a.port)
        };
        let is = |host: &str, port: u16| (host.to_string(), port);
        assert_eq!(ok("192.168.1.5"), is("192.168.1.5", 47_333));
        assert_eq!(ok(" 192.168.1.5:47332\n"), is("192.168.1.5", 47_332));
        assert_eq!(ok("[fe80::1]:1"), is("fe80::1", 1));
        assert_eq!(ok("[fe80::1]"), is("fe80::1", 47_333));
        assert_eq!(ok("fe80::1"), is("fe80::1", 47_333));
        assert_eq!(ok("mac.local"), is("mac.local", 47_333));
        assert_eq!(ok("Büro-PC:5000"), is("Büro-PC", 5000));
        for text in [
            "",
            "  ",
            ":1",
            "mac.local:",
            "mac.local:0",
            "mac.local:70000",
            "mac local",
            "http://mac.local",
            "192.168.1",
            "192.168.1.500",
            "[fe80::1",
            "[fe80::1]x",
            "[mac.local]:1",
            "a..b",
        ] {
            let e = parse_address(text, 1).expect_err(text);
            assert_eq!(e.kind, SyncFailureKind::BadAddress, "{text}");
        }
    }

    #[test]
    fn target_json() {
        let t: Target =
            serde_json::from_value(serde_json::json!({"kind": "found", "deviceId": "a"})).unwrap();
        assert_eq!(
            t,
            Target::Found {
                device_id: "a".into()
            }
        );
    }
}
