# xone-gip (Rust) experiment: third slice, chunked transfers

Follows [MTNET.md](MTNET.md). Tracked in the fork's issue #30.

## What moved

Payloads longer than one packet (58 bytes) go in chunks: the first has `OPT_CHUNK_START` and the total length in
`chunk_offset`, the others their offset, and an empty chunk ends the transfer. The receiver acknowledges with
the length it has; the sender then sends up to 5 more chunks from there.

`rust/xone-gip/src/chunk.rs` now makes every decision of that, and C does what it says:

| Old C | Rust | C entry point | Returns |
|---|---|---|---|
| length check and flag clearing of `gip_init_chunk_buffer` | `Chunk::start` | `xg_chunk_start()` | the `struct xg_chunk` (first header + total length), or `-EINVAL` above 0xffff |
| checks of `gip_process_pkt_chunked` | `Chunk::receive` | `xg_chunk_receive()` | `IGNORE`, `STORE`, `STORE_AND_ACKNOWLEDGE`, `COMPLETE`, or `-EPROTO` / `-EALREADY` / `-EINVAL` |
| checks of `gip_handle_chunk_acknowledge` | `Chunk::acknowledged` | `xg_chunk_acknowledged()` | `IGNORE`, `SEND_MORE`, `DONE` |
| loop of `gip_send_remaining_chunks` | `Chunk::headers` (iterator) | `xg_chunk_headers()` | up to 5 headers to send |

C keeps the allocation, the lock (`chunk_in_lock`), the copy, the acknowledgment packet, the dispatch, the
sending, and the empty completion chunk. `struct gip_chunk_buffer` is now `{ struct xg_chunk info; u8 data[]; }`,
so C hands Rust the buffer's fixed part without copying.

No behavior change. The only visible difference: the three receive errors (no buffer, conflicting packet, buffer
too small) now log one message, `invalid chunk: <errno>`, instead of three.

Why it's worth having in Rust: every offset and length here comes from the device, and two of them index
into a kernel buffer (`memcpy` to `chunk_offset`, chunks sent from `buf->data + chunk_offset`). The C was
safe (varints are at most 28 bits, so the sums can't overflow), but now one function answers "does it fit",
the fuzzers check it, and the old C bug found in the first slice (offset 0 on chunked headers) was in this area.

## Checks

* Unit tests: 15 new (`src/chunk.rs`), 42 in all.
* New differential fuzzer `tests/fuzz/fuzz_chunk_diff` against `tests/fuzz/chunk_ref.c` (frozen C from
  8624e45): scripts of received chunks and acknowledgments on one transfer; compares errors, what is
  acknowledged, stored and dispatched, and every header sent. In the CI fuzz matrix.
* cargo-fuzz `decode` now also runs the frames as one transfer and asserts that every stored or sent chunk fits.
* Run on macOS with a random-input driver instead of libFuzzer (Apple's clang has none), ASan + UBSan:
  `fuzz_chunk_diff` 3M inputs, 0 differences; `fuzz_gip` (whole `protocol.c`) 2M inputs, clean.
  Mutation check: acknowledging the wrong last chunk, and sending 4 chunks instead of 5, are each caught.
* Note for host runs on macOS: its `EPROTO`/`EALREADY` are 100/37, the Rust code returns Linux's 71/114.
  Force the Linux values into the C reference (`-include` a header that redefines them) or the fuzzer reports
  a false difference.

## Not done yet

* Kernel build (Kbuild, objtool, `check-symbols.sh`) and the size/stack numbers: there's no Linux toolchain on
  the machine this was written on; CI builds it against all the kernels in the matrix.
* Coverage-guided `fuzz_chunk_diff` run (libFuzzer): CI does 2 minutes per push.
* Hardware: a chunked transfer in both directions on a real pad (the identify packet is usually longer than
  58 bytes, so a pad connecting at all should cover the receive path; check with `debug` logs).
