// SPDX-License-Identifier: GPL-2.0-or-later
//! Arbitrary bytes through every decoding path, the chunked-transfer checks
//! and the mtnet idle classifier included. Must never panic, every frame must
//! lie inside the buffer, and every chunk stored or sent inside its transfer.
#![no_main]

use libfuzzer_sys::fuzz_target;
use xone_gip::chunk::{Acknowledged, Received};
use xone_gip::mtnet::{note_input, IdleState};
use xone_gip::{Chunk, Frames, Header};

fuzz_target!(|data: &[u8]| {
    for frame in Frames::new(data).flatten() {
        let end = frame.payload_offset as usize + frame.payload_length as usize;
        assert!(end <= data.len());
        assert_eq!(frame.client_id, frame.header.client_id());
    }

    // The frames as one transfer: the first starts it, the rest are its
    // chunks, and each payload length doubles as an acknowledgment.
    let mut transfer = None;
    for frame in Frames::new(data).flatten() {
        let hdr = frame.header;
        let Some(chunk) = transfer else {
            transfer = Chunk::start(&hdr).ok();
            continue;
        };
        if let Ok(Received::Store | Received::StoreAndAcknowledge) =
            Chunk::receive(Some(&chunk), &hdr)
        {
            assert!(hdr.chunk_offset + hdr.packet_length <= chunk.length);
        }
        let acked = hdr.packet_length as u16;
        if Chunk::acknowledged(Some(&chunk), hdr.command, acked) == Acknowledged::SendMore {
            for sent in chunk.headers(u32::from(acked)) {
                assert!(sent.chunk_offset + sent.packet_length <= chunk.length);
                assert!(sent.packet_length > 0);
            }
        }
    }

    for off in 0..data.len() {
        let _ = Header::decode(&data[off..]);
    }

    // The same buffer twice: once to set the reference report, once to
    // compare with it.
    let mut state = IdleState::default();
    note_input(&mut state, data);
    note_input(&mut state, data);
    assert!(usize::from(state.last_report_len) <= state.last_report.len());
});
