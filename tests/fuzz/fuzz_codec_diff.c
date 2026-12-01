// SPDX-License-Identifier: GPL-2.0-or-later
/*
 * Differential fuzzer: the Rust GIP codec (rust/xone-gip, through its C ABI)
 * against the frozen C codec it replaced (gip_codec_ref.c). Any difference in
 * results aborts.
 *
 * Each input is checked three ways:
 *   1. split into packets (xg_next_frame vs the gip_process_buffer() loop)
 *   2. a header decoded at every offset (xg_header_decode vs gip_decode_header)
 *   3. a header built from the first 11 bytes, encoded by both
 *
 * One difference is intended: a chunked header with offset 0. The old C code
 * left the offset out (and the decoder then read a payload byte as the
 * offset); Rust encodes it as one 0 byte. For that case the expected bytes
 * are the C encoding of the same header with offset 1 (same layout), last
 * byte set to 0.
 */
#include "gip_codec_ref.h"
#include "../../rust/xone-gip/include/xone_gip.h"

#define MAX_FRAMES 4096
#define ENC_BUF_LEN 64

struct ref_frames {
	size_t count;
	struct ref_gip_header hdr[MAX_FRAMES];
	size_t payload_offset[MAX_FRAMES];
};

static struct ref_frames ref;

static void record(void *ctx, const struct ref_gip_header *hdr,
		   size_t payload_offset)
{
	struct ref_frames *r = ctx;

	if (r->count < MAX_FRAMES) {
		r->hdr[r->count] = *hdr;
		r->payload_offset[r->count] = payload_offset;
	}
	r->count++;
}

static void check(bool ok, const char *what)
{
	if (!ok) {
		fprintf(stderr, "Rust and C codecs differ: %s\n", what);
		abort();
	}
}

static bool same_header(const struct xg_header *a,
			const struct ref_gip_header *b)
{
	return a->command == b->command && a->options == b->options &&
	       a->sequence == b->sequence &&
	       a->packet_length == b->packet_length &&
	       a->chunk_offset == b->chunk_offset;
}

static void diff_split(const u8 *data, size_t len)
{
	struct xg_frame frame;
	size_t cursor = 0, i = 0;
	int ref_ret, ret;

	ref.count = 0;
	ref_ret = ref_gip_split_buffer((void *)data, (int)len, record, &ref);

	while ((ret = xg_next_frame(data, len, &cursor, &frame)) > 0) {
		check(i < ref.count, "Rust found more packets");
		if (i < MAX_FRAMES) {
			check(same_header(&frame.header, &ref.hdr[i]), "packet header");
			check(frame.payload_offset == ref.payload_offset[i],
			      "payload offset");
		}
		check(frame.payload_length == frame.header.packet_length,
		      "payload length");
		check(frame.client_id == (frame.header.options & 0x0f),
		      "client id");
		check(frame.payload_offset + frame.payload_length <= len,
		      "payload inside buffer");
		i++;
	}

	check(i == ref.count, "packet count");
	check(ret == ref_ret, "split result");
}

static void diff_decode(const u8 *data, size_t len)
{
	struct ref_gip_header ref_hdr;
	struct xg_header hdr;
	size_t off;

	/* The C decoder reads 3 bytes unconditionally; callers ensure len > 3 */
	for (off = 0; off + 3 < len; off++) {
		int ref_len = ref_gip_decode_header(&ref_hdr, (u8 *)data + off,
						    (int)(len - off));
		int rs_len = xg_header_decode(data + off, len - off, &hdr);

		check(rs_len == ref_len, "decoded header length");
		check(same_header(&hdr, &ref_hdr), "decoded header");
	}
}

static u32 le32(const u8 *p)
{
	return p[0] | p[1] << 8 | p[2] << 16 | (u32)p[3] << 24;
}

static void diff_encode(const u8 *data, size_t len)
{
	struct ref_gip_header ref_hdr = {};
	struct xg_header hdr = {};
	u8 ref_buf[ENC_BUF_LEN], rs_buf[ENC_BUF_LEN];
	int ref_len, rs_len;

	if (len < 11)
		return;

	/* The C encoder is only defined for 28-bit values */
	ref_hdr.command = hdr.command = data[0];
	ref_hdr.options = hdr.options = data[1];
	ref_hdr.sequence = hdr.sequence = data[2];
	ref_hdr.packet_length = hdr.packet_length = le32(data + 3) & 0x0fffffff;
	ref_hdr.chunk_offset = hdr.chunk_offset = le32(data + 7) & 0x0fffffff;

	/* The intended difference, see the top of the file */
	bool zero_offset = (hdr.options & 0x80) && !hdr.chunk_offset;

	if (zero_offset)
		ref_hdr.chunk_offset = 1;

	ref_len = ref_gip_get_header_length(&ref_hdr);
	check(xg_header_len(&hdr) == (size_t)ref_len, "header length");

	memset(ref_buf, 0, sizeof(ref_buf));
	memset(rs_buf, 0, sizeof(rs_buf));
	ref_gip_encode_header(&ref_hdr, ref_buf);
	if (zero_offset)
		ref_buf[ref_len - 1] = 0;
	rs_len = xg_header_encode(&hdr, rs_buf, sizeof(rs_buf));

	check(rs_len == ref_len, "encoded length");
	check(!memcmp(ref_buf, rs_buf, ref_len), "encoded bytes");

	/* Too small a buffer is refused, and nothing is written past it */
	if (ref_len > 1) {
		memset(rs_buf, 0xa5, sizeof(rs_buf));
		check(xg_header_encode(&hdr, rs_buf, ref_len - 1) == -ENOSPC,
		      "short buffer refused");
		check(rs_buf[ref_len - 1] == 0xa5, "no write past buffer");
	}
}

int LLVMFuzzerTestOneInput(const uint8_t *data, size_t len)
{
	diff_split(data, len);
	diff_decode(data, len);
	diff_encode(data, len);

	return 0;
}
