//! Header decode, header encode and buffer splitting: Rust (native API and
//! the C ABI the kernel calls) against the C code it replaced.
use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use xone_gip::ffi::{xg_header_decode, xg_header_encode, xg_mtnet_note_input, xg_next_frame};
use xone_gip::mtnet::IdleState;
use xone_gip::{Frame, Frames, Header};
use xone_gip_bench::*;

/// A gamepad input report as it arrives from the dongle: 4-byte header and
/// an 18-byte payload.
const INPUT: [u8; 22] = [
    0x20, 0x00, 0x2a, 0x12, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x01, 0xf0, 0xfe,
    0x22, 0x03, 0x00, 0x80, 0x00, 0x00,
];

/// Three packets in one buffer: input, a chunked identify piece, a status.
fn coalesced() -> Vec<u8> {
    let mut buf = INPUT.to_vec();
    buf.extend_from_slice(&[0x04, 0xa1, 0x07, 0xba, 0x00, 0x3a]);
    buf.extend_from_slice(&[0u8; 58]);
    buf.extend_from_slice(&[0x03, 0x21, 0x08, 0x04, 0x8e, 0x00, 0x00, 0x00]);
    buf
}

const CHUNK_HDR: Header = Header {
    command: 0x04,
    options: 0xf1,
    sequence: 7,
    packet_length: 58,
    chunk_offset: 0x100,
};

extern "C" fn count(ctx: *mut core::ffi::c_void, _: *const RefHeader, _: usize) {
    unsafe { *(ctx as *mut usize) += 1 };
}

fn decode(c: &mut Criterion) {
    let mut g = c.benchmark_group("decode_header");
    g.bench_function("c", |b| {
        let mut data = INPUT;
        b.iter(|| {
            let mut hdr = RefHeader::default();
            let n = unsafe {
                ref_gip_decode_header(&mut hdr, black_box(data.as_mut_ptr()), data.len() as i32)
            };
            black_box((hdr, n))
        })
    });
    g.bench_function("rust", |b| {
        b.iter(|| black_box(Header::decode(black_box(&INPUT))))
    });
    g.bench_function("rust_ffi", |b| {
        b.iter(|| {
            let mut hdr = Header::default();
            let n = unsafe { xg_header_decode(black_box(INPUT.as_ptr()), INPUT.len(), &mut hdr) };
            black_box((hdr, n))
        })
    });
    g.finish();
}

fn encode(c: &mut Criterion) {
    let mut g = c.benchmark_group("encode_header");
    g.bench_function("c", |b| {
        let mut buf = [0u8; 16];
        b.iter(|| {
            let mut hdr = RefHeader {
                command: CHUNK_HDR.command,
                options: CHUNK_HDR.options,
                sequence: CHUNK_HDR.sequence,
                packet_length: CHUNK_HDR.packet_length,
                chunk_offset: CHUNK_HDR.chunk_offset,
            };
            let hdr = black_box(&mut hdr);
            let n = unsafe { ref_gip_get_header_length(hdr) };
            unsafe { ref_gip_encode_header(hdr, buf.as_mut_ptr()) };
            black_box((buf, n))
        })
    });
    g.bench_function("rust", |b| {
        let mut buf = [0u8; 16];
        b.iter(|| {
            let n = black_box(&CHUNK_HDR).encode(&mut buf);
            black_box((buf, n))
        })
    });
    g.bench_function("rust_ffi", |b| {
        let mut buf = [0u8; 16];
        b.iter(|| {
            let n = unsafe { xg_header_encode(black_box(&CHUNK_HDR), buf.as_mut_ptr(), buf.len()) };
            black_box((buf, n))
        })
    });
    g.finish();
}

fn split(c: &mut Criterion) {
    let buf = coalesced();
    let mut g = c.benchmark_group("split_3_packets");
    g.bench_function("c", |b| {
        let mut data = buf.clone();
        b.iter(|| {
            let mut n = 0usize;
            let ret = unsafe {
                ref_gip_split_buffer(
                    black_box(data.as_mut_ptr().cast()),
                    data.len() as i32,
                    count,
                    (&mut n as *mut usize).cast(),
                )
            };
            black_box((n, ret))
        })
    });
    g.bench_function("rust", |b| {
        b.iter(|| black_box(Frames::new(black_box(&buf)).filter(|f| f.is_ok()).count()))
    });
    g.bench_function("rust_ffi", |b| {
        b.iter(|| {
            let mut cursor = 0usize;
            let mut frame = Frame::default();
            let mut n = 0usize;
            while unsafe {
                xg_next_frame(black_box(buf.as_ptr()), buf.len(), &mut cursor, &mut frame)
            } > 0
            {
                n += 1;
            }
            black_box(n)
        })
    });
    g.finish();
}

/// xone_mtnet idle tracking on an untouched gamepad's report (the common
/// case: compared, found idle). Same report each time, so the state stays put.
fn mtnet(c: &mut Criterion) {
    let mut g = c.benchmark_group("mtnet_note_input");
    g.bench_function("c", |b| {
        let mut client = RefMtnetClient {
            last_input: 0,
            idle_off: false,
            last_report: [0; 64],
            last_report_len: 0,
        };
        unsafe { ref_mtnet_note_input(&mut client, INPUT.as_ptr(), INPUT.len() as u32) };
        b.iter(|| {
            unsafe {
                ref_mtnet_note_input(&mut client, black_box(INPUT.as_ptr()), INPUT.len() as u32)
            };
            black_box(client.last_input)
        })
    });
    g.bench_function("rust_ffi", |b| {
        let mut state = IdleState::default();
        unsafe { xg_mtnet_note_input(&mut state, INPUT.as_ptr(), INPUT.len()) };
        b.iter(|| unsafe {
            black_box(xg_mtnet_note_input(
                &mut state,
                black_box(INPUT.as_ptr()),
                INPUT.len(),
            ))
        })
    });
    g.finish();
}

criterion_group!(benches, decode, encode, split, mtnet);
criterion_main!(benches);
