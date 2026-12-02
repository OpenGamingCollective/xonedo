// SPDX-License-Identifier: GPL-2.0-or-later
//! Chunked transfers: payloads longer than one packet. The first chunk has
//! `OPT_CHUNK_START` and carries the total length in `chunk_offset`; each
//! following chunk carries its offset; an empty chunk ends the transfer.
//!
//! This module only does the arithmetic and the checks of
//! `gip_process_pkt_chunked()`, `gip_handle_chunk_acknowledge()` and
//! `gip_send_remaining_chunks()`. C keeps the buffer (a [`Chunk`] followed by
//! the data), the lock, the copying and the sending, and does what the
//! functions here return.

use crate::errno::{EALREADY, EINVAL, EPROTO};
use crate::header::{Header, OPT_ACKNOWLEDGE, OPT_CHUNK_START};

/// Longest payload of one packet.
pub const PKT_MAX_LENGTH: u32 = 58;
/// Most chunks sent in a row for one acknowledgment.
pub const COALESCE_COUNT: usize = 5;
/// Longest transfer accepted.
pub const BUF_MAX_LENGTH: u32 = 0xffff;

/// The fixed part of a transfer buffer, exported to C as `struct xg_chunk`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Chunk {
    /// Header of the first chunk, without `OPT_ACKNOWLEDGE` and
    /// `OPT_CHUNK_START`. The other chunks reuse it.
    pub header: Header,
    /// Total length of the transfer: the size of the data that follows.
    pub length: u32,
}

/// What to do with a received chunk. Exported to C as `enum xg_chunk_rx`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Received {
    /// Drop it: a spurious completion with no transfer under way.
    Ignore,
    /// Copy the payload to `chunk_offset` in the buffer.
    Store,
    /// Acknowledge the chunk, then copy it like [`Received::Store`].
    StoreAndAcknowledge,
    /// Transfer complete: dispatch the whole buffer, then free it.
    Complete,
}

/// What to do with an acknowledgment of a sent transfer. Exported to C as
/// `enum xg_chunk_ack`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Acknowledged {
    /// Not for this transfer, or no transfer under way.
    Ignore,
    /// Send the chunks from the acknowledged length on ([`Chunk::headers`]).
    SendMore,
    /// The device has everything: send the empty completion chunk, then free
    /// the buffer.
    Done,
}

impl Chunk {
    /// Starts a transfer from its first header, as `gip_init_chunk_buffer()`
    /// did. `-EINVAL` if the total length is above [`BUF_MAX_LENGTH`]: it
    /// comes from the device and sizes an allocation.
    #[inline]
    pub fn start(first: &Header) -> Result<Chunk, i32> {
        if first.chunk_offset > BUF_MAX_LENGTH {
            return Err(-EINVAL);
        }

        let mut header = *first;
        header.options &= !(OPT_ACKNOWLEDGE | OPT_CHUNK_START);

        Ok(Chunk {
            header,
            length: first.chunk_offset,
        })
    }

    /// Checks a received chunk against the transfer under way (`None` if
    /// there is none). On `Store*`, `hdr.chunk_offset + hdr.packet_length`
    /// fits in the buffer.
    ///
    /// Errors: `-EPROTO` for a non-empty chunk with no transfer under way,
    /// `-EALREADY` for a chunk of another command, `-EINVAL` for a chunk past
    /// the end of the buffer.
    #[inline]
    pub fn receive(chunk: Option<&Chunk>, hdr: &Header) -> Result<Received, i32> {
        let Some(chunk) = chunk else {
            // Older gamepads occasionally send spurious completions.
            return if hdr.packet_length == 0 {
                Ok(Received::Ignore)
            } else {
                Err(-EPROTO)
            };
        };

        if hdr.command != chunk.header.command {
            return Err(-EALREADY);
        }

        // Both are 28-bit varints: no overflow.
        let end = hdr.chunk_offset + hdr.packet_length;
        if end > chunk.length {
            return Err(-EINVAL);
        }

        if hdr.packet_length == 0 {
            return Ok(Received::Complete);
        }

        // The last non-empty chunk is acknowledged even when not asked.
        if hdr.options & OPT_ACKNOWLEDGE != 0 || end == chunk.length {
            Ok(Received::StoreAndAcknowledge)
        } else {
            Ok(Received::Store)
        }
    }

    /// Handles the device's acknowledgment of `command` saying it has
    /// received `acked` bytes of the transfer we're sending (`None` if there
    /// is none).
    #[inline]
    pub fn acknowledged(chunk: Option<&Chunk>, command: u8, acked: u16) -> Acknowledged {
        match chunk {
            Some(chunk) if chunk.header.command == command => {
                if u32::from(acked) < chunk.length {
                    Acknowledged::SendMore
                } else {
                    Acknowledged::Done
                }
            }
            _ => Acknowledged::Ignore,
        }
    }

    /// Headers of the next chunks to send, starting at offset `from`: at most
    /// [`COALESCE_COUNT`], and the last chunk of the transfer asks for an
    /// acknowledgment. None if `from` is at or past the end.
    #[inline]
    pub fn headers(&self, from: u32) -> impl Iterator<Item = Header> + '_ {
        let mut left = self.length.saturating_sub(from);
        let mut header = self.header;

        core::iter::from_fn(move || {
            if left == 0 {
                return None;
            }
            if left <= PKT_MAX_LENGTH {
                header.options |= OPT_ACKNOWLEDGE;
            }
            header.packet_length = left.min(PKT_MAX_LENGTH);
            header.chunk_offset = self.length - left;
            left -= header.packet_length;

            Some(header)
        })
        .take(COALESCE_COUNT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::header::{OPT_CHUNK, OPT_INTERNAL};

    const CMD: u8 = 0x04;

    fn chunk(length: u32) -> Chunk {
        Chunk {
            header: Header {
                command: CMD,
                options: OPT_CHUNK | OPT_INTERNAL,
                sequence: 7,
                ..Header::default()
            },
            length,
        }
    }

    fn rx(chunk_offset: u32, packet_length: u32, options: u8) -> Header {
        Header {
            command: CMD,
            options: OPT_CHUNK | options,
            sequence: 1,
            packet_length,
            chunk_offset,
        }
    }

    #[test]
    fn start_clears_ack_and_start_and_keeps_the_rest() {
        let first = Header {
            command: CMD,
            options: OPT_CHUNK | OPT_CHUNK_START | OPT_ACKNOWLEDGE | OPT_INTERNAL | 2,
            sequence: 9,
            packet_length: 58,
            chunk_offset: 300,
        };
        let c = Chunk::start(&first).unwrap();
        assert_eq!(c.length, 300);
        assert_eq!(c.header.options, OPT_CHUNK | OPT_INTERNAL | 2);
        assert_eq!((c.header.command, c.header.sequence), (CMD, 9));
    }

    #[test]
    fn start_rejects_transfers_over_64k() {
        let mut first = rx(BUF_MAX_LENGTH, 58, OPT_CHUNK_START);
        assert!(Chunk::start(&first).is_ok());
        first.chunk_offset += 1;
        assert_eq!(Chunk::start(&first), Err(-EINVAL));
    }

    #[test]
    fn spurious_completion_without_transfer_is_ignored() {
        assert_eq!(Chunk::receive(None, &rx(10, 0, 0)), Ok(Received::Ignore));
    }

    #[test]
    fn data_without_transfer_is_a_protocol_error() {
        assert_eq!(Chunk::receive(None, &rx(0, 5, 0)), Err(-EPROTO));
    }

    #[test]
    fn chunk_of_another_command_is_rejected() {
        let mut h = rx(0, 5, 0);
        h.command = CMD + 1;
        assert_eq!(Chunk::receive(Some(&chunk(100)), &h), Err(-EALREADY));
    }

    #[test]
    fn chunk_past_the_end_is_rejected() {
        let c = chunk(100);
        assert_eq!(Chunk::receive(Some(&c), &rx(90, 11, 0)), Err(-EINVAL));
        assert_eq!(Chunk::receive(Some(&c), &rx(101, 0, 0)), Err(-EINVAL));
    }

    #[test]
    fn middle_chunk_is_stored_without_ack() {
        assert_eq!(
            Chunk::receive(Some(&chunk(100)), &rx(0, 58, 0)),
            Ok(Received::Store)
        );
    }

    #[test]
    fn chunk_asking_for_ack_is_acknowledged() {
        assert_eq!(
            Chunk::receive(Some(&chunk(100)), &rx(0, 58, OPT_ACKNOWLEDGE)),
            Ok(Received::StoreAndAcknowledge)
        );
    }

    #[test]
    fn last_chunk_is_acknowledged_even_when_not_asked() {
        assert_eq!(
            Chunk::receive(Some(&chunk(100)), &rx(58, 42, 0)),
            Ok(Received::StoreAndAcknowledge)
        );
    }

    #[test]
    fn empty_chunk_completes() {
        assert_eq!(
            Chunk::receive(Some(&chunk(100)), &rx(100, 0, 0)),
            Ok(Received::Complete)
        );
    }

    #[test]
    fn ack_without_transfer_or_for_another_command_is_ignored() {
        assert_eq!(Chunk::acknowledged(None, CMD, 0), Acknowledged::Ignore);
        assert_eq!(
            Chunk::acknowledged(Some(&chunk(100)), CMD + 1, 0),
            Acknowledged::Ignore
        );
    }

    #[test]
    fn partial_ack_sends_more_and_full_ack_is_done() {
        let c = chunk(100);
        assert_eq!(
            Chunk::acknowledged(Some(&c), CMD, 99),
            Acknowledged::SendMore
        );
        assert_eq!(Chunk::acknowledged(Some(&c), CMD, 100), Acknowledged::Done);
        assert_eq!(
            Chunk::acknowledged(Some(&c), CMD, 0xffff),
            Acknowledged::Done
        );
    }

    #[test]
    fn headers_split_the_rest_and_ack_only_the_last() {
        let c = chunk(130);
        let h: Vec<_> = c.headers(10).collect();
        let shape: Vec<_> = h
            .iter()
            .map(|h| {
                (
                    h.chunk_offset,
                    h.packet_length,
                    h.options & OPT_ACKNOWLEDGE != 0,
                )
            })
            .collect();
        assert_eq!(shape, [(10, 58, false), (68, 58, false), (126, 4, true)]);
        assert!(h.iter().all(|h| h.command == CMD && h.sequence == 7));
    }

    #[test]
    fn headers_stop_after_the_coalesce_count() {
        let c = chunk(1000);
        let h: Vec<_> = c.headers(0).collect();
        assert_eq!(h.len(), COALESCE_COUNT);
        assert_eq!(h.last().unwrap().chunk_offset, 4 * 58);
        assert!(h.iter().all(|h| h.options & OPT_ACKNOWLEDGE == 0));
    }

    #[test]
    fn no_headers_at_or_past_the_end() {
        assert_eq!(chunk(100).headers(100).count(), 0);
        assert_eq!(chunk(100).headers(200).count(), 0);
    }
}
