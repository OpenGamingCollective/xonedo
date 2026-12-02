// SPDX-License-Identifier: GPL-2.0-or-later
//! Transport-agnostic Gaming Input Protocol (GIP) codec.
//!
//! The crate turns raw bytes from any transport (wired USB, `xone_dongle`,
//! `xone_mtnet`) into GIP headers and frames, and encodes headers for sending.
//! It never allocates, keeps no global state, takes no locks and keeps no
//! pointer after a call returns: the C side owns every buffer and calls in with
//! whatever lock it already holds.
//!
//! Behavior matches the C code it replaces (`bus/protocol.c` on master)
//! byte for byte, quirks included, so the two can be fuzzed against each
//! other. Each quirk is documented where it lives. The one deliberate
//! difference: chunked headers always carry their offset, see
//! [`Header::unpadded_len`].
//!
//! The kernel build compiles this crate to a single object and fails if that
//! object references anything outside a short allowlist (see
//! `rust/check-symbols.sh`), so any panic path left in the code is a build
//! error, not a runtime one.

#![cfg_attr(not(any(test, feature = "std")), no_std)]
#![forbid(unsafe_op_in_unsafe_fn)]
#![deny(missing_docs)]
// Tests may index and unwrap; the shipped code may not.
#![cfg_attr(
    not(test),
    deny(
        clippy::indexing_slicing,
        clippy::panic,
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::unreachable
    )
)]
// `u32::is_multiple_of` needs rustc 1.87; `% 2` works everywhere.
#![allow(clippy::manual_is_multiple_of)]

pub mod chunk;
pub mod errno;
pub mod ffi;
pub mod frame;
pub mod header;
#[cfg(feature = "mtnet")]
pub mod mtnet;
pub mod varint;

pub use chunk::Chunk;
pub use frame::{next_frame, Frame, Frames};
pub use header::Header;
