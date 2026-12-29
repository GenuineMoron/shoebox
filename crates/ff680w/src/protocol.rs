//! ESC/I-2, the scanner's command language.
//!
//! A command is a 12-byte header, `NAMExNNNNNNN`, where N is the size in hex of what follows it.
//! The answer is a 64-byte header of the same shape with `#NAMvalue` tokens in its last 52 bytes,
//! then as many bytes as it announced.

use crate::{Error, Result, Transport};

const REPLY: usize = 64;
const HEADER: usize = 12;

pub(crate) struct Reply {
    header: Vec<u8>,
    pub data: Vec<u8>,
}

impl Reply {
    pub fn token(&self, name: &str) -> Option<&[u8]> {
        find(&self.header, name)
    }

    /// The scanner has nothing to say yet.
    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
            && self.header.split(|&byte| byte == b'#').all(|token| token.is_empty() || token.starts_with(b"---"))
    }
}

/// The value of the first `#NAM` token in a block of them.
pub(crate) fn find<'a>(block: &'a [u8], name: &str) -> Option<&'a [u8]> {
    block.split(|&byte| byte == b'#').find_map(|token| token.strip_prefix(name.as_bytes()))
}

/// Numbers are written `d` and three digits, or `i` and seven.
pub(crate) fn numbers(mut value: &[u8]) -> Vec<u32> {
    let mut found = Vec::new();
    while let Some((kind, rest)) = value.split_first() {
        let digits = match kind {
            b'd' => 3,
            b'i' => 7,
            _ => break,
        };
        let Some(number) = rest.get(..digits).and_then(|text| str::from_utf8(text).ok()?.parse().ok()) else {
            break;
        };
        found.push(number);
        value = &rest[digits..];
    }
    found
}

pub(crate) fn ask<T: Transport>(link: &mut T, name: &[u8; 4], payload: &[u8]) -> Result<Reply> {
    let mut command = name.to_vec();
    command.extend(format!("x{:07x}", payload.len()).bytes());
    link.send(&command)?;
    if !payload.is_empty() {
        link.send(payload)?;
    }
    let reply = link.receive(REPLY)?;
    if reply.len() != REPLY || reply[4] != b'x' {
        log::warn!("asked {}, heard {:?}", name.escape_ascii(), String::from_utf8_lossy(&reply));
        return Err(Error::NotResponding);
    }
    if find(&reply[HEADER..], "nrd").is_some_and(|reason| reason.starts_with(b"BUSY")) {
        return Err(Error::NotReady);
    }
    if reply[..4] != name[..] {
        log::warn!("asked {}, heard {:?}", name.escape_ascii(), String::from_utf8_lossy(&reply));
        return Err(Error::Refused);
    }
    let size = str::from_utf8(&reply[5..HEADER])
        .ok()
        .and_then(|size| usize::from_str_radix(size, 16).ok())
        .ok_or(Error::NotResponding)?;
    let data = if size > 0 { link.receive(size)? } else { Vec::new() };
    Ok(Reply { header: reply[HEADER..].to_vec(), data })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_numbers_the_scanner_sends() {
        assert_eq!(numbers(b"i0003572i0002382"), [3572, 2382]);
        assert_eq!(numbers(b"i0003588d000i0002430"), [3588, 0, 2430]);
        assert_eq!(numbers(b"d12"), []);
    }

    #[test]
    fn finds_tokens_among_padding() {
        assert_eq!(find(b"#parOK  #---#---", "par"), Some(&b"OK  "[..]));
        assert_eq!(find(b"#---#---", "par"), None);
    }
}
