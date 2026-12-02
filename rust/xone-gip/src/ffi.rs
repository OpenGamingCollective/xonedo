// SPDX-License-Identifier: GPL-2.0-or-later
//! C ABI. The only `unsafe` in the crate: turning C pointers into slices and
//! references, then calling the safe code. `include/xone_gip.h` is generated
//! from this file by cbindgen.
//!
//! Every function returns a negative errno on bad arguments instead of
//! trusting them, and none keeps a pointer after returning.

use crate::chunk::{Acknowledged, Chunk};
use crate::errno::EINVAL;
use crate::frame::{self, Frame};
use crate::header::Header;

/// Builds a slice from a C buffer. A NULL pointer is only accepted with a
/// length of 0.
///
/// # Safety
/// `buf` must be NULL or point to `len` readable bytes that stay valid and
/// unchanged for `'a`.
unsafe fn slice<'a>(buf: *const u8, len: usize) -> Option<&'a [u8]> {
    if buf.is_null() {
        return if len == 0 { Some(&[]) } else { None };
    }
    if len > isize::MAX as usize {
        return None;
    }

    // SAFETY: non-NULL, within isize::MAX, readable per the caller's contract.
    Some(unsafe { core::slice::from_raw_parts(buf, len) })
}

/// Decodes the GIP header at the start of `buf`.
///
/// Returns the header length (> 0) and fills `*out`, or a negative errno.
/// The length can be larger than `len` for a truncated header, as in the C
/// code this replaces; check it against `len` before using the payload, or
/// use `xg_next_frame()`, which does.
///
/// # Safety
/// `buf` must point to `len` readable bytes (or be NULL with `len` 0), and
/// `out` must be NULL or point to writable memory for one `xg_header`.
#[no_mangle]
pub unsafe extern "C" fn xg_header_decode(buf: *const u8, len: usize, out: *mut Header) -> i32 {
    // SAFETY: forwarded from the caller's contract.
    let Some(data) = (unsafe { slice(buf, len) }) else {
        return -EINVAL;
    };
    if out.is_null() {
        return -EINVAL;
    }

    match Header::decode(data) {
        Ok((hdr, hdr_len)) => {
            // SAFETY: non-NULL and writable per the caller's contract.
            unsafe { out.write(hdr) };
            // At most 13.
            hdr_len as i32
        }
        Err(err) => err,
    }
}

/// Length of the encoded header, padding included. 0 if `hdr` is NULL.
///
/// # Safety
/// `hdr` must be NULL or point to a valid `xg_header`.
#[no_mangle]
pub unsafe extern "C" fn xg_header_len(hdr: *const Header) -> usize {
    // SAFETY: NULL or valid per the caller's contract.
    match unsafe { hdr.as_ref() } {
        Some(hdr) => hdr.len(),
        None => 0,
    }
}

/// Encodes `*hdr` into `buf`, which has room for `cap` bytes.
///
/// Returns the number of bytes written (`xg_header_len(hdr)`), `-ENOSPC` if
/// `cap` is too small, or `-EINVAL` for a NULL pointer or a length that
/// doesn't fit in a GIP varint.
///
/// # Safety
/// `hdr` must be NULL or point to a valid `xg_header`; `buf` must point to
/// `cap` writable bytes that nothing else accesses during the call.
#[no_mangle]
pub unsafe extern "C" fn xg_header_encode(hdr: *const Header, buf: *mut u8, cap: usize) -> i32 {
    // SAFETY: NULL or valid per the caller's contract.
    let Some(hdr) = (unsafe { hdr.as_ref() }) else {
        return -EINVAL;
    };
    if buf.is_null() || cap > isize::MAX as usize {
        return -EINVAL;
    }

    // SAFETY: non-NULL, within isize::MAX, writable and unaliased per the
    // caller's contract.
    let out = unsafe { core::slice::from_raw_parts_mut(buf, cap) };

    match hdr.encode(out) {
        // At most header::MAX_LENGTH.
        Ok(n) => n as i32,
        Err(err) => err,
    }
}

/// Finds the next GIP packet in `buf` at `*cursor`, fills `*out` and moves
/// `*cursor` past the packet.
///
/// Returns 1 when a packet was found, 0 at the end of the buffer (1 to 3
/// leftover bytes are ignored), or `-EINVAL` when a packet runs past the end
/// of the buffer or an argument is invalid. Start with `*cursor` at 0.
///
/// # Safety
/// `buf` must point to `len` readable bytes (or be NULL with `len` 0);
/// `cursor` and `out` must each be NULL or point to writable memory for one
/// `size_t` and one `xg_frame`.
#[no_mangle]
pub unsafe extern "C" fn xg_next_frame(
    buf: *const u8,
    len: usize,
    cursor: *mut usize,
    out: *mut Frame,
) -> i32 {
    // SAFETY: forwarded from the caller's contract.
    let Some(data) = (unsafe { slice(buf, len) }) else {
        return -EINVAL;
    };
    // SAFETY: NULL or valid and writable per the caller's contract.
    let Some(cursor) = (unsafe { cursor.as_mut() }) else {
        return -EINVAL;
    };
    if out.is_null() {
        return -EINVAL;
    }

    match frame::next_frame(data, cursor) {
        Ok(Some(frame)) => {
            // SAFETY: non-NULL and writable per the caller's contract.
            unsafe { out.write(frame) };
            1
        }
        Ok(None) => 0,
        Err(err) => err,
    }
}

/// Starts a chunked transfer from its first header: fills `*out` (the
/// buffer's `length` is the size of its data) and returns 0, or `-EINVAL` if
/// the total length is above 0xffff or a pointer is NULL.
///
/// # Safety
/// `first` must be NULL or point to a valid `xg_header`; `out` must be NULL
/// or point to writable memory for one `xg_chunk`.
#[no_mangle]
pub unsafe extern "C" fn xg_chunk_start(first: *const Header, out: *mut Chunk) -> i32 {
    // SAFETY: NULL or valid per the caller's contract.
    let Some(first) = (unsafe { first.as_ref() }) else {
        return -EINVAL;
    };
    if out.is_null() {
        return -EINVAL;
    }

    match Chunk::start(first) {
        Ok(chunk) => {
            // SAFETY: non-NULL and writable per the caller's contract.
            unsafe { out.write(chunk) };
            0
        }
        Err(err) => err,
    }
}

/// Checks a received chunk `*hdr` against the transfer under way (`chunk`
/// is NULL if there is none).
///
/// Returns an `enum xg_chunk_rx` value (>= 0), or `-EPROTO` (data with no
/// transfer under way), `-EALREADY` (another command), `-EINVAL` (past the
/// end of the buffer, or `hdr` NULL). On `XG_CHUNK_RX_STORE*` the payload
/// fits in the buffer at `hdr->chunk_offset`.
///
/// # Safety
/// `chunk` and `hdr` must each be NULL or point to a valid `xg_chunk` and
/// `xg_header`.
#[no_mangle]
pub unsafe extern "C" fn xg_chunk_receive(chunk: *const Chunk, hdr: *const Header) -> i32 {
    // SAFETY: NULL or valid per the caller's contract.
    let Some(hdr) = (unsafe { hdr.as_ref() }) else {
        return -EINVAL;
    };

    // SAFETY: NULL or valid per the caller's contract.
    match Chunk::receive(unsafe { chunk.as_ref() }, hdr) {
        Ok(action) => action as i32,
        Err(err) => err,
    }
}

/// Handles the device's acknowledgment of `command` saying it has received
/// `acked` bytes of the transfer we're sending (`chunk` is NULL if there is
/// none).
///
/// # Safety
/// `chunk` must be NULL or point to a valid `xg_chunk`.
#[no_mangle]
pub unsafe extern "C" fn xg_chunk_acknowledged(
    chunk: *const Chunk,
    command: u8,
    acked: u16,
) -> Acknowledged {
    // SAFETY: NULL or valid per the caller's contract.
    Chunk::acknowledged(unsafe { chunk.as_ref() }, command, acked)
}

/// Fills `out` (room for `cap` headers) with the headers of the next chunks
/// to send from offset `from`, at most 5, and returns how many. The chunk
/// at offset `h.chunk_offset` is `h.packet_length` bytes long. 0 if `from`
/// is at the end, or for a NULL pointer.
///
/// # Safety
/// `chunk` must be NULL or point to a valid `xg_chunk`; `out` must point to
/// `cap` writable `xg_header`s that nothing else accesses during the call.
#[no_mangle]
pub unsafe extern "C" fn xg_chunk_headers(
    chunk: *const Chunk,
    from: u32,
    out: *mut Header,
    cap: usize,
) -> usize {
    // SAFETY: NULL or valid per the caller's contract.
    let Some(chunk) = (unsafe { chunk.as_ref() }) else {
        return 0;
    };
    if out.is_null() || cap > isize::MAX as usize / core::mem::size_of::<Header>() {
        return 0;
    }

    // SAFETY: non-NULL, size within isize::MAX, writable and unaliased per
    // the caller's contract.
    let out = unsafe { core::slice::from_raw_parts_mut(out, cap) };

    out.iter_mut()
        .zip(chunk.headers(from))
        .map(|(slot, hdr)| *slot = hdr)
        .count()
}

/// xonedo only: true if the GIP packets in `buf` (one decrypted radio frame)
/// show the user doing something, for `xone_mtnet`'s idle poweroff. Updates
/// the reference report in `*state` (all zeros initially). False if `state`
/// is NULL or `buf` is invalid.
///
/// # Safety
/// `state` must be NULL or point to a valid `xg_idle_state` that nothing else
/// accesses during the call (the caller holds its lock); `buf` must point to
/// `len` readable bytes (or be NULL with `len` 0).
#[cfg(feature = "mtnet")]
#[no_mangle]
pub unsafe extern "C" fn xg_mtnet_note_input(
    state: *mut crate::mtnet::IdleState,
    buf: *const u8,
    len: usize,
) -> bool {
    // SAFETY: NULL or valid and unaliased per the caller's contract.
    let Some(state) = (unsafe { state.as_mut() }) else {
        return false;
    };
    // SAFETY: forwarded from the caller's contract.
    let Some(data) = (unsafe { slice(buf, len) }) else {
        return false;
    };

    crate::mtnet::note_input(state, data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::ptr;

    #[test]
    fn null_pointers_are_rejected() {
        let mut hdr = Header::default();
        let mut frame = Frame::default();
        let mut cursor = 0usize;
        let mut buf = [0u8; 16];

        unsafe {
            assert_eq!(xg_header_decode(ptr::null(), 4, &mut hdr), -EINVAL);
            assert_eq!(xg_header_decode(buf.as_ptr(), 4, ptr::null_mut()), -EINVAL);
            assert_eq!(xg_header_len(ptr::null()), 0);
            assert_eq!(xg_header_encode(ptr::null(), buf.as_mut_ptr(), 16), -EINVAL);
            assert_eq!(xg_header_encode(&hdr, ptr::null_mut(), 16), -EINVAL);
            assert_eq!(
                xg_next_frame(ptr::null(), 4, &mut cursor, &mut frame),
                -EINVAL
            );
            assert_eq!(
                xg_next_frame(buf.as_ptr(), 4, ptr::null_mut(), &mut frame),
                -EINVAL
            );
            assert_eq!(
                xg_next_frame(buf.as_ptr(), 4, &mut cursor, ptr::null_mut()),
                -EINVAL
            );
            // Empty buffer given as NULL is fine.
            assert_eq!(xg_next_frame(ptr::null(), 0, &mut cursor, &mut frame), 0);
        }
    }

    #[test]
    fn encode_decode_through_ffi() {
        let hdr = Header {
            command: 0x0a,
            options: 0x20,
            sequence: 3,
            packet_length: 3,
            chunk_offset: 0,
        };
        let mut buf = [0u8; 16];
        let mut back = Header::default();

        unsafe {
            let n = xg_header_encode(&hdr, buf.as_mut_ptr(), buf.len());
            assert_eq!(n as usize, xg_header_len(&hdr));
            assert_eq!(xg_header_decode(buf.as_ptr(), n as usize, &mut back), n);
        }
        assert_eq!(back, hdr);
    }

    #[test]
    fn walk_frames_through_ffi() {
        let buf = [
            0x20, 0x01, 0x05, 0x02, 0xaa, 0xbb, 0x07, 0x20, 0x06, 0x02, 0x01, 0x5b,
        ];
        let mut cursor = 0usize;
        let mut frame = Frame::default();
        let mut seen = Vec::new();

        unsafe {
            while xg_next_frame(buf.as_ptr(), buf.len(), &mut cursor, &mut frame) == 1 {
                seen.push(frame.header.command);
            }
        }
        assert_eq!(seen, [0x20, 0x07]);
        assert_eq!(cursor, buf.len());
    }
}
