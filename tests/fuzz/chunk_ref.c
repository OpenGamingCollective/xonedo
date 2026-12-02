// SPDX-License-Identifier: GPL-2.0-or-later
/*
 * Frozen copy of the chunked-transfer logic of bus/protocol.c at commit
 * 8624e45 (before it moved to rust/xone-gip/src/chunk.rs):
 * gip_init_chunk_buffer(), gip_process_pkt_chunked(),
 * gip_handle_chunk_acknowledge() and gip_send_remaining_chunks().
 *
 * The allocation, copy, acknowledgment, dispatch and sending are recorded in
 * struct ref_chunk_effects instead of done; a NULL buffer pointer means no
 * transfer under way. Everything else is unchanged: it is the oracle for
 * fuzz_chunk_diff.c.
 *
 * Copyright (C) 2021 Severin von Wnuck-Lipinski <severinvonw@outlook.de>
 */
#include "chunk_ref.h"

#define GIP_OPT_ACKNOWLEDGE BIT(4)
#define GIP_OPT_CHUNK_START BIT(6)
#define GIP_PKT_MAX_LENGTH 58
#define GIP_PKT_COALESCE_COUNT 5
#define GIP_CHUNK_BUF_MAX_LENGTH 0xffff

static void ref_send(struct ref_chunk_effects *fx, struct ref_gip_header *hdr)
{
	if (fx->sent < REF_CHUNK_MAX_SENT)
		fx->sent_hdr[fx->sent] = *hdr;
	fx->sent++;
}

int ref_chunk_init(struct ref_gip_header *hdr, struct ref_chunk_buffer *buf)
{
	/* offset is total length of all chunks */
	if (hdr->chunk_offset > GIP_CHUNK_BUF_MAX_LENGTH)
		return -EINVAL;

	buf->header = *hdr;
	/* clear GIP_OPT_ACKNOWLEDGE and GIP_OPT_CHUNK_START */
	buf->header.options &= ~(GIP_OPT_ACKNOWLEDGE | GIP_OPT_CHUNK_START);
	buf->length = hdr->chunk_offset;

	return 0;
}

int ref_chunk_process(struct ref_chunk_buffer *buf, struct ref_gip_header *hdr,
		      struct ref_chunk_effects *fx)
{
	u32 len;

	if (!buf) {
		/* older gamepads occasionally send spurious completions */
		if (!hdr->packet_length)
			return 0;

		return -EPROTO;
	}

	if (hdr->command != buf->header.command)
		return -EALREADY;

	len = hdr->chunk_offset + hdr->packet_length;
	if (buf->length < len)
		return -EINVAL;

	if (hdr->packet_length) {
		/*
		 * acknowledge last non-empty chunked packet even when
		 * not asked in current chunk header
		 */
		bool last_chunk = (buf->length == len);
		if ((hdr->options & GIP_OPT_ACKNOWLEDGE) || last_chunk)
			fx->acknowledged = true;
		fx->stored = true;
		return 0;
	}

	fx->dispatched = true;

	return 0;
}

static int ref_send_remaining_chunks(struct ref_chunk_buffer *buf, u32 offset,
				     struct ref_chunk_effects *fx)
{
	struct ref_gip_header hdr = buf->header;
	u32 len = buf->length - offset;

	int coalesce_count = GIP_PKT_COALESCE_COUNT;
	while (len && coalesce_count) {
		/* require acknowledgment for last chunk */
		if (len <= GIP_PKT_MAX_LENGTH)
			hdr.options |= GIP_OPT_ACKNOWLEDGE;

		hdr.packet_length = min_t(u32, len, GIP_PKT_MAX_LENGTH);
		hdr.chunk_offset = buf->length - len;

		ref_send(fx, &hdr);

		len -= hdr.packet_length;
		coalesce_count--;
	}

	return 0;
}

int ref_chunk_acknowledge(struct ref_chunk_buffer *buf, u8 command, u16 length,
			  struct ref_chunk_effects *fx)
{
	struct ref_gip_header hdr;

	if (!buf)
		return 0;

	/* acknowledgment for different command */
	if (command != buf->header.command)
		return 0;

	/*
	 * offset comes from the device and may be malicious or invalid
	 * so sanitize value to prevent buffer overflow.
	 */
	if (length < buf->length)
		return ref_send_remaining_chunks(buf, length, fx);

	/* empty chunk signals the completion of the transfer */
	hdr = buf->header;
	hdr.packet_length = 0;
	hdr.chunk_offset = buf->length;

	fx->finished = true;
	ref_send(fx, &hdr);

	return 0;
}
