// SPDX-License-Identifier: GPL-2.0-or-later
/*
 * Differential fuzzer: the chunked-transfer logic in Rust (xg_chunk_*,
 * rust/xone-gip/src/chunk.rs) against the frozen C code it replaced
 * (chunk_ref.c).
 *
 * Each input is a script of steps on one transfer buffer, received and sent
 * at once, as bus/protocol.c drives them:
 *
 *   op, fields...
 *     op % 3 == 0  first chunk received (OPT_CHUNK_START): start a transfer
 *     op % 3 == 1  chunk received
 *     op % 3 == 2  acknowledgment of the transfer we're sending
 *
 * Both must agree on every step: error, what to acknowledge, store,
 * dispatch, and the exact headers of the chunks sent.
 */
#include "chunk_ref.h"
#include "../../rust/xone-gip/include/xone_gip.h"

#define OPT_CHUNK 0x80
#define COALESCE 5

struct reader {
	const u8 *data;
	size_t len, pos;
};

static u8 rd8(struct reader *r)
{
	return r->pos < r->len ? r->data[r->pos++] : 0;
}

/* Mostly lengths near the 0xffff limit, sometimes any 28-bit varint value */
static u32 rd_len(struct reader *r)
{
	u32 v = rd8(r) | rd8(r) << 8 | rd8(r) << 16 | (u32)rd8(r) << 24;

	return v & 0x80000000 ? v & 0x0fffffff : v % 0x20000;
}

static void rd_header(struct reader *r, struct ref_gip_header *ref,
		      struct xg_header *rs)
{
	ref->command = rd8(r) % 4;
	ref->options = rd8(r) | OPT_CHUNK;
	ref->sequence = rd8(r);
	ref->packet_length = rd_len(r);
	ref->chunk_offset = rd_len(r);

	*rs = (struct xg_header) {
		.command = ref->command,
		.options = ref->options,
		.sequence = ref->sequence,
		.packet_length = ref->packet_length,
		.chunk_offset = ref->chunk_offset,
	};
}

static void check(bool ok, const char *what)
{
	if (!ok) {
		fprintf(stderr, "Rust and C chunk logic differ: %s\n", what);
		abort();
	}
}

static bool same_header(const struct ref_gip_header *ref,
			const struct xg_header *rs)
{
	return ref->command == rs->command && ref->options == rs->options &&
	       ref->sequence == rs->sequence &&
	       ref->packet_length == rs->packet_length &&
	       ref->chunk_offset == rs->chunk_offset;
}

static void check_buffers(const struct ref_chunk_buffer *ref,
			  const struct xg_chunk *rs)
{
	check(same_header(&ref->header, &rs->header), "buffer header");
	check(ref->length == rs->length, "buffer length");
}

/* What the new protocol.c does with xg_chunk_receive()'s answer */
static int rs_receive(struct xg_chunk *chunk, struct xg_header *hdr,
		      struct ref_chunk_effects *fx)
{
	int ret = xg_chunk_receive(chunk, hdr);

	switch (ret) {
	case XG_CHUNK_RX_IGNORE:
		return 0;
	case XG_CHUNK_RX_STORE_AND_ACKNOWLEDGE:
		fx->acknowledged = true;
		fallthrough;
	case XG_CHUNK_RX_STORE:
		check(hdr->chunk_offset + hdr->packet_length <= chunk->length,
		      "stored chunk fits");
		fx->stored = true;
		return 0;
	case XG_CHUNK_RX_COMPLETE:
		fx->dispatched = true;
		return 0;
	default:
		check(ret < 0, "known action");
		return ret;
	}
}

/* What the new protocol.c does with xg_chunk_acknowledged()'s answer */
static void rs_acknowledge(struct xg_chunk *chunk, u8 command, u16 acked,
			   struct ref_chunk_effects *fx)
{
	struct xg_header hdrs[COALESCE];
	size_t i, count;

	switch (xg_chunk_acknowledged(chunk, command, acked)) {
	case XG_CHUNK_ACK_IGNORE:
		return;
	case XG_CHUNK_ACK_SEND_MORE:
		count = xg_chunk_headers(chunk, acked, hdrs, COALESCE);
		for (i = 0; i < count; i++) {
			check(hdrs[i].chunk_offset + hdrs[i].packet_length <=
			      chunk->length, "sent chunk fits");
			check(fx->sent < REF_CHUNK_MAX_SENT, "send count");
			fx->sent_hdr[fx->sent++] = (struct ref_gip_header) {
				.command = hdrs[i].command,
				.options = hdrs[i].options,
				.sequence = hdrs[i].sequence,
				.packet_length = hdrs[i].packet_length,
				.chunk_offset = hdrs[i].chunk_offset,
			};
		}
		return;
	case XG_CHUNK_ACK_DONE:
		fx->finished = true;
		fx->sent_hdr[fx->sent++] = (struct ref_gip_header) {
			.command = chunk->header.command,
			.options = chunk->header.options,
			.sequence = chunk->header.sequence,
			.packet_length = 0,
			.chunk_offset = chunk->length,
		};
		return;
	}
	check(false, "known acknowledgment action");
}

static void check_effects(const struct ref_chunk_effects *ref,
			  const struct ref_chunk_effects *rs)
{
	int i;

	check(ref->acknowledged == rs->acknowledged, "acknowledged");
	check(ref->stored == rs->stored, "stored");
	check(ref->dispatched == rs->dispatched, "dispatched");
	check(ref->finished == rs->finished, "finished");
	check(ref->sent == rs->sent, "number of chunks sent");
	for (i = 0; i < ref->sent && i < REF_CHUNK_MAX_SENT; i++)
		check(!memcmp(&ref->sent_hdr[i], &rs->sent_hdr[i],
			      sizeof(ref->sent_hdr[i])), "sent header");
}

int LLVMFuzzerTestOneInput(const uint8_t *data, size_t len)
{
	struct reader r = { .data = data, .len = len };
	struct ref_chunk_buffer ref_buf = {};
	struct xg_chunk rs_buf = {};
	bool active = false;

	while (r.pos < r.len) {
		struct ref_chunk_effects ref_fx = {}, rs_fx = {};
		struct ref_gip_header ref_hdr = {};
		struct xg_header rs_hdr;
		u8 op = rd8(&r);
		int ref_err, rs_err;
		u8 command;
		u16 acked;

		switch (op % 3) {
		case 0:
			rd_header(&r, &ref_hdr, &rs_hdr);
			ref_err = ref_chunk_init(&ref_hdr, &ref_buf);
			rs_err = xg_chunk_start(&rs_hdr, &rs_buf);
			check(ref_err == rs_err, "start error");
			active = !ref_err;
			if (!active)
				break;
			check_buffers(&ref_buf, &rs_buf);
			/* gip_process_pkt() then handles it as offset 0 */
			ref_hdr.chunk_offset = rs_hdr.chunk_offset = 0;
			fallthrough;
		case 1:
			if (op % 3 == 1)
				rd_header(&r, &ref_hdr, &rs_hdr);
			ref_err = ref_chunk_process(active ? &ref_buf : NULL,
						    &ref_hdr, &ref_fx);
			rs_err = rs_receive(active ? &rs_buf : NULL, &rs_hdr,
					    &rs_fx);
			check(ref_err == rs_err, "receive error");
			check_effects(&ref_fx, &rs_fx);
			if (ref_fx.dispatched)
				active = false;
			break;
		default:
			command = rd8(&r) % 4;
			acked = rd8(&r) | rd8(&r) << 8;
			ref_chunk_acknowledge(active ? &ref_buf : NULL, command,
					      acked, &ref_fx);
			rs_acknowledge(active ? &rs_buf : NULL, command, acked,
				       &rs_fx);
			check_effects(&ref_fx, &rs_fx);
			if (ref_fx.finished)
				active = false;
			break;
		}
	}

	return 0;
}
