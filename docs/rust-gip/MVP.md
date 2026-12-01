# xone-gip (Rust) experiment: first slice, results

Follows [PHASE1.md](PHASE1.md). Decisions taken there: the planned slice and C interface, **no C fallback (fail
fast)**, behavior identical to the old C code including its quirks.

## What moved to Rust

`rust/xone-gip` now does what these did in `bus/protocol.c`:

| Old C | Rust | C entry point |
|---|---|---|
| `gip_encode_varint`, `gip_decode_varint` | `varint::{encode, decode}` | — |
| `gip_get_actual_header_length`, `gip_get_header_length` | `Header::{unpadded_len, len}` | `xg_header_len()` |
| `gip_encode_header` | `Header::encode` | `xg_header_encode()` |
| `gip_decode_header` | `Header::decode` | `xg_header_decode()` |
| frame loop of `gip_process_buffer` | `next_frame`, `Frames` | `xg_next_frame()` |

`struct gip_header` is gone: C uses the generated `struct xg_header` directly, so no header is copied between
the two languages. The callers are `gip_send_pkt_simple`, `gip_copy_audio_samples`, `gip_make_audio_config` and
`gip_process_buffer`.

## Build integration (fail fast)

* `Kbuild` links `rust/xone_gip_rs.o` into `xone_gip.ko`. `rust/Kbuild.rust` builds it with `rustc` (no cargo,
  offline), for `x86_64-unknown-none`, with flags taken from the kernel config:
  `-Zretpoline-external-thunk` (`CONFIG_[MITIGATION_]RETPOLINE`), `-Zfunction-return=thunk-extern`
  (`CONFIG_[MITIGATION_]RETHUNK`), `-Zpatchable-function-entry=N,N` (`CONFIG_CALL_PADDING`),
  `-Zcf-protection=branch` (`CONFIG_X86_KERNEL_IBT`), and always kernel code model, static relocations, no red zone,
  no SSE/AVX, frame pointers, `panic=abort`.
* After rustc: `rust/check-symbols.sh` (undefined symbols must be `__x86_return_thunk`, `__x86_indirect_thunk_*`
  or `mem*`, so a panic path fails the build), then the kernel's own objtool (`--rethunk --sls --Werror ...`),
  which adds `.return_sites` so the kernel patches the returns like those of C code.
* No rustc, or no `x86_64-unknown-none` target → the build stops with instructions
  (`rust/check-toolchain.sh`). Other architectures stop with a clear message too.
* DKMS: `install.sh` finds the real rustc of the user who ran `sudo` (not the rustup proxy, which only works for
  its owner) and puts `XONE_RUSTC=<path>` on the `MAKE` line of `dkms.conf`.
* CI: every build job installs the target. The Docker build path (kernels built with a newer GCC) mounts the
  host's Rust toolchain. New `rust` job: fmt, clippy, unit tests, generated header up to date, cargo-fuzz.
  `fuzz_codec_diff` joins the fuzz matrix.

Checked locally against Ubuntu mainline headers 6.5, 6.8 (GCC 13, `-Werror`), 6.12 and 6.18 (GCC 14): all modules
build, and objtool passes on the Rust object.

## Results (same container as the PHASE1 baseline: 4 vCPU, 6.18.66 headers, GCC 14, rustc 1.97)

| Metric | master (C) | rust-gip-experiment | Target | |
|---|---|---|---|---|
| `xone_gip.ko` text | 37,302 B | 38,372 B (**+1,070**) | ≤ +1 KB | missed by 70 B |
| Rust object text | — | 1,616 B (1,279 B at `-Copt-level=z`) | | |
| `bus/protocol.o` text | 14,394 B | 13,846 B | | |
| Stack, `gip_process_buffer` | 104 B | 88 B | ≤ 104 B | ✓ |
| Stack, `gip_send_pkt_simple` | 112 B | 112 B | | ✓ |
| Stack, `gip_send_audio_samples` | 160 B | 176 B | | +16 B (the `WARN_ON_ONCE`) |
| Stack, deepest Rust function | — | 8 B (`xg_next_frame`) | ≤ 64 B | ✓ |
| Clean build, 9 modules (3 runs each, alternated) | 5.87–5.99 s | 5.85–5.91 s | ≤ +3 s | ✓ no measurable change |
| Rebuild after editing one `.rs` file | — | 1.2 s | | |
| `cargo test` after editing one `.rs` file | — | 0.2 s | < 2 s | ✓ |
| Header decode (criterion, via the C ABI) | 10.15 ns | 11.14 ns (+9.8 %) | ±10 % | ✓ (just) |
| Header encode | 13.66 ns | 14.19 ns (+3.9 %) | ±10 % | ✓ |
| Split a 3-packet buffer | 18.11 ns | 19.30 ns (+6.6 %) | ±10 % | ✓ |
| Panic-freedom check (`nm -u`) | — | only `__x86_return_thunk` | allowlist | ✓ |
| `fuzz_gip`, 60 s, empty corpus | 27.8k exec/s, 222 edges | 25.4k exec/s, 235 edges, no crashes | no crashes | ✓ |
| Differential fuzz (Rust vs frozen C) | — | 2 × 10 min (before and after the encode rewrite), 19.0M + 12.6M inputs, **0 differences** | 0 in 1 h | 20 min so far |
| cargo-fuzz `decode` / `round_trip`, 60 s each (final code) | — | 5.1M / 13.6M runs, 0 panics | 0 panics | ✓ |

Notes:

* The benchmarks call the C codec through a non-inlined function in another translation unit, and Rust through
  `extern "C"`, which is how the kernel calls it. Called from Rust directly (inlined), the Rust code is faster
  than C: 7.6 ns decode, 12.6 ns encode, 8.2 ns split. The C-ABI overhead is the pointer validation in `ffi.rs`.
* `fuzz_gip` is slower partly because the Rust part is now coverage-instrumented and built with overflow checks,
  and partly from measurement noise. It also finds more edges, because the Rust code has coverage now.
* The size target is missed by 70 B. Building the Rust object with `-Copt-level=s` would recover about 300 B.
  Decided: accept the miss and stay at `-O2`, which is what the kernel uses for its own C and Rust code. A later slice that moves more
  C into Rust should shrink `protocol.o` further.

## Found on the way

* **Old C bug, fixed in a follow-up commit:** a chunked header with `chunk_offset == 0` was counted as having
  no offset byte by `gip_get_header_length()` (and encoded without it), but `gip_decode_header()` always reads an
  offset byte on chunked packets. The host only sends such a header when it resends a transfer from offset 0 (the
  device acknowledged 0 bytes); the device then read the first payload byte as the offset. Chunked headers now
  always carry the offset (`Header::unpadded_len`). This is the one intended difference from the old C code;
  `fuzz_codec_diff` expects it and still checks every other byte.
* `make clean` (Kbuild) deletes every `*.o` in the tree, cargo's cache included. The top-level `make clean` now
  also removes the cargo build directories.

## Next candidates

1. `mtnet` feature: one classifier for `mtnet_note_input()` instead of its own header parser (it only looks at
   the first packet of a coalesced buffer and ignores the chunk flag).
2. Chunk reassembly arithmetic (`gip_process_pkt_chunked`, `gip_handle_chunk_acknowledge`,
   `gip_send_remaining_chunks`): Rust state in a C-allocated struct, actions returned to C.
3. Identify-packet parsing: Rust checks offsets and returns them; C keeps the allocations.
4. aarch64 (`aarch64-unknown-none-softfloat` plus the kernel's branch protection flags).
