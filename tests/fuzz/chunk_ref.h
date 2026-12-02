/* SPDX-License-Identifier: GPL-2.0-or-later */
/* Frozen C chunked-transfer logic from commit 8624e45; see chunk_ref.c. */
#pragma once

#include "gip_codec_ref.h"

#define REF_CHUNK_MAX_SENT 8

struct ref_chunk_buffer {
	struct ref_gip_header header;
	u32 length;
};

/* What the old code did with a packet, side effects recorded, not done */
struct ref_chunk_effects {
	bool acknowledged;	/* gip_acknowledge_pkt() called */
	bool stored;		/* payload copied to chunk_offset */
	bool dispatched;	/* whole buffer dispatched and freed */
	bool finished;		/* sender buffer freed after the completion chunk */
	int sent;		/* packets sent through gip_send_pkt_simple() */
	struct ref_gip_header sent_hdr[REF_CHUNK_MAX_SENT];
};

int ref_chunk_init(struct ref_gip_header *hdr, struct ref_chunk_buffer *out);
int ref_chunk_process(struct ref_chunk_buffer *buf, struct ref_gip_header *hdr,
		      struct ref_chunk_effects *fx);
int ref_chunk_acknowledge(struct ref_chunk_buffer *buf, u8 command, u16 length,
			  struct ref_chunk_effects *fx);
