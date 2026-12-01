// SPDX-License-Identifier: GPL-2.0-or-later
//! Arbitrary bytes through every decoding path, the mtnet idle classifier
//! included. Must never panic, and every frame must lie inside the buffer.
#![no_main]

use libfuzzer_sys::fuzz_target;
use xone_gip::mtnet::{note_input, IdleState};
use xone_gip::{Frames, Header};

fuzz_target!(|data: &[u8]| {
    for frame in Frames::new(data).flatten() {
        let end = frame.payload_offset as usize + frame.payload_length as usize;
        assert!(end <= data.len());
        assert_eq!(frame.client_id, frame.header.client_id());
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
