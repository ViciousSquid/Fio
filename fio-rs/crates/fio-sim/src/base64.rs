//! Base64, of blocks that may be large: a game's own code may have a save
//! keep 16 MB, and encoding that is done between two ticks. Pieces go to
//! all the cores; the text is the same whatever their number.

const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Threes of bytes in one piece of work, and the fewest pieces shared out.
const PIECE: usize = 1 << 16;
const PIECES_WORTH_IT: usize = 4;

/// Two letters for each 12 bits.
const PAIRS: [[u8; 2]; 4096] = {
    let mut t = [[0; 2]; 4096];
    let mut i = 0;
    while i < 4096 {
        t[i] = [LETTERS[i >> 6], LETTERS[i & 63]];
        i += 1;
    }
    t
};

const NONE: u8 = 0xff;
const VALUES: [u8; 256] = {
    let mut t = [NONE; 256];
    let mut i = 0;
    while i < 64 {
        t[LETTERS[i] as usize] = i as u8;
        i += 1;
    }
    t
};

fn encode_threes(bytes: &[u8], out: &mut [u8]) {
    for (c, o) in bytes.chunks_exact(3).zip(out.chunks_exact_mut(4)) {
        let n = (c[0] as usize) << 16 | (c[1] as usize) << 8 | c[2] as usize;
        o[..2].copy_from_slice(&PAIRS[n >> 12]);
        o[2..].copy_from_slice(&PAIRS[n & 4095]);
    }
}

pub(crate) fn encode(bytes: &[u8]) -> String {
    let mut out = vec![b'='; bytes.len().div_ceil(3) * 4];
    let (whole, rest) = bytes.split_at(bytes.len() / 3 * 3);
    let (body, tail) = out.split_at_mut(whole.len() / 3 * 4);
    let mut pieces: Vec<_> = whole.chunks(PIECE * 3).zip(body.chunks_mut(PIECE * 4)).collect();
    fio_par::for_each_mut(&mut pieces, PIECES_WORTH_IT, |_, (from, to)| encode_threes(from, to));
    if !rest.is_empty() {
        let last = [rest[0], rest.get(1).copied().unwrap_or(0), 0];
        let mut four = [0; 4];
        encode_threes(&last, &mut four);
        tail[..=rest.len()].copy_from_slice(&four[..=rest.len()]);
    }
    String::from_utf8(out).expect("letters")
}

fn decode_fours(text: &[u8], out: &mut [u8]) -> bool {
    let mut bad = 0;
    for (c, o) in text.chunks_exact(4).zip(out.chunks_exact_mut(3)) {
        let v = [VALUES[c[0] as usize], VALUES[c[1] as usize], VALUES[c[2] as usize], VALUES[c[3] as usize]];
        bad |= v[0] | v[1] | v[2] | v[3];
        let n = (v[0] as u32) << 18 | (v[1] as u32) << 12 | (v[2] as u32) << 6 | v[3] as u32;
        o.copy_from_slice(&[(n >> 16) as u8, (n >> 8) as u8, n as u8]);
    }
    bad < 64
}

/// What [`encode`] made, and nothing else: `None`.
pub(crate) fn decode(text: &str) -> Option<Vec<u8>> {
    let text = text.as_bytes();
    if text.len() % 4 != 0 {
        return None;
    }
    let pad = text.iter().rev().take(2).take_while(|b| **b == b'=').count();
    let whole = if pad == 0 { text.len() } else { text.len() - 4 };
    let mut out = vec![0; whole / 4 * 3];
    let mut pieces: Vec<_> =
        text[..whole].chunks(PIECE * 4).zip(out.chunks_mut(PIECE * 3)).map(|(from, to)| (from, to, false)).collect();
    fio_par::for_each_mut(&mut pieces, PIECES_WORTH_IT, |_, (from, to, good)| *good = decode_fours(from, to));
    if !pieces.iter().all(|p| p.2) {
        return None;
    }
    if pad > 0 {
        let mut last = [b'A'; 4];
        last[..4 - pad].copy_from_slice(&text[whole..text.len() - pad]);
        let mut three = [0; 3];
        if !decode_fours(&last, &mut three) {
            return None;
        }
        out.extend(&three[..3 - pad]);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_base64_and_comes_back() {
        for (bytes, text) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foobar", "Zm9vYmFy")] {
            assert_eq!(encode(bytes.as_bytes()), text);
            assert_eq!(decode(text).as_deref(), Some(bytes.as_bytes()));
        }
        let bytes: Vec<u8> = (0..PIECE * 3 * 5 + 1).map(|i| (i * i >> 7) as u8).collect();
        for cut in 0..3 {
            let bytes = &bytes[cut..];
            let text = encode(bytes);
            assert_eq!(text, fio_par::with_threads(1, || encode(bytes)));
            assert_eq!(fio_format::gltf::base64_decode(&text).unwrap(), bytes);
            assert!(decode(&text).unwrap() == bytes);
        }
        for bad in ["Zg=", "Z===", "====", "Zm9\n", "Zm9v=m9v", "Zg==Zg=="] {
            assert_eq!(decode(bad), None, "{bad}");
        }
    }
}
