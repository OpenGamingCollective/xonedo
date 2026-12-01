// SPDX-License-Identifier: GPL-2.0-or-later
/*
 * Differential fuzzer: xone_mtnet's idle-activity classifier in Rust
 * (xg_mtnet_note_input, rust/xone-gip/src/mtnet.rs) against the frozen C code
 * it replaced (mtnet_activity_ref.c).
 *
 * Each input is a script of packets, each sent alone in one buffer:
 *
 *   kind, len, payload[len]
 *     kind % 4 == 0  input report (0x20)
 *     kind % 4 == 1  Guide button (0x07, core packet)
 *     kind % 4 == 2  audio samples (0x60, core packet)
 *     kind % 4 == 3  another command (kind byte), any options but chunked
 *
 * Both must agree on every packet (activity or not) and keep the same
 * reference report. The Rust code deliberately differs on buffers with
 * several packets, chunked packets and wrongly flagged commands (see
 * mtnet.rs), so the script only builds packets on which the old code was
 * right; the cargo-fuzz targets cover arbitrary buffers for crashes.
 */
#include "mtnet_activity_ref.h"
#include "../../rust/xone-gip/include/xone_gip.h"

#define OPT_INTERNAL 0x20
#define OPT_CHUNK 0x80
#define MAX_PAYLOAD 96

static void check(bool ok, const char *what)
{
	if (!ok) {
		fprintf(stderr, "Rust and C classifiers differ: %s\n", what);
		abort();
	}
}

int LLVMFuzzerTestOneInput(const uint8_t *data, size_t len)
{
	struct ref_mtnet_client ref = {};
	struct xg_idle_state st = {};
	size_t pos = 0;

	while (pos + 2 <= len) {
		u8 kind = data[pos++];
		size_t plen = data[pos++] % (MAX_PAYLOAD + 1);
		struct xg_header hdr = { .sequence = 1 };
		u8 buf[16 + MAX_PAYLOAD];
		int hlen;
		bool rs_active, ref_active;

		if (plen > len - pos)
			plen = len - pos;

		switch (kind % 4) {
		case 0:
			hdr.command = 0x20;
			break;
		case 1:
			hdr.command = 0x07;
			hdr.options = OPT_INTERNAL;
			break;
		case 2:
			hdr.command = 0x60;
			hdr.options = OPT_INTERNAL;
			break;
		default:
			/* any command but the three that count */
			hdr.command = kind;
			if (kind == 0x07 || kind == 0x20 || kind == 0x60)
				hdr.command = 0x03;
			hdr.options = (kind >> 1) & ~OPT_CHUNK;
			break;
		}
		hdr.packet_length = plen;

		hlen = xg_header_encode(&hdr, buf, sizeof(buf));
		check(hlen > 0, "header encodes");
		memcpy(buf + hlen, data + pos, plen);
		pos += plen;

		ref.last_input = 0;
		ref_mtnet_note_input(&ref, buf, hlen + plen);
		ref_active = ref.last_input != 0;
		rs_active = xg_mtnet_note_input(&st, buf, hlen + plen);

		check(rs_active == ref_active, "activity");
		check(st.last_report_len == ref.last_report_len, "report length");
		check(!memcmp(st.last_report, ref.last_report, st.last_report_len),
		      "reference report");
	}

	return 0;
}
