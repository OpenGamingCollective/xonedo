# Fuzzing

Userspace libFuzzer harnesses (ASan + UBSan) for the code that parses data a device sends over the air.

| Fuzzer | Code under test | What it feeds |
|---|---|---|
| `fuzz_gip` | `bus/protocol.c` (whole GIP parser: headers, chunking, identify, audio control, acks) | radio frames, host chunked sends, late driver binds; removed clients are freed at once (worst-case timing) |
| `fuzz_headset_capture` | `gip_headset_copy_capture()` from `driver/headset.c` | microphone packets of any length into ALSA buffers of any legal size |
| `fuzz_codec_diff` | `rust/xone-gip` (header codec, packet splitting) against `gip_codec_ref.c`, the frozen C code it replaced | any bytes; aborts on the first difference between the two |
| `fuzz_mtnet_diff` | `rust/xone-gip` `xone_mtnet` idle classifier against `mtnet_activity_ref.c`, the frozen C code it replaced | scripts of single-packet radio frames; aborts on the first difference |
| `fuzz_chunk_diff` | `rust/xone-gip` chunked transfers (start, receive, acknowledgment, chunks sent) against `chunk_ref.c`, the frozen C code it replaced | scripts of received chunks and acknowledgments on one transfer; aborts on the first difference |

`bus/protocol.c` calls the Rust protocol core, so the fuzzers that build it link `rust/xone-gip` as a host static library
(built by `cargo`, with libFuzzer coverage and Rust overflow checks on). The Rust crate also has its own
[cargo-fuzz](../../rust/xone-gip/fuzz) targets.

`kshim.h` stands in for the few kernel APIs used. `gip_free_client_info()` and the headset copy functions are
extracted from the real sources at build time (see `Makefile`), so the fuzzers test the shipped code.

```
make -C tests/fuzz CC=clang          # needs a clang with libFuzzer (Linux) and cargo
make -C tests/fuzz run FUZZ_TIME=600
make -C tests/fuzz run-diff FUZZ_TIME=600
```

Sanity check: built against the code before the 2026-11 review fixes, `fuzz_gip` finds the
`firmware_versions` double free and `fuzz_headset_capture` the capture-buffer overflow within minutes.
The first run on the fixed code also found an unaligned 16-bit read in `gip_parse_classes()`.

CI (`.github/workflows/test.yaml`) runs each fuzzer for 2 minutes on every push and pull request, keeping a
growing corpus per fuzzer in the Actions cache. Crashing inputs are uploaded as a `crashes-<fuzzer>` artifact.
