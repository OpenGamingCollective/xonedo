// SPDX-License-Identifier: GPL-2.0-or-later
//! Splitting a transport buffer into GIP packets, as the loop in
//! `gip_process_buffer()` did. A buffer can hold several packets back to
//! back; each one is a header followed by `packet_length` payload bytes.

use crate::errno::EINVAL;
use crate::header::{Header, MIN_LENGTH};

/// One packet found in a transport buffer. Exported to C as
/// `struct xg_frame`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Frame {
    /// The decoded header.
    pub header: Header,
    /// Offset of the payload from the start of the buffer.
    pub payload_offset: u32,
    /// Payload length (the header's `packet_length`).
    pub payload_length: u32,
    /// Client ID taken from the options byte.
    pub client_id: u8,
}

/// Finds the packet starting at `*cursor` and moves the cursor past it.
///
/// Returns `Ok(None)` at the end of the buffer. **Quirk kept from C:** 1 to
/// 3 bytes left over after the last packet are ignored, not an error.
///
/// Errors: `-EINVAL` when a header or payload runs past the end of the
/// buffer, when `*cursor` is past the end, or when the buffer is longer than
/// `u32::MAX` bytes. The cursor is not moved on error.
#[inline]
pub fn next_frame(buf: &[u8], cursor: &mut usize) -> Result<Option<Frame>, i32> {
    if u32::try_from(buf.len()).is_err() {
        return Err(-EINVAL);
    }

    let rest = buf.get(*cursor..).ok_or(-EINVAL)?;
    if rest.len() <= MIN_LENGTH {
        return Ok(None);
    }

    let (header, hdr_len) = Header::decode(rest)?;
    // At most 3 + 5 + 5 header bytes and a 28-bit length: no overflow.
    let total = hdr_len + header.packet_length as usize;
    if rest.len() < total {
        return Err(-EINVAL);
    }

    let start = *cursor + hdr_len;
    let frame = Frame {
        header,
        // Both fit: the buffer length was checked against u32 above.
        payload_offset: start as u32,
        payload_length: header.packet_length,
        client_id: header.client_id(),
    };
    *cursor += total;

    Ok(Some(frame))
}

/// Iterator over the packets of a buffer. Stops after the first error.
pub struct Frames<'a> {
    buf: &'a [u8],
    cursor: usize,
    done: bool,
}

impl<'a> Frames<'a> {
    /// Iterates over the packets in `buf`.
    #[inline]
    pub fn new(buf: &'a [u8]) -> Self {
        Frames {
            buf,
            cursor: 0,
            done: false,
        }
    }
}

impl Iterator for Frames<'_> {
    type Item = Result<Frame, i32>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }

        let res = next_frame(self.buf, &mut self.cursor).transpose();
        if !matches!(res, Some(Ok(_))) {
            self.done = true;
        }

        res
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_packets_and_leftover() {
        let buf = [
            0x20, 0x01, 0x05, 0x02, 0xaa, 0xbb, // input for client 1, 2 bytes
            0x03, 0x22, 0x06, 0x01, 0x80, // status for client 2, 1 byte
            0x00, 0x00, // 2 leftover bytes, ignored
        ];
        let frames: Vec<_> = Frames::new(&buf).collect();
        assert_eq!(frames.len(), 2);

        let a = frames[0].unwrap();
        assert_eq!(
            (
                a.header.command,
                a.client_id,
                a.payload_offset,
                a.payload_length
            ),
            (0x20, 1, 4, 2)
        );
        let b = frames[1].unwrap();
        assert_eq!(
            (
                b.header.command,
                b.client_id,
                b.payload_offset,
                b.payload_length
            ),
            (0x03, 2, 10, 1)
        );
    }

    #[test]
    fn payload_past_end_is_an_error() {
        let buf = [0x20, 0x00, 0x01, 0x05, 0xaa];
        let mut cursor = 0;
        assert_eq!(next_frame(&buf, &mut cursor), Err(-EINVAL));
        assert_eq!(cursor, 0);
    }

    #[test]
    fn short_buffers_end_quietly() {
        for len in 0..=MIN_LENGTH {
            let buf = vec![0xffu8; len];
            assert_eq!(next_frame(&buf, &mut 0), Ok(None));
        }
    }

    #[test]
    fn cursor_past_end() {
        assert_eq!(next_frame(&[0u8; 4], &mut 5), Err(-EINVAL));
    }

    #[test]
    fn zero_length_packet() {
        let buf = [0x04, 0x20, 0x01, 0x00];
        let f = next_frame(&buf, &mut 0).unwrap().unwrap();
        assert_eq!((f.payload_offset, f.payload_length), (4, 0));
    }
}
