//! Adressen dieses Geräts für den Fall, dass das andere es nicht von selbst findet: Der Nutzer tippt
//! sie dort ein, also soll die erste stimmen.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use if_addrs::{IfAddr, IfOperStatus};

/// Eine Netzkarte mit einer IPv4-Adresse.
#[derive(Debug, Clone)]
struct Card {
    /// Linux und macOS: `eth0`; Windows: der Name aus den Netzwerkeinstellungen.
    name: String,
    ip: Ipv4Addr,
    netmask: Ipv4Addr,
    /// Verbindung zu genau einer Gegenstelle, wie bei den meisten Tunneln.
    point_to_point: bool,
}

/// Private IPv4-Adressen, die wahrscheinlichste zuerst; `found` sind die Adressen der Geräte, die
/// sich im Netz melden.
pub fn own_addresses<'a>(found: impl Iterator<Item = &'a SocketAddr>) -> Vec<String> {
    let cards = if_addrs::get_if_addrs().unwrap_or_default();
    let cards = cards.into_iter().filter_map(|c| {
        let resting = matches!(
            c.oper_status,
            IfOperStatus::Down | IfOperStatus::NotPresent | IfOperStatus::LowerLayerDown
        );
        match c.addr {
            IfAddr::V4(v4) if !resting => Some(Card {
                name: c.name,
                ip: v4.ip,
                netmask: v4.netmask,
                point_to_point: c.is_p2p,
            }),
            _ => None,
        }
    });
    let found: Vec<Ipv4Addr> = found
        .filter_map(|a| match a.ip() {
            IpAddr::V4(ip) => Some(ip),
            IpAddr::V6(_) => None,
        })
        .collect();
    best_first(cards.collect(), &found)
        .iter()
        .map(Ipv4Addr::to_string)
        .collect()
}

/// Netzkarten, deren Netz nur auf diesem Rechner besteht (Docker, WSL, virtuelle Maschinen): Von
/// außen führt kein Weg dorthin.
fn internal(name: &str) -> bool {
    const PREFIXES: [&str; 16] = [
        "docker",
        "br-",
        "virbr",
        "vmnet",
        "vboxnet",
        "podman",
        "lxc",
        "lxdbr",
        "cni",
        "flannel",
        "cali",
        // macOS: virtuelle Maschinen und Internetfreigabe.
        "bridge1",
        // Windows. Eine andere „vEthernet“ kann die echte Karte sein (externer Hyper-V-Switch).
        "vethernet (wsl",
        "vethernet (default switch",
        "vethernet (docker",
        "vmware network adapter",
    ];
    PREFIXES.iter().any(|p| name.starts_with(p))
        || name.contains("virtualbox")
        || (name.starts_with("veth") && !name.starts_with("vethernet"))
}

/// Tunnel (VPN): Das andere Gerät im selben WLAN erreicht diese Adresse meistens nicht.
fn tunnel(card: &Card, name: &str) -> bool {
    const PREFIXES: [&str; 8] = ["tun", "tap", "utun", "wg", "ppp", "ipsec", "zt", "gpd"];
    const PARTS: [&str; 7] = [
        "vpn",
        "wireguard",
        "tailscale",
        "zerotier",
        "nordlynx",
        "wintun",
        "tunnel",
    ];
    card.point_to_point
        || PREFIXES.iter().any(|p| name.starts_with(p))
        || PARTS.iter().any(|p| name.contains(p))
}

/// Reihenfolge: Karten im Netz eines gefundenen Geräts, dann nach dem üblichen Adressbereich eines
/// Heimnetzes, Tunnel zuletzt; sonst wie vom System genannt. Jede Adresse einmal.
fn best_first(cards: Vec<Card>, found: &[Ipv4Addr]) -> Vec<Ipv4Addr> {
    let near = |c: &Card| {
        let net = |ip: Ipv4Addr| u32::from(ip) & u32::from(c.netmask);
        found.iter().any(|ip| *ip != c.ip && net(*ip) == net(c.ip))
    };
    let mut ranked: Vec<_> = cards
        .into_iter()
        .filter_map(|c| {
            let name = c.name.to_lowercase();
            if !c.ip.is_private() || internal(&name) {
                return None;
            }
            let range = match c.ip.octets()[0] {
                192 => 0,
                10 => 1,
                _ => 2,
            };
            Some(((tunnel(&c, &name), !near(&c), range), c.ip))
        })
        .collect();
    ranked.sort_by_key(|(rank, _)| *rank);
    let mut own = Vec::new();
    for (_, ip) in ranked {
        if !own.contains(&ip) {
            own.push(ip);
        }
    }
    own
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(name: &str, ip: &str) -> Card {
        Card {
            name: name.into(),
            ip: ip.parse().unwrap(),
            netmask: Ipv4Addr::new(255, 255, 255, 0),
            point_to_point: false,
        }
    }

    fn order(cards: &[(&str, &str)], found: &[&str]) -> Vec<String> {
        let cards = cards.iter().map(|(name, ip)| card(name, ip)).collect();
        let found: Vec<Ipv4Addr> = found.iter().map(|ip| ip.parse().unwrap()).collect();
        let own = best_first(cards, &found);
        own.iter().map(Ipv4Addr::to_string).collect()
    }

    #[test]
    fn home_network_before_the_vpn() {
        let cards = [("utun4", "10.8.0.2"), ("en0", "192.168.178.21")];
        assert_eq!(order(&cards, &[]), ["192.168.178.21", "10.8.0.2"]);
        // Auch wenn das Heimnetz ungewöhnlich ist und der Tunnel nach einem aussieht.
        let cards = [
            ("ProtonVPN", "192.168.1.9"),
            ("WLAN", "172.20.10.3"),
            ("WLAN", "172.20.10.3"),
        ];
        assert_eq!(order(&cards, &[]), ["172.20.10.3", "192.168.1.9"]);
        let mut ptp = card("Verbindung", "192.168.9.9");
        ptp.point_to_point = true;
        let own = best_first(vec![ptp, card("Ethernet", "10.0.0.4")], &[]);
        assert_eq!(own[0], Ipv4Addr::new(10, 0, 0, 4));
    }

    #[test]
    fn bridges_of_this_machine_are_left_out() {
        let windows = [
            ("vEthernet (WSL (Hyper-V firewall))", "172.28.112.1"),
            ("vEthernet (Default Switch)", "172.17.96.1"),
            ("VirtualBox Host-Only Network", "192.168.56.1"),
            ("vEthernet (Extern)", "192.168.2.30"),
            ("Loopback Pseudo-Interface 1", "127.0.0.1"),
        ];
        assert_eq!(order(&windows, &[]), ["192.168.2.30"]);
        let linux = [
            ("docker0", "172.17.0.1"),
            ("br-3f2a9c", "172.18.0.1"),
            ("virbr0", "192.168.122.1"),
            ("br0", "10.1.2.3"),
        ];
        assert_eq!(order(&linux, &[]), ["10.1.2.3"]);
        assert!(order(&linux[..3], &[]).is_empty());
    }

    #[test]
    fn two_cards_the_one_with_the_found_device_wins() {
        let cards = [("eth0", "192.168.1.5"), ("wlan0", "10.20.30.40")];
        assert_eq!(order(&cards, &[]), ["192.168.1.5", "10.20.30.40"]);
        assert_eq!(
            order(&cards, &["10.20.30.7"]),
            ["10.20.30.40", "192.168.1.5"]
        );
        // Die eigene Adresse als „gefunden“ sagt nichts.
        assert_eq!(
            order(&cards, &["10.20.30.40"]),
            ["192.168.1.5", "10.20.30.40"]
        );
    }

    #[test]
    fn only_private_addresses() {
        let cards = [
            ("lo", "127.0.0.1"),
            ("eth0", "203.0.113.7"),
            ("eth1", "169.254.1.1"),
            ("eth2", "192.168.1.5"),
        ];
        assert_eq!(order(&cards, &[]), ["192.168.1.5"]);
    }
}
