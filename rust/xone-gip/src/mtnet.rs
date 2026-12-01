// SPDX-License-Identifier: GPL-2.0-or-later
//! xonedo only (`mtnet` feature): decides whether a received buffer shows the
//! user doing something, for `xone_mtnet`'s idle poweroff.
//!
//! Controllers keep sending input reports while untouched, with timestamps
//! that change every time and sticks that wander a little. So a gamepad
//! report counts only for a button, or a trigger or stick moved past a
//! deadzone from where it was at the last activity; the rest of the report
//! is ignored. Other input reports count when anything changes. The Guide
//! button (a virtual key) and headset audio count as they come.
//!
//! This replaces `mtnet_note_input()` and `mtnet_gamepad_active()` in
//! `transport/mtnet.c`, which had their own header parser. The comparison
//! rules are unchanged. What changed, now that packets are found with
//! [`crate::Frames`] like the bus does:
//! * every packet of a buffer is looked at, not only the first;
//! * a report is the packet's payload (its `packet_length` bytes), not the
//!   rest of the buffer;
//! * packets count by the same rules the bus dispatches them: virtual key and
//!   audio samples only as core (internal) packets, input only as a non-core,
//!   unchunked packet;
//! * the packets before a malformed one still count; the bus rejects the
//!   whole buffer, but the user did press something.

use crate::header::OPT_INTERNAL;
use crate::Frames;

const CMD_VIRTUAL_KEY: u8 = 0x07;
const CMD_INPUT: u8 = 0x20;
const CMD_AUDIO_SAMPLES: u8 = 0x60;

/// Bytes of a report kept for comparison.
pub const REPORT_MAX: usize = 64;

/// Gamepad input: buttons, two triggers and four stick axes, 2 bytes each.
const GAMEPAD_INPUT_LEN: usize = 14;
/// How far a stick (-32768..32767) must move from the reference to count.
const STICK_DEADZONE: i32 = 3000;
/// How far a trigger (0..1023) must move from the reference to count.
const TRIGGER_DEADZONE: i32 = 100;

/// Per-controller state, owned by C (embedded in `struct mtnet_client`) and
/// passed in on every call. All zeros is the initial state. Exported to C as
/// `struct xg_idle_state`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdleState {
    /// The input report at the last activity (the reference).
    /// [`REPORT_MAX`] bytes, spelled out so the C header needs no constant.
    pub last_report: [u8; 64],
    /// Length of `last_report`; 0 before the first report.
    pub last_report_len: u8,
}

const _: () = assert!(REPORT_MAX == 64 && REPORT_MAX <= u8::MAX as usize);

impl Default for IdleState {
    fn default() -> Self {
        IdleState {
            last_report: [0; REPORT_MAX],
            last_report_len: 0,
        }
    }
}

/// Looks at every GIP packet in `buf` (one decrypted radio frame) and returns
/// true if any shows user activity. Updates the reference report in `state`.
#[inline]
pub fn note_input(state: &mut IdleState, buf: &[u8]) -> bool {
    let mut active = false;

    for frame in Frames::new(buf).map_while(Result::ok) {
        let hdr = frame.header;
        let internal = hdr.options & OPT_INTERNAL != 0;
        let start = frame.payload_offset as usize;
        let Some(payload) = buf.get(start..start + frame.payload_length as usize) else {
            break;
        };

        match hdr.command {
            CMD_VIRTUAL_KEY | CMD_AUDIO_SAMPLES if internal => active = true,
            CMD_INPUT if !internal && !hdr.is_chunk() => active |= report_changed(state, payload),
            _ => {}
        }
    }

    active
}

/// Compares an input report with the reference and moves the reference when
/// it shows activity, so slow drift can't add up.
fn report_changed(state: &mut IdleState, report: &[u8]) -> bool {
    let n = report.len().min(REPORT_MAX);
    let (Some(body), Some(dst)) = (report.get(..n), state.last_report.get_mut(..n)) else {
        return false;
    };

    // The first report, or one with a new layout, only sets the reference: an
    // untouched controller can send its first one long after connecting.
    if n != usize::from(state.last_report_len) {
        dst.copy_from_slice(body);
        state.last_report_len = n as u8;
        return false;
    }

    let active = if n >= GAMEPAD_INPUT_LEN {
        gamepad_active(body, dst)
    } else {
        body != &*dst
    };

    if active {
        dst.copy_from_slice(body);
    }

    active
}

fn le16(b: &[u8], off: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*b.get(off)?, *b.get(off + 1)?]))
}

fn axis_moved(a: &[u8], b: &[u8], off: usize, stick: bool) -> bool {
    let (Some(x), Some(y)) = (le16(a, off), le16(b, off)) else {
        return false;
    };

    if stick {
        (i32::from(x as i16) - i32::from(y as i16)).abs() > STICK_DEADZONE
    } else {
        (i32::from(x) - i32::from(y)).abs() > TRIGGER_DEADZONE
    }
}

/// True if a gamepad input report shows the user doing something since
/// `reference`. Both have the same length, at least [`GAMEPAD_INPUT_LEN`].
fn gamepad_active(report: &[u8], reference: &[u8]) -> bool {
    let len = report.len();

    if le16(report, 0) != le16(reference, 0) {
        return true;
    }

    // Triggers at 2 and 4, sticks at 6..14.
    if (2..GAMEPAD_INPUT_LEN)
        .step_by(2)
        .any(|off| axis_moved(report, reference, off, off >= 6))
    {
        return true;
    }

    // Elite paddles (14 or 18) and the share button (18 or 26 from the end).
    // Offsets count from the start of the compared bytes, at most REPORT_MAX.
    let extras = [Some(14), Some(18), len.checked_sub(18), len.checked_sub(26)];
    extras
        .into_iter()
        .flatten()
        .any(|off| off >= GAMEPAD_INPUT_LEN && off < len && report.get(off) != reference.get(off))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::header::{Header, OPT_CHUNK};

    fn pkt(command: u8, options: u8, payload: &[u8]) -> Vec<u8> {
        let hdr = Header {
            command,
            options,
            sequence: 1,
            packet_length: payload.len() as u32,
            chunk_offset: 0,
        };
        let mut buf = vec![0u8; hdr.len()];
        hdr.encode(&mut buf).unwrap();
        buf.extend_from_slice(payload);
        buf
    }

    fn gamepad(buttons: u16, trig_l: u16, stick_lx: i16) -> Vec<u8> {
        let mut r = vec![0u8; 18];
        r[0..2].copy_from_slice(&buttons.to_le_bytes());
        r[2..4].copy_from_slice(&trig_l.to_le_bytes());
        r[6..8].copy_from_slice(&stick_lx.to_le_bytes());
        r
    }

    #[test]
    fn first_report_only_sets_reference() {
        let mut st = IdleState::default();
        assert!(!note_input(
            &mut st,
            &pkt(CMD_INPUT, 0, &gamepad(0x10, 0, 0))
        ));
        assert_eq!(st.last_report_len, 18);
    }

    #[test]
    fn buttons_count_noise_does_not() {
        let mut st = IdleState::default();
        note_input(&mut st, &pkt(CMD_INPUT, 0, &gamepad(0, 0, 0)));
        // Stick drift and a small trigger wobble: idle.
        assert!(!note_input(
            &mut st,
            &pkt(CMD_INPUT, 0, &gamepad(0, 50, 2500))
        ));
        // Past the deadzones: active.
        assert!(note_input(
            &mut st,
            &pkt(CMD_INPUT, 0, &gamepad(0, 0, -3500))
        ));
        assert!(note_input(
            &mut st,
            &pkt(CMD_INPUT, 0, &gamepad(0x10, 0, -3500))
        ));
        // Same as the new reference: idle.
        assert!(!note_input(
            &mut st,
            &pkt(CMD_INPUT, 0, &gamepad(0x10, 0, -3500))
        ));
    }

    #[test]
    fn drift_does_not_add_up() {
        let mut st = IdleState::default();
        note_input(&mut st, &pkt(CMD_INPUT, 0, &gamepad(0, 0, 0)));
        for x in [1000, 2000, 2900] {
            assert!(!note_input(&mut st, &pkt(CMD_INPUT, 0, &gamepad(0, 0, x))));
        }
        assert!(note_input(
            &mut st,
            &pkt(CMD_INPUT, 0, &gamepad(0, 0, 3100))
        ));
    }

    #[test]
    fn short_reports_compare_whole() {
        let mut st = IdleState::default();
        note_input(&mut st, &pkt(CMD_INPUT, 0, &[1, 2, 3]));
        assert!(!note_input(&mut st, &pkt(CMD_INPUT, 0, &[1, 2, 3])));
        assert!(note_input(&mut st, &pkt(CMD_INPUT, 0, &[1, 2, 4])));
    }

    #[test]
    fn guide_and_audio_count_as_core_packets_only() {
        let mut st = IdleState::default();
        assert!(note_input(
            &mut st,
            &pkt(CMD_VIRTUAL_KEY, OPT_INTERNAL, &[1, 0x5b])
        ));
        assert!(note_input(
            &mut st,
            &pkt(CMD_AUDIO_SAMPLES, OPT_INTERNAL, &[0; 8])
        ));
        assert!(!note_input(&mut st, &pkt(CMD_VIRTUAL_KEY, 0, &[1, 0x5b])));
        // Input marked internal isn't input.
        assert!(!note_input(&mut st, &pkt(CMD_INPUT, OPT_INTERNAL, &[1])));
        assert!(!note_input(&mut st, &pkt(CMD_INPUT, OPT_INTERNAL, &[2])));
    }

    #[test]
    fn every_packet_of_a_buffer_counts() {
        let mut st = IdleState::default();
        // A status packet first, then the Guide button: the old code only
        // looked at the first packet and missed it.
        let mut buf = pkt(0x03, OPT_INTERNAL, &[0x80, 0, 0, 0]);
        buf.extend(pkt(CMD_VIRTUAL_KEY, OPT_INTERNAL, &[1, 0x5b]));
        assert!(note_input(&mut st, &buf));
    }

    #[test]
    fn report_is_the_payload_not_the_rest_of_the_buffer() {
        let mut st = IdleState::default();
        let mut buf = pkt(CMD_INPUT, 0, &gamepad(0, 0, 0));
        buf.extend(pkt(0x03, OPT_INTERNAL, &[0x80, 0, 0, 0]));
        note_input(&mut st, &buf);
        assert_eq!(st.last_report_len, 18);
    }

    #[test]
    fn chunked_and_malformed() {
        let mut st = IdleState::default();
        assert!(!note_input(&mut st, &pkt(CMD_INPUT, OPT_CHUNK, &[1, 2])));
        // Guide press followed by garbage that runs past the end.
        let mut buf = pkt(CMD_VIRTUAL_KEY, OPT_INTERNAL, &[1, 0x5b]);
        buf.extend_from_slice(&[0x20, 0x00, 0x01, 0x7f]);
        assert!(note_input(&mut st, &buf));
        assert!(!note_input(&mut st, &[]));
    }

    #[test]
    fn long_reports_are_clamped() {
        let mut st = IdleState::default();
        let mut r = vec![0u8; 100];
        note_input(&mut st, &pkt(CMD_INPUT, 0, &r));
        assert_eq!(st.last_report_len as usize, REPORT_MAX);
        // A change past the kept bytes is not seen.
        r[90] = 1;
        assert!(!note_input(&mut st, &pkt(CMD_INPUT, 0, &r)));
    }
}
