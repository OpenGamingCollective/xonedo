// SPDX-License-Identifier: GPL-2.0-or-later
//! Any header the encoder accepts decodes back to itself, except for the one
//! C quirk kept on purpose: a chunked header with offset 0 is encoded without
//! the offset byte.
#![no_main]

use libfuzzer_sys::fuzz_target;
use xone_gip::header::{Header, MAX_LENGTH};

fuzz_target!(|input: (u8, u8, u8, u32, u32, u8)| {
    let (command, options, sequence, packet_length, chunk_offset, cap) = input;
    let hdr = Header { command, options, sequence, packet_length, chunk_offset };
    let mut buf = [0u8; MAX_LENGTH + 4];
    let cap = usize::from(cap) % buf.len();

    let Ok(n) = hdr.encode(&mut buf[..cap]) else { return };
    assert_eq!(n, hdr.len());
    assert!(n <= cap);

    if hdr.is_chunk() && hdr.chunk_offset == 0 {
        return;
    }

    let (back, len) = Header::decode(&buf[..n]).unwrap();
    // Without the chunk flag the offset isn't on the wire.
    let want = if hdr.is_chunk() { hdr } else { Header { chunk_offset: 0, ..hdr } };
    assert_eq!(back, want);
    assert_eq!(len, n);
});
