//! Friend codes. The code is the address: no server looks anything up.
//!
//! 15 characters of Crockford's base 32 (no I, L, O or U, and those typed are
//! read as what they look like), in groups of five:
//!
//! * 2 bits, which game the code is of (Miniwind's say 3);
//! * the host's IPv4 address (32 bits) and port (16);
//! * a random invitation of 20 bits, the key: without it nobody is let in
//!   from the Internet. 0 is a reply code, which lets nobody in anywhere;
//! * a check character, which finds any one wrong character and any two
//!   neighbours swapped.

use std::net::{IpAddr, Ipv4Addr, SocketAddrV4};

const LETTERS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const FIO: u128 = 0;
const LENGTH: usize = 15;
/// The port a host opens, and an address typed without one means.
pub const PORT: u16 = 39750;

/// What a friend types to reach a host.
#[derive(Clone, Debug, PartialEq)]
pub enum Way {
    Code { at: SocketAddrV4, invitation: u32 },
    Address { host: String, port: u16 },
}

/// The sum of each value times its place (2, 3, 4...) in GF(32); the check
/// character's own place counts as 1.
fn check(values: &[u8]) -> u8 {
    values.iter().zip(2u8..).fold(0, |sum, (&v, place)| {
        let (mut a, mut out) = (v, 0);
        for bit in 0..5 {
            if place >> bit & 1 == 1 {
                out ^= a;
            }
            a = if a & 16 != 0 { a << 1 ^ 0x25 } else { a << 1 };
        }
        sum ^ out
    })
}

pub fn encode(at: SocketAddrV4, invitation: u32) -> String {
    let bits = FIO << 68
        | (u32::from(*at.ip()) as u128) << 36
        | (at.port() as u128) << 20
        | (invitation & 0xF_FFFF) as u128;
    let mut values: Vec<u8> = (0..14)
        .map(|i| (bits >> (5 * (13 - i)) & 31) as u8)
        .collect();
    values.push(check(&values));
    let text: Vec<u8> = values.iter().map(|&v| LETTERS[v as usize]).collect();
    let groups: Vec<_> = text.chunks(5).map(String::from_utf8_lossy).collect();
    groups.join("-")
}

/// The letters and digits of a code, as they are meant.
fn plain(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '-' | '_'))
        .map(|c| match c.to_ascii_uppercase() {
            'I' | 'L' => '1',
            'O' => '0',
            'U' => 'V',
            c => c,
        })
        .collect()
}

/// The address and the invitation in a code; or what is wrong with it.
pub fn decode(text: &str) -> Result<(SocketAddrV4, u32), String> {
    let text = plain(text);
    if text.is_empty() {
        return Err("Type a friend code first.".into());
    }
    let mut values = Vec::new();
    for c in text.chars() {
        match LETTERS.iter().position(|&l| l as char == c) {
            Some(v) => values.push(v as u8),
            None => return Err(format!("'{c}' is not part of a friend code.")),
        }
    }
    if values.len() != LENGTH {
        return Err(format!(
            "A friend code has {LENGTH} letters and digits; this one has {}.",
            values.len()
        ));
    }
    if check(&values[..14]) != values[14] {
        return Err("That code has a typo in it: check it letter by letter.".into());
    }
    let bits = values[..14].iter().fold(0u128, |b, &v| b << 5 | v as u128);
    if bits >> 68 != FIO {
        return Err("That code is of another game, not of Fio.".into());
    }
    let at = SocketAddrV4::new(Ipv4Addr::from((bits >> 36) as u32), (bits >> 20) as u16);
    if at.port() == 0 {
        return Err("That code has no port in it.".into());
    }
    Ok((at, bits as u32 & 0xF_FFFF))
}

/// A friend code, or an address with or without a port.
pub fn read(text: &str) -> Result<Way, String> {
    let text = text.trim();
    if !text.contains(['.', ':']) && !text.eq_ignore_ascii_case("localhost") {
        return decode(text).map(|(at, invitation)| Way::Code { at, invitation });
    }
    let (host, port) = match text.split_once(':') {
        None => (text, PORT),
        Some((host, port)) => match port.parse() {
            Ok(port) if port != 0 => (host, port),
            _ => return Err(format!("'{port}' is no port: it is a number up to 65535.")),
        },
    };
    let fits = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_');
    if host.is_empty() || !host.chars().all(fits) {
        return Err(format!("'{text}' is neither a friend code nor an address."));
    }
    Ok(Way::Address {
        host: host.into(),
        port,
    })
}

/// Of one's own network, or this machine: let in without a code.
pub fn at_home(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_private() || ip.is_loopback() || ip.is_link_local(),
        IpAddr::V6(ip) => {
            ip.to_ipv4_mapped().is_some_and(|ip| at_home(ip.into())) || ip.is_loopback()
        }
    }
}

/// Random bytes nobody can foresee.
pub(crate) fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).expect("the system has random numbers");
    bytes
}

/// A new invitation, never 0.
pub fn invitation() -> u32 {
    loop {
        let n = u32::from_le_bytes(random()) & 0xF_FFFF;
        if n != 0 {
            return n;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> SocketAddrV4 {
        text.parse().unwrap()
    }

    #[test]
    fn a_code_is_read_as_it_was_made() {
        for (a, i) in [
            ("203.0.113.48:39750", 1),
            ("255.255.255.255:65535", 0xF_FFFF),
            ("1.2.3.4:1", 77),
        ] {
            let code = encode(at(a), i);
            assert_eq!(code.len(), 17);
            assert_eq!(decode(&code), Ok((at(a), i)));
            let sloppy = code
                .to_lowercase()
                .replace('-', " ")
                .replace('0', "o")
                .replace('1', "l");
            assert_eq!(
                read(&format!(" {sloppy} ")),
                Ok(Way::Code {
                    at: at(a),
                    invitation: i
                })
            );
        }
    }

    #[test]
    fn a_typo_is_found() {
        let code: Vec<u8> = encode(at("203.0.113.48:39750"), 54321)
            .replace('-', "")
            .into();
        for i in 0..LENGTH {
            for &l in LETTERS {
                let mut wrong = code.clone();
                wrong[i] = l;
                assert_eq!(
                    decode(std::str::from_utf8(&wrong).unwrap()).is_ok(),
                    l == code[i]
                );
            }
            if i > 0 && code[i] != code[i - 1] {
                let mut wrong = code.clone();
                wrong.swap(i, i - 1);
                assert!(decode(std::str::from_utf8(&wrong).unwrap()).is_err());
            }
        }
    }

    #[test]
    fn what_is_no_code_is_told_why() {
        // (Made by Miniwind for 203.0.113.48:39745.)
        let theirs = MINIWINDS;
        for (text, says) in [
            ("", "first"),
            ("ABC", "has 3"),
            ("7K2QD!M4XA90RT3V", "'!'"),
            (theirs, "another game"),
        ] {
            let e = read(text).unwrap_err();
            assert!(e.contains(says), "{text}: {e}");
        }
        for text in ["1.2.3.4:0", "1.2.3.4:x", "a b.c", ":39750", "http://a.b"] {
            assert!(read(text).is_err(), "{text}");
        }
    }

    const MINIWINDS: &str = "YB01R-K16T1-1N1HP";

    #[test]
    fn an_address_may_have_a_port() {
        let way = |host: &str, port| {
            Ok(Way::Address {
                host: host.into(),
                port,
            })
        };
        assert_eq!(read("192.168.1.20"), way("192.168.1.20", PORT));
        assert_eq!(
            read("games.example.org:4000"),
            way("games.example.org", 4000)
        );
        assert_eq!(read("localhost"), way("localhost", PORT));
    }

    #[test]
    fn home_is_the_private_networks() {
        for (ip, home) in [
            ("192.168.0.9", true),
            ("10.1.1.1", true),
            ("172.16.0.1", true),
            ("127.0.0.1", true),
            ("169.254.1.1", true),
            ("172.32.0.1", false),
            ("8.8.8.8", false),
        ] {
            assert_eq!(at_home(ip.parse().unwrap()), home, "{ip}");
        }
    }
}
