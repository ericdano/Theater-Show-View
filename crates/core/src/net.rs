//! IPv4 network ranges such as `10.98.1.0/24`, used to keep discovery on chosen networks.

use std::fmt;
use std::net::Ipv4Addr;
use std::str::FromStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Net {
    pub addr: Ipv4Addr,
    pub prefix: u8,
}

impl Net {
    fn mask(self) -> u32 {
        if self.prefix == 0 { 0 } else { u32::MAX << (32 - self.prefix as u32) }
    }
    pub fn contains(self, ip: Ipv4Addr) -> bool {
        u32::from(ip) & self.mask() == u32::from(self.addr) & self.mask()
    }
}

impl FromStr for Net {
    type Err = String;
    /// Accepts `10.98.1.0/24`, `10.98.1.0/255.255.255.0` or a single address.
    fn from_str(s: &str) -> Result<Self, String> {
        let s = s.trim();
        let (a, p) = s.split_once('/').unwrap_or((s, "32"));
        let addr: Ipv4Addr = a.trim().parse().map_err(|_| format!("“{s}” is not an IPv4 network"))?;
        let prefix = match p.trim().parse::<u8>() {
            Ok(p) if p <= 32 => p,
            _ => {
                let m: Ipv4Addr = p.trim().parse().map_err(|_| format!("bad prefix in “{s}”"))?;
                u32::from(m).leading_ones() as u8
            }
        };
        Ok(Net { addr, prefix })
    }
}

impl fmt::Display for Net {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}/{}", self.addr, self.prefix)
    }
}

/// Parse a list, reporting the first bad entry.
pub fn parse_list<S: AsRef<str>>(items: &[S]) -> Result<Vec<Net>, String> {
    items.iter().map(|s| s.as_ref()).filter(|s| !s.trim().is_empty()).map(str::parse).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_contains() {
        let n: Net = "10.98.1.0/24".parse().unwrap();
        assert!(n.contains("10.98.1.77".parse().unwrap()));
        assert!(!n.contains("10.98.10.5".parse().unwrap()));
        let m: Net = "10.98.0.0/255.255.0.0".parse().unwrap();
        assert_eq!(m.prefix, 16);
        let one: Net = "10.98.1.5".parse().unwrap();
        assert!(one.contains("10.98.1.5".parse().unwrap()) && !one.contains("10.98.1.6".parse().unwrap()));
        assert!("10.98.1/24".parse::<Net>().is_err());
    }
}
