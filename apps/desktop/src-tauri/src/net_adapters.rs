//! Cross-platform network adapter enumeration for desktop Settings → Torrents.
//!
//! Returns the exact interface alias/name expected by `BindDevice::new_from_name`:
//! - Windows: `InterfaceAlias` / `FriendlyName` (e.g., `wgpia0`, `Ethernet`, `Wi-Fi`)
//! - macOS: BSD interface name (e.g., `utun4`, `en0`)
//! - Linux: kernel interface name (e.g., `wg0`, `tun0`, `eth0`)

use network_interface::{NetworkInterface, NetworkInterfaceConfig};
use std::collections::BTreeMap;
use std::net::IpAddr;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkAdapter {
    /// Exact interface alias/name expected by `BindDevice::new_from_name`.
    pub name: String,
    /// Active non-loopback, non-link-local IPv4/IPv6 addresses (IPv4 first).
    pub ips: Vec<String>,
    /// Heuristic match on common VPN interface names/prefixes.
    pub is_likely_vpn: bool,
}

const VPN_PREFIXES: &[&str] =
    &["wg", "tun", "tap", "utun", "pia", "mullvad", "proton", "nord", "wireguard", "openvpn", "surfshark", "tailscale", "vpn"];

const VPN_SUBSTRINGS: &[&str] = &["wireguard", "openvpn", "mullvad", "proton", "nord", "surfshark", "tailscale", "vpn", "wgpia"];

const VPN_TOKENS: &[&str] = &["wg", "tun", "tap", "utun", "pia", "vpn"];

const VIRTUAL_SWITCH_PREFIXES: &[&str] = &[
    "vethernet",
    "docker",
    "br-",
    "veth",
    "virbr",
    "podman",
    "cni",
    "flannel",
    "calico",
    "kube-",
    "vmnet",
    "vboxnet",
    "awdl",
    "llw",
    "anpi",
    "bridge",
];

pub fn is_likely_vpn(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return false;
    }
    if VPN_PREFIXES.iter().any(|p| lower.starts_with(p)) {
        return true;
    }
    if VPN_SUBSTRINGS.iter().any(|s| lower.contains(s)) {
        return true;
    }
    lower.split(|c: char| !c.is_ascii_alphanumeric()).any(|tok| VPN_TOKENS.contains(&tok))
}

fn is_loopback_name(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    matches!(lower.as_str(), "lo" | "lo0") || lower.starts_with("loopback")
}

fn is_noisy_virtual_switch(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    VIRTUAL_SWITCH_PREFIXES.iter().any(|p| lower.starts_with(p))
        || lower.contains("virtualbox host-only")
        || lower.contains("vmware network adapter")
}

fn is_link_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_link_local(),
        IpAddr::V6(v6) => v6.is_unicast_link_local(),
    }
}

fn is_active_unicast_ip(ip: IpAddr) -> bool {
    !ip.is_loopback() && !ip.is_unspecified() && !is_link_local(ip)
}

/// Enumerate active local network adapters suitable for torrent VPN pinning, sorted with
/// likely VPN interfaces first (alphabetically), then active physical adapters (alphabetically).
pub fn list_adapters() -> Result<Vec<NetworkAdapter>, String> {
    let raw = NetworkInterface::show().map_err(|e| format!("could not list network adapters: {e}"))?;
    Ok(collect_adapters(raw))
}

fn collect_adapters(interfaces: Vec<NetworkInterface>) -> Vec<NetworkAdapter> {
    let mut grouped: BTreeMap<String, Vec<IpAddr>> = BTreeMap::new();
    for nic in interfaces {
        let name = nic.name.trim();
        if name.is_empty() || nic.internal || is_loopback_name(name) {
            continue;
        }
        let active_ips: Vec<IpAddr> = nic.addr.into_iter().map(|a| a.ip()).filter(|&ip| is_active_unicast_ip(ip)).collect();
        if active_ips.is_empty() {
            continue;
        }
        let entry = grouped.entry(name.to_owned()).or_default();
        for ip in active_ips {
            if !entry.contains(&ip) {
                entry.push(ip);
            }
        }
    }

    let mut adapters: Vec<NetworkAdapter> = grouped
        .into_iter()
        .filter_map(|(name, mut ips)| {
            let vpn = is_likely_vpn(&name);
            if !vpn && is_noisy_virtual_switch(&name) {
                return None;
            }
            // Put IPv4 addresses first so `ips[0]` is the clearest primary display IP.
            ips.sort_by_key(|ip| match ip {
                IpAddr::V4(_) => 0u8,
                IpAddr::V6(_) => 1u8,
            });
            Some(NetworkAdapter { name, ips: ips.into_iter().map(|ip| ip.to_string()).collect(), is_likely_vpn: vpn })
        })
        .collect();

    adapters.sort_by(|a, b| {
        b.is_likely_vpn
            .cmp(&a.is_likely_vpn)
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });
    adapters
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};

    fn nic_v4(name: &str, ip: Ipv4Addr, index: u32, internal: bool) -> NetworkInterface {
        NetworkInterface::new_afinet(name, ip, None, None, index, internal)
    }

    fn nic_v6(name: &str, ip: Ipv6Addr, index: u32, internal: bool) -> NetworkInterface {
        NetworkInterface::new_afinet6(name, ip, None, None, index, internal)
    }

    #[test]
    fn detects_common_vpn_names_without_false_positives() {
        for vpn in [
            "wgpia0",
            "wg0",
            "tun0",
            "tap0",
            "utun4",
            "Mullvad",
            "ProtonVPN",
            "NordLynx",
            "Tailscale",
            "Surfshark WireGuard",
            "OpenVPN Wintun",
            "Company VPN",
            "Local Area Connection (TAP-Windows)",
        ] {
            assert!(is_likely_vpn(vpn), "expected VPN heuristic match for {vpn}");
        }
        for physical in ["Ethernet", "Wi-Fi", "en0", "eth0", "wlan0", "vEthernet (WSL)"] {
            assert!(!is_likely_vpn(physical), "unexpected VPN match for {physical}");
        }
    }

    #[test]
    fn filters_loopback_link_local_and_virtual_switches_and_sorts_vpn_first() {
        let list = collect_adapters(vec![
            nic_v4("lo", Ipv4Addr::LOCALHOST, 1, true),
            nic_v4("Loopback Pseudo-Interface 1", Ipv4Addr::LOCALHOST, 1, false),
            nic_v6("utun0", "fe80::1".parse().unwrap(), 2, false),
            nic_v4("vEthernet (WSL (Hyper-V firewall))", Ipv4Addr::new(172, 24, 0, 1), 3, false),
            nic_v4("docker0", Ipv4Addr::new(172, 17, 0, 1), 4, false),
            nic_v4("br-a1b2c3d4", Ipv4Addr::new(172, 18, 0, 1), 5, false),
            nic_v4("Wi-Fi", Ipv4Addr::new(192, 168, 1, 42), 6, false),
            nic_v4("Ethernet", Ipv4Addr::new(192, 168, 1, 10), 7, false),
            nic_v6("wgpia0", "fd00::10".parse().unwrap(), 8, false),
            nic_v4("wgpia0", Ipv4Addr::new(10, 126, 4, 145), 8, false),
            nic_v4("Mullvad", Ipv4Addr::new(10, 64, 0, 2), 9, false),
            nic_v4("Unplugged", Ipv4Addr::new(169, 254, 12, 34), 10, false),
        ]);

        let names: Vec<&str> = list.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, vec!["Mullvad", "wgpia0", "Ethernet", "Wi-Fi"]);
        assert!(list[0].is_likely_vpn);
        assert!(list[1].is_likely_vpn);
        assert_eq!(list[1].ips, vec!["10.126.4.145", "fd00::10"], "IPv4 should sort before IPv6");
        assert!(!list[2].is_likely_vpn);
        assert!(!list[3].is_likely_vpn);
    }
}
