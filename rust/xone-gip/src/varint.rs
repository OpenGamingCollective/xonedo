// SPDX-License-Identifier: GPL-2.0-or-later
//! GIP variable-length integers: 7 bits per byte, least significant first,
//! bit 7 set on every byte but the last. At most 4 bytes (28 bits).

/// Most bytes a GIP varint uses.
pub const MAX_LEN: usize = 4;

/// Largest value that fits in [`MAX_LEN`] bytes.
pub const MAX_VALUE: u32 = (1 << (7 * MAX_LEN)) - 1;

/// Decodes a varint the way `gip_decode_varint()` does.
///
/// Returns the value and the length the C code reports. **Quirk:** that
/// length is one past the last byte examined, even when the input ended
/// before a byte without the continuation bit (it is then `data.len() + 1`)
/// or when all 4 bytes had it (it is then 5). Callers compare the total
/// against the buffer length, which is what keeps the C code memory-safe.
#[inline]
pub fn decode(data: &[u8]) -> (u32, usize) {
    let mut val = 0u32;
    let mut i = 0usize;

    while i < MAX_LEN {
        let Some(&b) = data.get(i) else { break };

        val |= u32::from(b & 0x7f) << (7 * i);
        if b & 0x80 == 0 {
            break;
        }
        i += 1;
    }

    (val, i + 1)
}

/// Number of bytes needed for `val`, counted like
/// `gip_get_actual_header_length()` does: 5 for values above [`MAX_VALUE`].
#[inline]
pub const fn encoded_len(val: u32) -> usize {
    let mut len = 1;
    let mut v = val >> 7;

    while v != 0 {
        len += 1;
        v >>= 7;
    }

    len
}

/// Encodes `val` like `gip_encode_varint()` and returns the number of bytes
/// written.
///
/// Returns `None` when `val` is above [`MAX_VALUE`] (the C code writes 4
/// bytes there but reports 5; no caller sends such a length) or when `out`
/// is too short.
#[inline]
pub fn encode(val: u32, out: &mut [u8]) -> Option<usize> {
    if val > MAX_VALUE {
        return None;
    }

    let len = encoded_len(val);
    write(val, out.get_mut(..len)?);

    Some(len)
}

/// Writes the low `7 * dst.len()` bits of `val` as a varint filling exactly
/// `dst`, which callers size with [`encoded_len`]. An empty `dst` writes
/// nothing.
#[inline]
pub(crate) fn write(val: u32, dst: &mut [u8]) {
    let mut v = val;

    for b in dst.iter_mut() {
        // Truncation is the point: keep the low 7 bits.
        *b = (v & 0x7f) as u8;
        v >>= 7;
        if v != 0 {
            *b |= 0x80;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        for val in [
            0, 1, 0x7f, 0x80, 0x3fff, 0x4000, 0x1f_ffff, 0x20_0000, MAX_VALUE,
        ] {
            let mut buf = [0u8; MAX_LEN];
            let n = encode(val, &mut buf).unwrap();
            assert_eq!(n, encoded_len(val));
            assert_eq!(decode(&buf[..n]), (val, n));
        }
    }

    #[test]
    fn known_bytes() {
        let mut buf = [0u8; 4];
        assert_eq!(encode(58, &mut buf), Some(1));
        assert_eq!(buf[0], 0x3a);
        assert_eq!(encode(0x123, &mut buf), Some(2));
        assert_eq!(&buf[..2], &[0xa3, 0x02]);
    }

    #[test]
    fn too_large_or_too_short() {
        let mut buf = [0u8; 4];
        assert_eq!(encode(MAX_VALUE + 1, &mut buf), None);
        assert_eq!(encode(0x80, &mut buf[..1]), None);
        assert_eq!(encoded_len(MAX_VALUE + 1), 5);
    }

    #[test]
    fn c_length_quirks() {
        // Empty input: C reports 1.
        assert_eq!(decode(&[]), (0, 1));
        // Truncated after a continuation byte: len + 1.
        assert_eq!(decode(&[0x81]), (1, 2));
        // Four continuation bytes: value from 4 bytes, length 5.
        assert_eq!(decode(&[0xff, 0xff, 0xff, 0xff, 0x01]), (MAX_VALUE, 5));
        // Padded (non-minimal) encodings are accepted.
        assert_eq!(decode(&[0xba, 0x00]), (0x3a, 2));
    }
}
