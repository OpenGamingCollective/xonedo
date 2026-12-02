// SPDX-License-Identifier: GPL-2.0-or-later
//! Linux errno values used across the C ABI. Functions return them negated,
//! like the kernel does, so C can pass them straight up.

/// Invalid argument / malformed packet.
pub const EINVAL: i32 = 22;
/// Output buffer too small.
pub const ENOSPC: i32 = 28;
/// Protocol error: data for a transfer that isn't under way.
pub const EPROTO: i32 = 71;
/// Another transfer is already under way.
pub const EALREADY: i32 = 114;
