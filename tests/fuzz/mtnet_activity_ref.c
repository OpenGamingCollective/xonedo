// SPDX-License-Identifier: GPL-2.0-or-later
/*
 * Frozen copy of the idle-activity classifier of transport/mtnet.c at commit
 * 28e039d (before it moved to rust/xone-gip, mtnet feature): oracle for
 * fuzz_mtnet_diff.c. The function bodies are unchanged; struct mtnet_client is
 * cut down to the fields they use, and jiffies to a constant.
 */
#include "mtnet_activity_ref.h"

#define MTNET_GIP_CMD_VIRTUAL_KEY 0x07
#define MTNET_GIP_CMD_INPUT 0x20
#define MTNET_GIP_CMD_AUDIO_SAMPLES 0x60

static unsigned long jiffies = 1;

/* How far an axis must move from where it was at the last activity to count */
#define MTNET_IDLE_STICK_DEADZONE 3000	/* of -32768..32767 */
#define MTNET_IDLE_TRIGGER_DEADZONE 100	/* of 0..1023 */
/* Gamepad input: buttons, two triggers and four stick axes, 2 bytes each */
#define MTNET_GP_INPUT_LEN 14

static bool mtnet_axis_moved(const u8 *a, const u8 *b, unsigned int off, bool stick)
{
	int x = stick ? (s16)get_unaligned_le16(a + off) : get_unaligned_le16(a + off);
	int y = stick ? (s16)get_unaligned_le16(b + off) : get_unaligned_le16(b + off);

	return abs(x - y) > (stick ? MTNET_IDLE_STICK_DEADZONE : MTNET_IDLE_TRIGGER_DEADZONE);
}

/* True if a gamepad input report shows the user doing something since ref */
static bool mtnet_gamepad_active(const u8 *in, const u8 *ref, unsigned int len)
{
	/* Elite paddles (14 or 18) and the share button (18 or 26 from the end) */
	const int extras[] = { 14, 18, (int)len - 18, (int)len - 26 };
	unsigned int i;

	if (get_unaligned_le16(in) != get_unaligned_le16(ref))
		return true;
	for (i = 2; i < MTNET_GP_INPUT_LEN; i += 2)
		if (mtnet_axis_moved(in, ref, i, i >= 6))
			return true;
	for (i = 0; i < ARRAY_SIZE(extras); i++)
		if (extras[i] >= MTNET_GP_INPUT_LEN && extras[i] < len && in[extras[i]] != ref[extras[i]])
			return true;
	return false;
}

/*
 * Tracks user activity for the idle timeout. Called with mtnet.lock held, on a
 * decrypted GIP packet. Controllers keep sending input reports while untouched,
 * with timestamps that change every time and sticks that wander a little, so a
 * gamepad report counts only for a button, or a trigger or stick moved past a
 * deadzone from where it was at the last activity; the rest of the report is
 * ignored. Other input reports count when anything but the sequence number
 * changes. The Guide button (a virtual key) and headset audio count as they come.
 */
void ref_mtnet_note_input(struct ref_mtnet_client *client, const u8 *p, unsigned int len)
{
	unsigned int hdr = 3, n;
	const u8 *body;
	bool active;

	if (len < 4)
		return;
	switch (p[0]) {
	case MTNET_GIP_CMD_INPUT:
		break;
	case MTNET_GIP_CMD_VIRTUAL_KEY:
	case MTNET_GIP_CMD_AUDIO_SAMPLES:
		goto active;
	default:
		return;
	}
	/* Header: command, options, sequence, then the length as a varint */
	while (hdr < len && (p[hdr] & 0x80))
		hdr++;
	if (++hdr > len)
		return;
	body = p + hdr;
	n = min_t(unsigned int, len - hdr, sizeof(client->last_report));
	/*
	 * The first report (or one with a new layout) only sets the reference:
	 * an untouched controller can send its first one long after connecting.
	 */
	if (n != client->last_report_len) {
		memcpy(client->last_report, body, n);
		client->last_report_len = n;
		return;
	}
	if (n >= MTNET_GP_INPUT_LEN)
		active = mtnet_gamepad_active(body, client->last_report, n);
	else
		active = memcmp(body, client->last_report, n);
	if (!active)
		return;
	/* The reference moves only with activity, so slow drift can't add up */
	memcpy(client->last_report, body, n);
	client->last_report_len = n;
active:
	client->last_input = jiffies;
	client->idle_off = false;
}
