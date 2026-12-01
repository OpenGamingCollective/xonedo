/* SPDX-License-Identifier: GPL-2.0-or-later */
/* Frozen C GIP codec from commit 8624e45; see gip_codec_ref.c. */
#pragma once

#include "kshim.h"

struct ref_gip_header {
	u8 command;
	u8 options;
	u8 sequence;
	u32 packet_length;
	u32 chunk_offset;
};

typedef void (*ref_gip_frame_cb)(void *ctx, const struct ref_gip_header *hdr,
				 size_t payload_offset);

int ref_gip_get_header_length(struct ref_gip_header *hdr);
void ref_gip_encode_header(struct ref_gip_header *hdr, u8 *buf);
int ref_gip_decode_header(struct ref_gip_header *hdr, u8 *data, int len);
int ref_gip_split_buffer(void *data, int len, ref_gip_frame_cb cb, void *ctx);
