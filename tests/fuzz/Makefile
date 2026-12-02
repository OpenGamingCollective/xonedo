# Userspace fuzzing of the GIP parser and the headset capture copy.
# Needs a clang with libFuzzer (Linux: distro/Homebrew clang) and cargo.
#   make -C tests/fuzz            build all fuzzers
#   make -C tests/fuzz run        fuzz the GIP parser for FUZZ_TIME seconds
#   make -C tests/fuzz run-diff   fuzz Rust against the old C codec
#   make -C tests/fuzz run-mtnet  fuzz the Rust mtnet idle classifier against the old C one
#   make -C tests/fuzz run-chunk  fuzz the Rust chunked-transfer logic against the old C one
CC ?= clang
CARGO ?= cargo
FUZZ_TIME ?= 600
FLAGS = -g -O1 -fsanitize=fuzzer,address,undefined -fno-sanitize-recover=undefined \
	-Iinclude -I. -DXG_MTNET -Wno-unused-parameter -Wno-gnu-variable-sized-type-not-at-end

# The Rust protocol core (rust/xone-gip) as a host static library, with
# libFuzzer coverage instrumentation and overflow/debug checks on, so a panic
# (an abort) is reported as a crash.
RUST_DIR = ../../rust
RUST_TARGET_DIR = $(CURDIR)/rust-target
RUST_LIB = $(RUST_TARGET_DIR)/release/libxone_gip.a
RUST_SANCOV = -Cpasses=sancov-module \
	-Cllvm-args=-sanitizer-coverage-level=4 \
	-Cllvm-args=-sanitizer-coverage-inline-8bit-counters \
	-Cllvm-args=-sanitizer-coverage-pc-table \
	-Cllvm-args=-sanitizer-coverage-trace-compares \
	-Cdebug-assertions=y -Coverflow-checks=y
RUST_LIBS = $(RUST_LIB) -lpthread -ldl -lm

all: fuzz_gip fuzz_headset_capture fuzz_codec_diff fuzz_mtnet_diff fuzz_chunk_diff

$(RUST_LIB): $(wildcard $(RUST_DIR)/xone-gip/src/*.rs) $(RUST_DIR)/xone-gip/Cargo.toml
	$(CARGO) rustc --manifest-path $(RUST_DIR)/Cargo.toml -p xone-gip --release \
		--features std,mtnet --crate-type staticlib --target-dir $(RUST_TARGET_DIR) \
		-- $(RUST_SANCOV)

gen_free_client_info.c: ../../bus/bus.c
	awk '/^void gip_free_client_info\(/,/^}/' $< > $@

fuzz_gip: fuzz_gip.c gen_free_client_info.c ../../bus/protocol.c kshim.h $(RUST_LIB)
	$(CC) $(FLAGS) -o $@ fuzz_gip.c ../../bus/protocol.c $(RUST_LIBS)

fuzz_codec_diff: fuzz_codec_diff.c gip_codec_ref.c gip_codec_ref.h kshim.h $(RUST_LIB)
	$(CC) $(FLAGS) -o $@ fuzz_codec_diff.c gip_codec_ref.c $(RUST_LIBS)

fuzz_mtnet_diff: fuzz_mtnet_diff.c mtnet_activity_ref.c mtnet_activity_ref.h kshim.h $(RUST_LIB)
	$(CC) $(FLAGS) -o $@ fuzz_mtnet_diff.c mtnet_activity_ref.c $(RUST_LIBS)

fuzz_chunk_diff: fuzz_chunk_diff.c chunk_ref.c chunk_ref.h gip_codec_ref.h kshim.h $(RUST_LIB)
	$(CC) $(FLAGS) -o $@ fuzz_chunk_diff.c chunk_ref.c $(RUST_LIBS)

gen_headset_capture.c: ../../driver/headset.c
	awk '/^static bool gip_headset_advance_pointer\(/,/^}/' $< > $@
	awk '/^static bool gip_headset_copy_capture\(/,/^}/' $< >> $@

fuzz_headset_capture: fuzz_headset_capture.c gen_headset_capture.c kshim.h
	$(CC) $(FLAGS) -o $@ fuzz_headset_capture.c

run: fuzz_gip
	mkdir -p corpus/gip
	./fuzz_gip -max_total_time=$(FUZZ_TIME) -max_len=4096 corpus/gip

run-diff: fuzz_codec_diff
	mkdir -p corpus/codec_diff
	./fuzz_codec_diff -max_total_time=$(FUZZ_TIME) -max_len=4096 corpus/codec_diff

run-mtnet: fuzz_mtnet_diff
	mkdir -p corpus/mtnet_diff
	./fuzz_mtnet_diff -max_total_time=$(FUZZ_TIME) -max_len=4096 corpus/mtnet_diff

run-chunk: fuzz_chunk_diff
	mkdir -p corpus/chunk_diff
	./fuzz_chunk_diff -max_total_time=$(FUZZ_TIME) -max_len=4096 corpus/chunk_diff

clean:
	rm -rf fuzz_gip fuzz_headset_capture fuzz_codec_diff fuzz_mtnet_diff fuzz_chunk_diff gen_*.c rust-target \
		crash-* leak-* oom-* timeout-*

.PHONY: all run run-diff run-mtnet run-chunk clean
