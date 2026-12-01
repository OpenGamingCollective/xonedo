# xone-gip (Rust) experiment: second slice, the mtnet idle classifier

Follows [MVP.md](MVP.md). xonedo only, behind the crate's `mtnet` feature.

## What moved

`transport/mtnet.c` decided which received packets count as the user doing something, for the idle poweroff
(`idle_poweroff`, `idle_timeout`), with its own GIP header parser: `mtnet_note_input()`,
`mtnet_gamepad_active()`, `mtnet_axis_moved()`. That is now `rust/xone-gip/src/mtnet.rs`, called as
`xg_mtnet_note_input(&client->idle, payload, len)`. C keeps the timestamps (`last_input`, `idle_off`); the
reference report lives in `struct xg_idle_state`, embedded in `struct mtnet_client`.

The comparison rules are unchanged (deadzones, buttons, Elite paddles, share button, first report only sets the
reference, the reference moves only with activity). What changed, because packets are now found the way the bus
finds them:

| | Old C | Rust |
|---|---|---|
| Packets looked at | first of the buffer only | all |
| A report is | the rest of the buffer after the first header | the packet's payload (`packet_length` bytes) |
| Chunked input packets | treated as a report, offset bytes included | ignored |
| Guide button / audio | by command byte only | only as core (internal) packets, as the bus dispatches them |
| Input | by command byte only | only as a non-core packet, as the bus dispatches it |
| Malformed buffer | first packet still classified | packets before the bad one still count |

## Build changes

* The Rust object is built with `--cfg feature="mtnet"`. The generated header wraps the mtnet items in
  `#if defined(XG_MTNET)`, which `transport/mtnet.c` and `rust/exports.c` define before including it. (Not via
  `ccflags-y`: `make ccflags-y=-Werror`, as CI runs it, would drop it.)
* `xone_gip.ko` exports `xg_mtnet_note_input` (`rust/exports.c`, with a modversions CRC); `xone_mtnet.ko`
  already depended on `xone_gip.ko`.
* Two code generation fixes the new code exposed:
  * `-Zplt=y`: without it rustc called `memcmp` through the GOT, an indirect call that retpolines turned into
    `__x86_indirect_thunk_r11`. Now `memcmp`/`memcpy` are direct calls.
  * Straight-line-speculation hardening (`+harden-sls-ret,+harden-sls-ijmp`, as in the kernel's own Rust target)
    when `CONFIG_MITIGATION_SLS` is set and returns or indirect branches don't already all go through thunks.
    Checked: it puts `int3` after every `ret`. With retpolines and return thunks on (Ubuntu's kernels), it changes
    nothing, so it is left off there (rustc warns that the feature is unstable).

Built against 6.5, 6.8 (GCC 13, `-Werror`) and 6.18 (GCC 14); objtool passes; the Rust object references only
`__x86_return_thunk`, `memcpy`, `memcmp`.

## Results

| Metric | Before (28e039d) | After | |
|---|---|---|---|
| `xone_gip.ko` text | 38,356 B | 39,328 B | +972 B |
| `xone_mtnet.ko` text | 29,846 B | 29,157 B | −689 B |
| Both modules | | | **+283 B** |
| Stack, `mtnet_rx` (classifier inlined into it before) | 208 B | 112 B | |
| Stack, `xg_mtnet_note_input` | — | 8 B | |
| Classifier, untouched gamepad report (criterion, 2 runs) | 9.7–10.9 ns | 7.4–7.5 ns | 24–32 % faster |
| Differential fuzz vs frozen C (`fuzz_mtnet_diff`) | — | 1 + 10 min, 6.4M + 68.0M inputs, **0 differences** | |
| Mutation check: Rust stick deadzone 3000 → 3001 | — | found within seconds | the fuzzer does reach the comparison |
| cargo-fuzz `decode` (now includes the classifier), 60 s | — | 1.6M runs, 0 panics | |
| Unit tests | 18 | 27 | |

The differential fuzzer only builds packets on which the old code was right (one per buffer, correctly
flagged, not chunked); the intended changes above are covered by unit tests in `src/mtnet.rs`.

Benchmark noise: this run was on a different (faster) machine than MVP.md's, and repeated runs vary by about
±10 %. On it, the first slice measured decode −7 %/+17 %, encode +1 %/+11 %, split +13 %/+24 % against C (two runs),
versus +10 %, +4 %, +7 % on the first machine. Split is consistently the slowest relative to C; its C-ABI wrapper
validates three pointers per packet, which is the next thing to look at if it matters. In absolute terms all
of these are 8–16 ns per buffer.

Not tested yet: a real controller going idle and being powered off, and waking it, on hardware.
