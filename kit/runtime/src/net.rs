// SPDX-License-Identifier: MIT
//! Networks of addresses, as settings name them (`trusted_proxies = ["10.0.0.0/8", "fd00::/8"]`): read, and asked
//! whether an address lies in one.

use std::{
    fmt,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    str::FromStr,
};

/// A network of IPv4 or IPv6 addresses: an address and how many of its first bits all of the network share (CIDR,
/// RFC 4632 and RFC 4291, 2.3).
///
/// ```
/// use kernoid_runtime::net::IpNet;
///
/// let net: IpNet = "10.1.0.0/16".parse()?;
/// assert!(net.contains("10.1.2.3".parse()?) && !net.contains("10.2.0.1".parse()?));
/// // How a socket for both families shows a client over IPv4.
/// assert!(net.contains("::ffff:10.1.2.3".parse()?));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// It is written as it was read: `10.1.2.3/16` names the network `10.1.0.0/16` and stays `10.1.2.3/16`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct IpNet {
    address: IpAddr,
    prefix: u8,
}

/// What is no network: not an address and a prefix, or a prefix longer than the address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IpNetError;

impl fmt::Display for IpNetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("not a network, as 10.0.0.0/8 or fd00::/8 is one")
    }
}

impl std::error::Error for IpNetError {}

/// Whether two addresses share their first `prefix` bits, at most 128. An IPv4 address stands in the highest ones.
fn shared(a: u128, b: u128, prefix: u8) -> bool {
    (a ^ b).leading_zeros() >= u32::from(prefix)
}

fn v4_bits(address: Ipv4Addr) -> u128 {
    u128::from(address.to_bits()) << 96
}

impl IpNet {
    /// The network of the first `prefix` bits of `address`; fails if it has not as many.
    pub fn new(address: IpAddr, prefix: u8) -> Result<Self, IpNetError> {
        let bits = if address.is_ipv4() { 32 } else { 128 };
        if prefix <= bits { Ok(Self { address, prefix }) } else { Err(IpNetError) }
    }

    /// The address the network was named with.
    pub fn address(&self) -> IpAddr {
        self.address
    }

    /// How many bits its addresses share.
    pub fn prefix(&self) -> u8 {
        self.prefix
    }

    /// Whether `address` lies in the network. An IPv4 address is the same whether it comes as one or in IPv6
    /// (`::ffff:10.1.2.3`, RFC 4291, 2.5.5.2) – in the address and in the network, which is one of IPv4 from
    /// `::ffff:0:0/96` on.
    pub fn contains(&self, address: IpAddr) -> bool {
        match (self.address, address) {
            (IpAddr::V4(net), IpAddr::V4(address)) => shared(v4_bits(net), v4_bits(address), self.prefix),
            (IpAddr::V6(net), IpAddr::V6(address)) => shared(net.to_bits(), address.to_bits(), self.prefix),
            (IpAddr::V4(_), IpAddr::V6(address)) => {
                address.to_ipv4_mapped().is_some_and(|address| self.contains(address.into()))
            }
            (IpAddr::V6(net), IpAddr::V4(address)) => {
                // `::/0` is every address of IPv6, and says nothing about IPv4.
                self.prefix >= 96 && shared(net.to_bits(), Ipv6Addr::to_bits(address.to_ipv6_mapped()), self.prefix)
            }
        }
    }
}

/// The network of one address.
impl From<IpAddr> for IpNet {
    fn from(address: IpAddr) -> Self {
        Self { address, prefix: if address.is_ipv4() { 32 } else { 128 } }
    }
}

impl FromStr for IpNet {
    type Err = IpNetError;

    fn from_str(text: &str) -> Result<Self, IpNetError> {
        let (address, prefix) = text.split_once('/').ok_or(IpNetError)?;
        // `parse` would take `+8`.
        if !prefix.bytes().all(|b| b.is_ascii_digit()) {
            return Err(IpNetError);
        }
        Self::new(address.parse().map_err(|_| IpNetError)?, prefix.parse().map_err(|_| IpNetError)?)
    }
}

impl fmt::Display for IpNet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.address, self.prefix)
    }
}

impl fmt::Debug for IpNet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl serde::Serialize for IpNet {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> serde::Deserialize<'de> for IpNet {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Text;
        impl serde::de::Visitor<'_> for Text {
            type Value = IpNet;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a network, as 10.0.0.0/8 or fd00::/8 is one")
            }

            fn visit_str<E: serde::de::Error>(self, text: &str) -> Result<IpNet, E> {
                text.parse().map_err(|_| E::invalid_value(serde::de::Unexpected::Str(text), &self))
            }
        }
        deserializer.deserialize_str(Text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn net(text: &str) -> IpNet {
        text.parse().unwrap_or_else(|_| panic!("{text}"))
    }

    fn within(network: &str, address: &str) -> bool {
        net(network).contains(address.parse().unwrap())
    }

    #[test]
    fn addresses_in_and_out() {
        assert!(within("10.0.0.0/8", "10.255.255.255") && !within("10.0.0.0/8", "11.0.0.0"));
        assert!(within("192.0.2.128/25", "192.0.2.128") && !within("192.0.2.128/25", "192.0.2.127"));
        assert!(within("192.0.2.7/32", "192.0.2.7") && !within("192.0.2.7/32", "192.0.2.6"));
        assert!(within("0.0.0.0/0", "203.0.113.9") && within("0.0.0.0/0", "0.0.0.0"));
        assert!(within("fd00::/8", "fdff::1") && !within("fd00::/8", "fe00::1"));
        assert!(within("2001:db8::/33", "2001:db8:7fff::") && !within("2001:db8::/33", "2001:db8:8000::"));
        assert!(within("::1/128", "::1") && !within("::1/128", "::2"));
        assert!(within("::/0", "2001:db8::1"));
        // Bits after the prefix do not count.
        assert!(within("10.1.2.3/8", "10.9.9.9"));
    }

    #[test]
    fn ipv4_in_ipv6() {
        assert!(within("10.0.0.0/8", "::ffff:10.1.2.3") && !within("10.0.0.0/8", "::ffff:11.1.2.3"));
        assert!(within("::ffff:10.0.0.0/104", "10.1.2.3") && !within("::ffff:10.0.0.0/104", "11.1.2.3"));
        assert!(within("::ffff:10.0.0.0/104", "::ffff:10.1.2.3"));
        assert!(within("::ffff:0:0/96", "203.0.113.9"));
        // The family that is not named is not meant; what came in IPv6 is an address of IPv6, too.
        assert!(!within("::/0", "10.1.2.3") && !within("::/64", "10.1.2.3") && !within("0.0.0.0/0", "2001:db8::1"));
        assert!(within("::/0", "::ffff:10.1.2.3"));
        // The deprecated form without `ffff` is no IPv4 address, and neither is a translated one (RFC 6052).
        assert!(!within("10.0.0.0/8", "::10.1.2.3") && !within("10.0.0.0/8", "64:ff9b::10.1.2.3"));
    }

    #[test]
    fn read_and_written() {
        for text in ["10.0.0.0/8", "10.1.2.3/8", "0.0.0.0/0", "255.255.255.255/32", "::/0", "fd00::/8", "::1/128"] {
            assert_eq!(net(text).to_string(), text);
            assert_eq!(as_a_setting(text), net(text));
        }
        assert_eq!(net("FD00:0:0::/8").to_string(), "fd00::/8");
        assert_eq!(net("10.0.0.0/08"), net("10.0.0.0/8"));
        for text in [
            "",
            "/",
            "/8",
            "10.0.0.0",
            "10.0.0.0/",
            "10.0.0.0/33",
            "::/129",
            "10.0.0.0/256",
            "10.0.0/8",
            "10.0.0.0/+8",
            "10.0.0.0/-1",
            " 10.0.0.0/8",
            "10.0.0.0/8 ",
            "10.0.0.0/8/8",
            "010.0.0.0/8",
            "fd00::/x",
            "proxy/8",
            "[fd00::]/8",
            "fe80::1%en0/64",
        ] {
            assert_eq!(text.parse::<IpNet>(), Err(IpNetError), "{text:?}");
        }
        assert_eq!(IpNet::from("10.1.2.3".parse::<IpAddr>().unwrap()), net("10.1.2.3/32"));
        assert_eq!(IpNet::from("::1".parse::<IpAddr>().unwrap()), net("::1/128"));
        assert!(IpNet::new("10.0.0.0".parse().unwrap(), 33).is_err());
        assert_eq!((net("10.1.2.3/8").address(), net("10.1.2.3/8").prefix()), ("10.1.2.3".parse().unwrap(), 8));
    }

    fn as_a_setting(text: &str) -> IpNet {
        use serde::{Deserialize as _, de::IntoDeserializer as _};
        let read: serde::de::value::StrDeserializer<'_, serde::de::value::Error> = text.into_deserializer();
        IpNet::deserialize(read).unwrap()
    }
}
