// SPDX-License-Identifier: GPL-2.0-or-later
/*
 * Exports of the Rust protocol core (rust/xone-gip) for the other xone
 * modules. The Rust object is linked into xone_gip.ko only.
 */
#define XG_MTNET

#include <linux/export.h>

#include "xone-gip/include/xone_gip.h"

/* xonedo only: idle tracking for xone_mtnet */
EXPORT_SYMBOL_GPL(xg_mtnet_note_input);
