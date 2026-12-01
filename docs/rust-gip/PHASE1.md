# xone-gip (Rust) experiment: Phase 1 audit, baseline, MVP plan

Branch: `rust-gip-experiment` (from `master` @ 8624e45). Status: **plan only, nothing implemented.**

## 1. Audit

### 1.1 Module map

| Module (Kbuild) | Files | Lines | Role |
|---|---|---|---|
| `xone_gip` | `bus/protocol.c` | 1790 | GIP wire format + per-client state machine (mixed: pure parsing **and** kernel calls) |
| | `bus/bus.c` | 415 | Linux bus/device model, sysfs, workqueues: **stays C** |
| | `auth/auth.c` | 665 | Auth handshake state machine (v1 RSA / v2 ECDH), packet framing |
| | `auth/crypto.c` | 251 | Kernel crypto API (shash, akcipher, kpp): **stays C** |
| | `driver/common.c` | 222 | power_supply, LED class, input_dev helpers: **stays C** |
| `xone_dongle` | `transport/dongle.c`, `mt76.c` | 3659 | USB + MT76 firmware transport: **stays C** |
| `xone_mtnet` | `transport/mtnet.c` | 1855 | xonedo-only: 802.11 monitor transport, CCMP, idle poweroff, WoW: **stays C** (one pure helper is a candidate) |
| `xone_gip_*` | `driver/*.c` | ~2100 | input/ALSA drivers that parse device reports: **stay C**; report decoders are later candidates |

### 1.2 Pure protocol logic in `bus/protocol.c` (candidates for xone-gip)

No kernel calls, or only `le16_to_cpu` / `memcpy`:

| Function(s) | Lines | Notes |
|---|---|---|
| `gip_encode_varint` / `gip_decode_varint` | 230–261 | LEB128-style, max 4 bytes (28 bits) |
| `gip_get_actual_header_length`, `gip_get_header_length`, `gip_encode_header`, `gip_decode_header` | 263–330 | Header codec, including the "pad to even length" trick |
| Frame splitting loop in `gip_process_buffer` | 1765–1789 | Splits one transport buffer into packets. Only `gip_get_client` and `gip_process_pkt` are kernel-side |
| `gip_parse_info_element`, `gip_parse_classes`, other `gip_parse_*` | 879–1121 | Identify-packet TLV parsing (uses `kzalloc` today; Rust would only check offsets and return them) |
| Chunk reassembly math in `gip_process_pkt_chunked`, `gip_handle_chunk_acknowledge`, `gip_send_remaining_chunks`, `gip_acknowledge_pkt` | 1123–1190, 1678–1737, 465–489 | Offsets, remaining counts and ack contents are pure. The buffers, spinlock and `kfree` stay in C |
| Fixed-layout packets: announce, status (battery bits), virtual key, audio control/format/volume, serial number, LED, power | 113–228, handlers | Validate, decode to a struct, return an "event"; C runs the driver callback under `drv_lock` |
| `gip_make_audio_config` | 846–877 | Pure arithmetic over a format table |

Mixed with kernel code, so it stays in C (or becomes a thin C shell): `gip_send_pkt_simple` (spinlock, `adap->ops->get_buffer/submit_buffer`), every `down_trylock(&client->drv_lock)` callback dispatch, `gip_add_client`/`gip_remove_client`, `dev_dbg`.

`auth/auth.c`: packet framing (`gip_auth_header_*`, big-endian lengths, the trailer) and the handshake command sequence are pure. The transcript hash, PRF, RSA and ECDH call the kernel crypto API. A later phase could move the state machine and framing to Rust and emit actions like "compute PRF over these bytes".

### 1.3 Shared with upstream xone vs xonedo-only

Not checked against upstream (this session can only reach this repository). Going by the code structure and copyright headers:

* **Shared GIP core** (the default for xone-gip): everything in `bus/protocol.c` and `auth/auth.c`. Transports feed it with one call, `gip_process_buffer(adap, data, len)`, from `transport/dongle.c:819` and `transport/mtnet.c:828`. The C ABI should keep that "bytes in" shape so wired USB / upstream `xone_dongle` can use the same entry point.
* **xonedo-only** (behind the `mtnet` cargo feature): `transport/mtnet.c:713` `mtnet_note_input()` and `mtnet_gamepad_active()` contain a **second, hand-rolled GIP header parser** that classifies packets as user activity for `idle_poweroff`. It only looks at the first packet of a coalesced buffer and ignores the chunk flag. This is the best xonedo-specific candidate: one parser, plus `xg_activity_classify()` behind `features = ["mtnet"]`. WoW, beacons, CCMP and suspend stay C.
* To do before splitting the crate into its own repository: diff `bus/protocol.c` against upstream xone to confirm which features (for example the extended serial-number command) are fork-specific.

### 1.4 Issues found while auditing (keep in mind for byte-compatibility)

1. `gip_decode_varint` returns `i + 1` even when the input is truncated, or when all 4 bytes have the continuation bit. A fifth continuation byte is silently accepted. The outer check `len < hdr_len + packet_length` keeps this memory-safe (the comparison is unsigned), but the meaning is loose. The Rust port must copy this behavior exactly in the MVP (for differential fuzzing). Tightening it is a separate, explicit change.
2. `gip_process_buffer` ignores 1–3 trailing bytes (`while (len > GIP_HDR_MIN_LENGTH)`).
3. `gip_parse_classes` treats `classes_offset == 0` as a real offset (reads `data[0]`), while every other `gip_parse_*` treats 0 as "not present".
4. The mtnet activity parser is a separate copy of the header parser (see 1.3).

## 2. Baseline (measured on master, 2026-12-01)

Environment: 4 vCPU container, headers for Ubuntu mainline 6.18.66 (`CONFIG_RUST=y`, rustc 1.93.1; kernel built with GCC 15), modules built with GCC 14.

| Metric | Baseline (C, master) | How |
|---|---|---|
| Clean build, all 9 modules, `-j4` | **5.2–5.4 s** | `make -C $KDIR M=$PWD CC=gcc-14 modules`, 2 runs |
| `xone_gip.ko` text / data | **37,302 / 5,784 B** | `size` (the 1.4 MB file size is mostly debug info, so compare `size`, not `ls`) |
| `bus/protocol.o` text / data | **14,394 / 2,711 B** | `size` |
| `xone_mtnet.ko` text | 29,846 B | `size` |
| Largest stack frames, protocol path | `gip_dispatch_pkt` 128, `gip_send_pkt_simple` 112, `gip_process_buffer` 104 B | `scripts/checkstack.pl x86_64` |
| Largest stack frame, module-wide | `gip_auth_exchange_rsa` 352 B | same |
| Fuzz throughput (`tests/fuzz/fuzz_gip`, ASan+UBSan, whole parser) | **27.8k exec/s**, 222 edges, 1,378 features in 60 s, no crashes | `-max_total_time=60 -max_len=4096` |
| Test turnaround | build 5.3 s + `rmmod`/`insmod` + a paired controller | — |

Still to measure before the hybrid run: a userspace C microbenchmark (`-O2`, same `kshim.h`) of `gip_decode_header` and of the frame-split loop, so criterion has a like-for-like C number to compare against.

### Proposed pass criteria for the hybrid branch

| Area | Pass |
|---|---|
| Correctness | Differential fuzz (C decoder vs Rust decoder over the same input) finds **0 differences in 1 h**. `cargo fuzz` finds 0 panics in 1 h. The existing `fuzz_gip` still passes |
| Panic-freedom | `nm -u xone_gip_rs.o` lists only allowed symbols (`__x86_return_thunk`, `__x86_indirect_thunk_*`, `mem{cpy,set,move,cmp}`). Any `core::panicking::*` reference fails the build |
| Test turnaround | `cargo test` incremental < 2 s, no hardware needed |
| Size | `xone_gip.ko` text grows by **≤ 1 KB** for the MVP |
| Stack | No Rust frame > 64 B. `gip_process_buffer` frame ≤ 104 B |
| Latency | Rust header decode / frame split within ±10 % of the C microbenchmark |
| Build | Clean build adds ≤ 3 s. **DKMS without rustc still builds** (C fallback) |

## 3. Toolchain findings (probed in this container)

* `rustc 1.97` stable + `x86_64-unknown-none` target, with `-C panic=abort -C code-model=kernel -C relocation-model=static -C target-feature=-mmx,-sse,-sse2,+soft-float -C no-redzone=yes -C codegen-units=1 --emit=obj` gives **one relocatable `.o`** (145 B for a varint probe). Do not use `--crate-type staticlib`: it bundles libcore and compiler_builtins (7–10 MB archive), which Kbuild can't link into a module cleanly.
* The kernel is built with `CONFIG_MITIGATION_RETPOLINE=y` and `CONFIG_MITIGATION_RETHUNK=y`. Plain rustc output uses bare `ret`, which objtool flags. With `RUSTC_BOOTSTRAP=1 -Zfunction-return=thunk-extern -Zretpoline-external-thunk`, the object's only undefined symbol is `__x86_return_thunk` (provided by the kernel). The kernel's own Rust support uses the same flags. rustc rejects them against the prebuilt libcore (ABI mismatch). That doesn't matter if the panic-freedom check guarantees no libcore code is linked. Otherwise use `-Zbuild-std=core` (needs `rust-src`).
* `CONFIG_CALL_PADDING=y`: mirror the kernel's `-Zpatchable-function-entry`. On a `CONFIG_RUST=y` kernel, the cleanest source of truth for all of these flags is the kernel's own `KBUILD_RUSTFLAGS`. Keep a hand-written list for kernels without Rust support.
* No `cbindgen` or `cargo-fuzz` installed. Plan: commit the generated header so DKMS users never need cbindgen, and have CI check it is up to date.
* Rejected alternative: building through the kernel's in-tree Rust support (`CONFIG_RUST`). It locks us to the exact rustc that built the kernel (1.93.1 here), only works on Rust-enabled kernels, and mixing C and Rust objects in one out-of-tree module isn't supported there.

## 4. MVP vertical slice (to be approved)

**Port the header codec and the frame splitter**: `gip_{en,de}code_varint`, `gip_{en,de}code_header`, `gip_get_header_length`, and the loop in `gip_process_buffer`. Why this slice:

* It runs on every packet from every transport (wired, `xone_dongle`, `xone_mtnet`), so it is shared with upstream and latency matters.
* It is pure, needs no allocation and no locks, and is already covered by `fuzz_gip`, so we can fuzz C against Rust directly.
* It fixes nothing by itself, but it gives `mtnet_note_input` one parser to reuse in step 2 (`mtnet` feature).

Layout:

```
rust/xone-gip/
  Cargo.toml          # [lib] crate-type = ["rlib"]; no [dependencies]; features: default = [], mtnet = []
  src/lib.rs          # #![no_std], #![forbid(unsafe_op_in_unsafe_fn)], clippy deny indexing_slicing/panic/unwrap
  src/varint.rs, src/header.rs, src/frame.rs   # safe core, slices only
  src/ffi.rs          # the only unsafe: raw ptr -> slice, #[unsafe(no_mangle)] extern "C"
  include/xone_gip.h  # cbindgen output, committed
  tests/              # cargo test: golden vectors taken from the C code
  fuzz/               # cargo-fuzz targets + C/Rust differential target (links bus/protocol.c via cc in a dev build)
  benches/            # criterion (dev-dependency only)
rust/Kbuild.rust      # rule: rustc --emit=obj -> rust/xone_gip_rs.o, nm -u allowlist check
```

C ABI (cbindgen output):

```c
struct xg_header {            /* identical layout to struct gip_header; BUILD_BUG_ON in C */
	uint8_t  command, options, sequence;
	uint32_t packet_length, chunk_offset;
};
struct xg_frame {
	struct xg_header hdr;
	uint32_t payload_off, payload_len;
	uint8_t  client_id;           /* options & 0x0f */
};
/* >0 header length, <0 -errno. Never reads beyond len. */
int  xg_header_decode(const uint8_t *buf, size_t len, struct xg_header *out);
int  xg_header_encode(const struct xg_header *h, uint8_t *buf, size_t cap); /* bytes or -ENOSPC */
size_t xg_header_len(const struct xg_header *h);
/* 1 = frame in *out, 0 = end of buffer, <0 = -EINVAL. Advances *cursor. */
int  xg_next_frame(const uint8_t *buf, size_t len, size_t *cursor, struct xg_frame *out);
```

Rules: Rust never allocates, owns no global or static state, takes no locks, and keeps no pointer after returning. C owns every buffer and calls Rust while holding whatever lock it already holds. Later phases add an opaque `struct xg_client_state` that C allocates (`XG_CLIENT_STATE_SIZE` exported as a constant) and an `xg_rx(state, frame, actions[], cap)` that returns a fixed array of tagged actions (`SEND_ACK`, `DISPATCH_INPUT{off,len}`, `CHUNK_ALLOC{total}`, `BATTERY{type,level}`, `REMOVE_CLIENT`, ...) for C to carry out.

Kbuild: `XONE_RUST ?= auto` (on if `rustc` and the target are present). When on, `xone_gip-y += rust/xone_gip_rs.o` and `-DXONE_GIP_RUST`, and `protocol.c` calls `xg_*`. When off, the C codec stays as it is. The C path is kept during the whole experiment, so DKMS can't break.

Done when: `make` (with and without Rust) builds every module against the 6.18 headers, `cargo test` passes, a 10-minute differential fuzz run finds no differences, the `nm -u` allowlist check passes, and the size, stack and latency numbers from §2 are recorded for both builds.
