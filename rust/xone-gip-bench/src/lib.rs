//! Bindings to the frozen C code, for the benchmarks.
#![allow(missing_docs)]

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct RefHeader {
    pub command: u8,
    pub options: u8,
    pub sequence: u8,
    pub packet_length: u32,
    pub chunk_offset: u32,
}

pub type FrameCb = extern "C" fn(ctx: *mut core::ffi::c_void, hdr: *const RefHeader, off: usize);

/// `struct ref_mtnet_client` from tests/fuzz/mtnet_activity_ref.h.
#[repr(C)]
pub struct RefMtnetClient {
    pub last_input: core::ffi::c_ulong,
    pub idle_off: bool,
    pub last_report: [u8; 64],
    pub last_report_len: u8,
}

extern "C" {
    pub fn ref_mtnet_note_input(client: *mut RefMtnetClient, p: *const u8, len: u32);
    pub fn ref_gip_get_header_length(hdr: *mut RefHeader) -> i32;
    pub fn ref_gip_encode_header(hdr: *mut RefHeader, buf: *mut u8);
    pub fn ref_gip_decode_header(hdr: *mut RefHeader, data: *mut u8, len: i32) -> i32;
    pub fn ref_gip_split_buffer(
        data: *mut core::ffi::c_void,
        len: i32,
        cb: FrameCb,
        ctx: *mut core::ffi::c_void,
    ) -> i32;
}
