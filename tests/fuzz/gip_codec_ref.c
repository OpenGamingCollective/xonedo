// SPDX-License-Identifier: GPL-2.0-or-later
/*
 * Frozen copy of the GIP header codec from bus/protocol.c at commit 8624e45
 * (before it moved to rust/xone-gip), plus the frame loop of
 * gip_process_buffer() with the client lookup and dispatch taken out.
 *
 * It is the oracle for fuzz_codec_diff.c and the C side of the benchmarks in
 * rust/xone-gip-bench. Do not change the function bodies: the Rust code must
 * match this exactly.
 *
 * Copyright (C) 2021 Severin von Wnuck-Lipinski <severinvonw@outlook.de>
 */
#include "gip_codec_ref.h"

#define GIP_HDR_MIN_LENGTH 3
#define GIP_OPT_CHUNK BIT(7)

static int ref_gip_encode_varint(u8 *buf, u32 val)
{
	int i;

	/* encode variable-length integer */
	for (i = 0; i < sizeof(val); i++) {
		buf[i] = val;
		if (val > GENMASK(6, 0))
			buf[i] |= BIT(7);

		val >>= 7;
		if (!val)
			break;
	}

	return i + 1;
}

static int ref_gip_decode_varint(u8 *data, int len, u32 *val)
{
	int i;

	/* decode variable-length integer */
	for (i = 0; i < sizeof(*val) && i < len; i++) {
		*val |= (data[i] & GENMASK(6, 0)) << (i * 7);

		if (!(data[i] & BIT(7)))
			break;
	}

	return i + 1;
}

static int ref_gip_get_actual_header_length(struct ref_gip_header *hdr)
{
	u32 pkt_len = hdr->packet_length;
	u32 chunk_offset = hdr->chunk_offset;
	int len = GIP_HDR_MIN_LENGTH;

	do {
		len++;
		pkt_len >>= 7;
	} while (pkt_len);

	if (hdr->options & GIP_OPT_CHUNK) {
		while (chunk_offset) {
			len++;
			chunk_offset >>= 7;
		}
	}

	return len;
}

int ref_gip_get_header_length(struct ref_gip_header *hdr)
{
	int len = ref_gip_get_actual_header_length(hdr);

	/* round up to nearest even length */
	return len + (len % 2);
}

void ref_gip_encode_header(struct ref_gip_header *hdr, u8 *buf)
{
	int hdr_len = 0;

	buf[hdr_len++] = hdr->command;
	buf[hdr_len++] = hdr->options;
	buf[hdr_len++] = hdr->sequence;

	hdr_len += ref_gip_encode_varint(buf + hdr_len, hdr->packet_length);

	/* header length must be even */
	if (ref_gip_get_actual_header_length(hdr) % 2) {
		buf[hdr_len - 1] |= BIT(7);
		buf[hdr_len++] = 0;
	}

	if (hdr->options & GIP_OPT_CHUNK)
		ref_gip_encode_varint(buf + hdr_len, hdr->chunk_offset);
}

int ref_gip_decode_header(struct ref_gip_header *hdr, u8 *data, int len)
{
	int hdr_len = 0;

	hdr->command = data[hdr_len++];
	hdr->options = data[hdr_len++];
	hdr->sequence = data[hdr_len++];
	hdr->packet_length = 0;
	hdr->chunk_offset = 0;

	hdr_len += ref_gip_decode_varint(data + hdr_len, len - hdr_len,
				     &hdr->packet_length);

	if (hdr->options & GIP_OPT_CHUNK)
		hdr_len += ref_gip_decode_varint(data + hdr_len, len - hdr_len,
					     &hdr->chunk_offset);

	return hdr_len;
}

/* gip_process_buffer() from 8624e45 without gip_get_client()/gip_process_pkt() */
int ref_gip_split_buffer(void *data, int len, ref_gip_frame_cb cb, void *ctx)
{
	struct ref_gip_header hdr;
	int hdr_len;
	u8 *start = data;

	while (len > GIP_HDR_MIN_LENGTH) {
		hdr_len = ref_gip_decode_header(&hdr, data, len);
		if (len < hdr_len + hdr.packet_length)
			return -EINVAL;

		cb(ctx, &hdr, (u8 *)data + hdr_len - start);

		data += hdr_len + hdr.packet_length;
		len -= hdr_len + hdr.packet_length;
	}

	return 0;
}
