// SPDX-License-Identifier: GPL-2.0-or-later
//! The GIP packet header: command, options, sequence, then the packet length
//! as a varint and, for chunked packets, the chunk offset as a varint. The
//! encoded header is always padded to an even length.

use crate::errno::{EINVAL, ENOSPC};
use crate::varint;

/// Packet asks for an acknowledgment.
pub const OPT_ACKNOWLEDGE: u8 = 1 << 4;
/// Core protocol (system) packet.
pub const OPT_INTERNAL: u8 = 1 << 5;
/// First chunk of a chunked transfer.
pub const OPT_CHUNK_START: u8 = 1 << 6;
/// Chunked transfer: a chunk offset follows the packet length.
pub const OPT_CHUNK: u8 = 1 << 7;
/// Client (device) ID bits of the options byte.
pub const OPT_CLIENT_ID: u8 = 0x0f;

/// Fixed part of the header: command, options, sequence.
pub const MIN_LENGTH: usize = 3;

/// Longest header the encoder writes: 3 fixed bytes, two 4-byte varints, one
/// padding byte.
pub const MAX_LENGTH: usize = MIN_LENGTH + 2 * varint::MAX_LEN + 1;

/// A decoded GIP header. Exported to C as `struct xg_header`, which the C
/// code uses directly as its header type.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Header {
    /// Command byte.
    pub command: u8,
    /// `OPT_*` flags and the client ID.
    pub options: u8,
    /// Sequence number, never 0 on the wire for data packets.
    pub sequence: u8,
    /// Payload length of this packet (of this chunk, for chunked transfers).
    pub packet_length: u32,
    /// Chunk offset, or total length on the first chunk.
    pub chunk_offset: u32,
}

const _: () = {
    assert!(core::mem::size_of::<Header>() == 12);
    assert!(core::mem::align_of::<Header>() == 4);
    assert!(core::mem::offset_of!(Header, packet_length) == 4);
    assert!(core::mem::offset_of!(Header, chunk_offset) == 8);
};

impl Header {
    /// True for chunked packets.
    #[inline]
    pub const fn is_chunk(&self) -> bool {
        self.options & OPT_CHUNK != 0
    }

    /// Client ID from the options byte.
    #[inline]
    pub const fn client_id(&self) -> u8 {
        self.options & OPT_CLIENT_ID
    }

    /// Header length before padding.
    ///
    /// Chunked packets always carry the offset, 0 included (one byte), since
    /// the decoder always reads it. The C code this replaced counted a 0
    /// offset as no bytes and left it out, so a chunked transfer resent from
    /// offset 0 had its first payload byte read as the offset.
    #[inline]
    pub const fn unpadded_len(&self) -> usize {
        let mut len = MIN_LENGTH + varint::encoded_len(self.packet_length);

        if self.is_chunk() {
            len += varint::encoded_len(self.chunk_offset);
        }

        len
    }

    /// Encoded header length, like `gip_get_header_length()`: rounded up to
    /// an even number of bytes.
    #[inline]
    pub const fn len(&self) -> usize {
        let len = self.unpadded_len();

        len + len % 2
    }

    /// Always false: a header is at least [`MIN_LENGTH`] bytes.
    #[inline]
    pub const fn is_empty(&self) -> bool {
        false
    }

    /// Encodes the header like `gip_encode_header()` and returns its length
    /// ([`Header::len`]).
    ///
    /// Padding is done the C way: when the length is odd, the last byte of
    /// the packet-length varint gets its continuation bit and a 0 byte
    /// follows, before the chunk offset.
    ///
    /// Errors: `-EINVAL` if a length or offset doesn't fit in a varint,
    /// `-ENOSPC` if `out` is shorter than the header.
    #[inline]
    pub fn encode(&self, out: &mut [u8]) -> Result<usize, i32> {
        if self.packet_length > varint::MAX_VALUE || self.chunk_offset > varint::MAX_VALUE {
            return Err(-EINVAL);
        }

        // Same lengths as unpadded_len()/len(), computed once.
        let len_pkt = varint::encoded_len(self.packet_length);
        let len_off = if self.is_chunk() {
            varint::encoded_len(self.chunk_offset)
        } else {
            0
        };
        let pad = (MIN_LENGTH + len_pkt + len_off) % 2;
        let total = MIN_LENGTH + len_pkt + pad + len_off;

        let out = out.get_mut(..total).ok_or(-ENOSPC)?;
        let [command, options, sequence, rest @ ..] = out else {
            return Err(-ENOSPC);
        };
        *command = self.command;
        *options = self.options;
        *sequence = self.sequence;

        let (pkt, rest) = rest.split_at_mut_checked(len_pkt).ok_or(-ENOSPC)?;
        varint::write(self.packet_length, pkt);

        let off = if pad != 0 {
            // Padding: continuation bit on the last length byte, then a 0.
            if let Some(last) = pkt.last_mut() {
                *last |= 0x80;
            }
            let (zero, off) = rest.split_first_mut().ok_or(-ENOSPC)?;
            *zero = 0;
            off
        } else {
            rest
        };

        varint::write(self.chunk_offset, off);

        Ok(total)
    }

    /// Decodes a header like `gip_decode_header()`.
    ///
    /// Returns the header and the length the C code reports for it.
    /// **Quirk:** that length can be larger than `data.len()` when the input
    /// is truncated (see [`varint::decode`]); [`crate::next_frame`] rejects
    /// such packets, as `gip_process_buffer()` does.
    ///
    /// Errors: `-EINVAL` when fewer than [`MIN_LENGTH`] bytes are given.
    #[inline]
    pub fn decode(data: &[u8]) -> Result<(Header, usize), i32> {
        let [command, options, sequence, rest @ ..] = data else {
            return Err(-EINVAL);
        };

        let (packet_length, n) = varint::decode(rest);
        let mut len = MIN_LENGTH + n;
        let mut chunk_offset = 0;

        if options & OPT_CHUNK != 0 {
            let (offset, n) = varint::decode(data.get(len..).unwrap_or(&[]));
            chunk_offset = offset;
            len += n;
        }

        let hdr = Header {
            command: *command,
            options: *options,
            sequence: *sequence,
            packet_length,
            chunk_offset,
        };

        Ok((hdr, len))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn enc(h: &Header) -> Vec<u8> {
        let mut buf = [0u8; MAX_LENGTH];
        let n = h.encode(&mut buf).unwrap();
        assert_eq!(n, h.len());
        buf[..n].to_vec()
    }

    #[test]
    fn simple_packet_is_padded() {
        // 3 + 1 = 4 bytes, already even.
        let h = Header {
            command: 0x05,
            options: 0x20,
            sequence: 1,
            packet_length: 1,
            chunk_offset: 0,
        };
        assert_eq!(enc(&h), [0x05, 0x20, 0x01, 0x01]);

        // 3 + 2 = 5 bytes, padded to 6.
        let h = Header {
            packet_length: 0x80,
            ..h
        };
        assert_eq!(enc(&h), [0x05, 0x20, 0x01, 0x80, 0x81, 0x00]);
    }

    #[test]
    fn chunked_packet() {
        // First chunk of a 0x100-byte transfer: offset carries the total.
        let h = Header {
            command: 0x04,
            options: OPT_INTERNAL | OPT_CHUNK | OPT_CHUNK_START | OPT_ACKNOWLEDGE,
            sequence: 7,
            packet_length: 58,
            chunk_offset: 0x100,
        };
        // 3 + 1 + 2 = 6, even: no padding.
        assert_eq!(enc(&h), [0x04, 0xf0, 0x07, 0x3a, 0x80, 0x02]);

        // 3 + 1 + 1 = 5: padding goes after the packet length.
        let h = Header {
            chunk_offset: 0x3a,
            ..h
        };
        assert_eq!(enc(&h), [0x04, 0xf0, 0x07, 0xba, 0x00, 0x3a]);
    }

    #[test]
    fn zero_chunk_offset_is_encoded() {
        let h = Header {
            command: 1,
            options: OPT_CHUNK,
            sequence: 1,
            packet_length: 58,
            chunk_offset: 0,
        };
        // 3 + 1 + 1 = 5: padding after the length, then the 0 offset.
        assert_eq!(h.len(), 6);
        let bytes = enc(&h);
        assert_eq!(bytes, [1, OPT_CHUNK, 1, 0xba, 0x00, 0x00]);
        assert_eq!(Header::decode(&bytes), Ok((h, 6)));
    }

    #[test]
    fn decode_round_trip() {
        for h in [
            Header {
                command: 0x20,
                options: 0x00,
                sequence: 9,
                packet_length: 14,
                chunk_offset: 0,
            },
            Header {
                command: 0x04,
                options: 0xf0,
                sequence: 7,
                packet_length: 58,
                chunk_offset: 0x100,
            },
            Header {
                command: 0x04,
                options: 0xa0,
                sequence: 7,
                packet_length: 58,
                chunk_offset: 0x3a,
            },
            Header {
                command: 0x60,
                options: 0x20,
                sequence: 1,
                packet_length: 0x1234,
                chunk_offset: 0,
            },
        ] {
            let bytes = enc(&h);
            assert_eq!(Header::decode(&bytes), Ok((h, bytes.len())));
        }
    }

    #[test]
    fn errors() {
        assert_eq!(Header::decode(&[1, 2]), Err(-EINVAL));
        let h = Header {
            packet_length: 0x80,
            ..Header::default()
        };
        assert_eq!(h.encode(&mut [0u8; 5]), Err(-ENOSPC));
        let h = Header {
            packet_length: varint::MAX_VALUE + 1,
            ..Header::default()
        };
        assert_eq!(h.encode(&mut [0u8; MAX_LENGTH]), Err(-EINVAL));
    }

    #[test]
    fn truncated_decode_reports_c_length() {
        // Only the fixed bytes: C reports 3 + 1.
        assert_eq!(Header::decode(&[1, 0, 1]).map(|(_, n)| n), Ok(4));
        // Chunk flag with nothing after the packet length: offset reads as 0.
        let (h, n) = Header::decode(&[1, OPT_CHUNK, 1, 0x10]).unwrap();
        assert_eq!((h.packet_length, h.chunk_offset, n), (0x10, 0, 5));
    }
}
