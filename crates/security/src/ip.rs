use serde::Serialize;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Where an address points. Only `Public` is reachable without user approval.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum IpClass {
    Public,
    Loopback,
    Private,
    LinkLocal,
    /// Cloud instance-metadata endpoints (169.254.169.254, fd00:ec2::254, …).
    /// Never allowed, even when the user approves local hosts.
    Metadata,
    SharedAddressSpace,
    Unspecified,
    Multicast,
    Reserved,
}

impl IpClass {
    pub fn is_public(self) -> bool {
        self == IpClass::Public
    }
}

impl fmt::Display for IpClass {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            IpClass::Public => "a public address",
            IpClass::Loopback => "a loopback address",
            IpClass::Private => "a private-network address",
            IpClass::LinkLocal => "a link-local address",
            IpClass::Metadata => "a cloud metadata address",
            IpClass::SharedAddressSpace => "a carrier-grade NAT address",
            IpClass::Unspecified => "an unspecified address",
            IpClass::Multicast => "a multicast address",
            IpClass::Reserved => "a reserved address",
        })
    }
}

pub fn classify_ip(ip: IpAddr) -> IpClass {
    match ip {
        IpAddr::V4(v4) => classify_v4(v4),
        IpAddr::V6(v6) => classify_v6(v6),
    }
}

fn classify_v4(ip: Ipv4Addr) -> IpClass {
    let o = ip.octets();
    if o == [169, 254, 169, 254] || o == [169, 254, 170, 2] || o == [100, 100, 100, 200] {
        return IpClass::Metadata;
    }
    if ip.is_unspecified() || o[0] == 0 {
        return IpClass::Unspecified;
    }
    if ip.is_loopback() {
        return IpClass::Loopback;
    }
    if ip.is_private() {
        return IpClass::Private;
    }
    if ip.is_link_local() {
        return IpClass::LinkLocal;
    }
    if o[0] == 100 && (64..=127).contains(&o[1]) {
        return IpClass::SharedAddressSpace;
    }
    if ip.is_multicast() {
        return IpClass::Multicast;
    }
    let reserved = ip.is_broadcast()
        || ip.is_documentation()
        || o[0] >= 240
        || (o[0] == 192 && o[1] == 0 && o[2] == 0) // IETF protocol assignments
        || (o[0] == 198 && (o[1] == 18 || o[1] == 19)); // benchmarking
    if reserved {
        return IpClass::Reserved;
    }
    IpClass::Public
}

fn classify_v6(ip: Ipv6Addr) -> IpClass {
    // Judge IPv4-mapped / -compatible addresses by their IPv4 meaning,
    // otherwise ::ffff:127.0.0.1 would pass as "public".
    if let Some(v4) = ip.to_ipv4_mapped() {
        return classify_v4(v4);
    }
    let seg = ip.segments();
    let v4 = |hi: u16, lo: u16| Ipv4Addr::new((hi >> 8) as u8, hi as u8, (lo >> 8) as u8, lo as u8);
    if seg[0] == 0x64 && seg[1] == 0xff9b && seg[2..6] == [0, 0, 0, 0] {
        // NAT64 well-known prefix (64:ff9b::/96): embedded IPv4 in the low 32 bits.
        return classify_v4(v4(seg[6], seg[7]));
    }
    if seg[0] == 0x64 && seg[1] == 0xff9b && seg[2] == 1 {
        // Local-use NAT64 (64:ff9b:1::/48, RFC 8215): a translator inside one network, never a public destination.
        // Where in it the IPv4 address sits depends on how that network set it up, so it isn't read out.
        return IpClass::Private;
    }
    if seg[0] == 0x2002 {
        // 6to4 (2002::/16): the IPv4 address follows the prefix. Judged by it, so 2002:7f00:1:: is loopback.
        let embedded = classify_v4(v4(seg[1], seg[2]));
        if !embedded.is_public() {
            return embedded;
        }
    }
    if seg[0] == 0x2001 && seg[1] == 0 {
        // Teredo (2001::/32): the client's IPv4 address is the last 32 bits, inverted.
        let embedded = classify_v4(v4(!seg[6], !seg[7]));
        if !embedded.is_public() {
            return embedded;
        }
    }
    if seg == [0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x254] {
        return IpClass::Metadata;
    }
    if ip.is_unspecified() {
        return IpClass::Unspecified;
    }
    if ip.is_loopback() {
        return IpClass::Loopback;
    }
    if ip.is_multicast() {
        return IpClass::Multicast;
    }
    match seg[0] {
        s if s & 0xfe00 == 0xfc00 => IpClass::Private,         // fc00::/7 unique local
        s if s & 0xffc0 == 0xfe80 => IpClass::LinkLocal,       // fe80::/10
        s if s & 0xffc0 == 0xfec0 => IpClass::Private,         // deprecated site-local
        0x2001 if seg[1] == 0x0db8 => IpClass::Reserved,       // documentation
        0x0100 if seg[1..4] == [0, 0, 0] => IpClass::Reserved, // discard
        0 => IpClass::Reserved,                                // remaining ::/16, incl. deprecated IPv4-compatible
        _ => IpClass::Public,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(s: &str) -> IpClass {
        classify_ip(s.parse().unwrap())
    }

    #[test]
    fn v4_classes() {
        assert_eq!(c("8.8.8.8"), IpClass::Public);
        assert_eq!(c("127.0.0.1"), IpClass::Loopback);
        assert_eq!(c("127.255.0.9"), IpClass::Loopback);
        assert_eq!(c("10.1.2.3"), IpClass::Private);
        assert_eq!(c("172.16.0.1"), IpClass::Private);
        assert_eq!(c("192.168.1.1"), IpClass::Private);
        assert_eq!(c("169.254.169.254"), IpClass::Metadata);
        assert_eq!(c("169.254.1.1"), IpClass::LinkLocal);
        assert_eq!(c("100.64.0.1"), IpClass::SharedAddressSpace);
        assert_eq!(c("0.0.0.0"), IpClass::Unspecified);
        assert_eq!(c("0.1.2.3"), IpClass::Unspecified);
        assert_eq!(c("224.0.0.1"), IpClass::Multicast);
        assert_eq!(c("255.255.255.255"), IpClass::Reserved);
        assert_eq!(c("192.0.2.1"), IpClass::Reserved);
    }

    #[test]
    fn v6_classes() {
        assert_eq!(c("2606:4700::1111"), IpClass::Public);
        assert_eq!(c("::1"), IpClass::Loopback);
        assert_eq!(c("::"), IpClass::Unspecified);
        assert_eq!(c("fd12::1"), IpClass::Private);
        assert_eq!(c("fe80::1"), IpClass::LinkLocal);
        assert_eq!(c("::ffff:127.0.0.1"), IpClass::Loopback);
        assert_eq!(c("::ffff:169.254.169.254"), IpClass::Metadata);
        assert_eq!(c("::ffff:8.8.8.8"), IpClass::Public);
        assert_eq!(c("64:ff9b::a00:1"), IpClass::Private);
        assert_eq!(c("fd00:ec2::254"), IpClass::Metadata);
        assert_eq!(c("2001:db8::1"), IpClass::Reserved);
        assert_eq!(c("::127.0.0.1"), IpClass::Reserved);
    }

    #[test]
    fn v6_addresses_that_carry_an_ipv4_one() {
        // 6to4: judged by the IPv4 address inside.
        assert_eq!(c("2002:7f00:1::"), IpClass::Loopback, "6to4 of 127.0.0.1");
        assert_eq!(c("2002:c0a8:101::1"), IpClass::Private, "6to4 of 192.168.1.1");
        assert_eq!(c("2002:a9fe:a9fe::"), IpClass::Metadata, "6to4 of 169.254.169.254");
        assert_eq!(c("2002:808:808::1"), IpClass::Public, "6to4 of 8.8.8.8");
        // Teredo: the client address is stored inverted (127.0.0.1 -> 80ff:fffe).
        assert_eq!(c("2001:0:4136:e378:8000:63bf:80ff:fffe"), IpClass::Loopback);
        assert_eq!(c("2001:0:4136:e378:8000:63bf:3f57:fefe"), IpClass::Private, "Teredo of 192.168.1.1");
        assert_eq!(c("2001:0:4136:e378:8000:63bf:f7f7:f7f7"), IpClass::Public, "Teredo of 8.8.8.8");
        // Local-use NAT64 never leaves the network.
        assert_eq!(c("64:ff9b:1::a00:1"), IpClass::Private);
        assert_eq!(c("64:ff9b:1:ffff::808:808"), IpClass::Private);
        // The well-known NAT64 prefix still reads the address out, and only from 64:ff9b::/96.
        assert_eq!(c("64:ff9b::808:808"), IpClass::Public);
        assert_eq!(c("64:ff9b::7f00:1"), IpClass::Loopback);
        // Lookalikes that aren't these ranges.
        assert_eq!(c("2001:db8::7f00:1"), IpClass::Reserved, "documentation, not Teredo");
        assert_eq!(c("2001:4860::8888"), IpClass::Public);
    }
}
