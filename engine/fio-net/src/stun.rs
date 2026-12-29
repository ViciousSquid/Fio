//! The address by which the Internet sees a socket (STUN, RFC 5389).

use std::net::{Ipv4Addr, SocketAddrV4};

const COOKIE: u32 = 0x2112_A442;
pub type Asked = [u8; 12];
/// Whom to ask: a public server that says nothing but the address it was
/// asked from (wiki, Networking).
pub const SERVER: &str = "stun.l.google.com:19302";

static ASKED: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Ask `server` from now on, and not [`SERVER`]: a test asks nobody on the
/// Internet.
pub fn ask(server: &str) {
    *ASKED.lock().unwrap_or_else(|e| e.into_inner()) = Some(server.to_string());
}

/// Whom this program asks.
pub fn server() -> String {
    let asked = ASKED.lock().unwrap_or_else(|e| e.into_inner());
    asked.clone().unwrap_or_else(|| SERVER.to_string())
}

pub fn question(id: Asked) -> Vec<u8> {
    let mut out = vec![0, 1, 0, 0];
    out.extend(COOKIE.to_be_bytes());
    out.extend(id);
    out
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

/// Which question `data` answers, and with what address.
pub fn answer(data: &[u8]) -> Option<(Asked, SocketAddrV4)> {
    if u16_at(data, 0)? != 0x0101 || data.get(4..8)? != COOKIE.to_be_bytes() {
        return None;
    }
    let id: Asked = data.get(8..20)?.try_into().ok()?;
    let body = data.get(20..20 + u16_at(data, 2)? as usize)?;
    let (mut at, mut found) = (0, None);
    while let (Some(kind), Some(size)) = (u16_at(body, at), u16_at(body, at + 2)) {
        let value = body.get(at + 4..at + 4 + size as usize)?;
        if matches!(kind, 0x0020 | 0x0001) && value.len() >= 8 && value[1] == 1 {
            let port = u16_at(value, 2)?;
            let ip = u32::from_be_bytes(value[4..8].try_into().ok()?);
            if kind == 0x0020 {
                let port = port ^ (COOKIE >> 16) as u16;
                return Some((id, SocketAddrV4::new(Ipv4Addr::from(ip ^ COOKIE), port)));
            }
            found = Some((id, SocketAddrV4::new(Ipv4Addr::from(ip), port)));
        }
        at += 4 + (size as usize).next_multiple_of(4);
    }
    found
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// An answer as a server gives it.
    pub(crate) fn reply(id: Asked, at: SocketAddrV4, plain: bool) -> Vec<u8> {
        let (mut ip, mut port) = (u32::from(*at.ip()), at.port());
        if !plain {
            (ip, port) = (ip ^ COOKIE, port ^ (COOKIE >> 16) as u16);
        }
        // (Something else comes first, of five bytes and three to fill.)
        let mut body = vec![0x80, 0x22, 0, 5, b'h', b'e', b'l', b'l', b'o', 0, 0, 0];
        body.extend([0, if plain { 1 } else { 0x20 }, 0, 8, 0, 1]);
        body.extend(port.to_be_bytes());
        body.extend(ip.to_be_bytes());
        let mut out = vec![1, 1, 0, body.len() as u8];
        out.extend(COOKIE.to_be_bytes());
        out.extend(id);
        out.extend(body);
        out
    }

    #[test]
    fn an_answer_is_read_either_way_it_is_written() {
        let at: SocketAddrV4 = "203.0.113.48:39750".parse().unwrap();
        for plain in [false, true] {
            let data = reply([7; 12], at, plain);
            assert_eq!(answer(&data), Some(([7; 12], at)));
            for end in 0..data.len() {
                assert_eq!(answer(&data[..end]), None); // (and no panic)
            }
        }
        assert_eq!(answer(&question([7; 12])), None);
    }
}
