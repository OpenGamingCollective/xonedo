/* SPDX-License-Identifier: GPL-2.0-or-later */
/* Frozen mtnet idle-activity classifier from commit 28e039d; see mtnet_activity_ref.c. */
#pragma once

#include <stdlib.h>
#include "kshim.h"

struct ref_mtnet_client {
	/* set by ref_mtnet_note_input() on activity; cleared by the caller */
	unsigned long last_input;
	bool idle_off;
	u8 last_report[64];
	u8 last_report_len;
};

void ref_mtnet_note_input(struct ref_mtnet_client *client, const u8 *p, unsigned int len);
