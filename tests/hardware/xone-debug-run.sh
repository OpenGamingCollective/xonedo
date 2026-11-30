#!/usr/bin/env bash
# xone-debug-run.sh: run the driver's fixes under a debug kernel,
# under Fedora's kernel-debug (KASAN, lockdep), with the 045e:02e6 dongle.
#
# Run as root inside the debug-kernel VM, from a xonedo checkout of master:
#     sudo ./xone-debug-run.sh /path/to/xonedo
# Only some steps:   sudo STEPS="2 5" ./xone-debug-run.sh /path/to/xonedo
# Skip the build:    sudo SKIP_BUILD=1 ./xone-debug-run.sh /path/to/xonedo
#
# Steps (see README.md):
#   1  fresh load + 5 warm reloads, no controller          confirmed MCU commands
#   2  three controller connections (auth)                  auth transcript export, MCU commands
#   3  rumble, then switch-off three ways                   rumble timer, remove path
#   4  module reload while the controller rumbles           destroy path
#   5  forced self-reset (USB reset, same callbacks)        reset forgets clients and pairing
#   6  final unload with the controller on, kmemleak scan
#
# Everything ends up in one folder and one .tar.gz to send back.

set -u
REPO=$(realpath "${1:-.}")
HERE=$(dirname "$(realpath "$0")")
STEPS=${STEPS:-"1 2 3 4 5 6"}
OUT=${OUT:-/root/xone-debug-run-$(date +%Y%m%d-%H%M%S)}
HELPER="$OUT/xone-test-helper"
KMSG="$OUT/kmsg.log"
SUMMARY="$OUT/summary.txt"
MODS=(xone_gip xone_dongle xone_gip_gamepad)   # load order; unload is reversed

mkdir -p "$OUT/steps"
exec > >(tee -a "$OUT/run.log") 2>&1

# Kernel log patterns. BAD = the debug kernel found something.
BAD='BUG:|WARNING:|KASAN|UBSAN|inconsistent lock state|possible (circular|recursive) locking|sleeping function called from invalid context|scheduling while atomic|ODEBUG|kmemleak: [0-9]+ new|refcount_t:|list_(add|del) corruption|general protection fault|Oops|blocked for more than|use-after-free|double-free|out-of-bounds'
# NOTE = the driver reported something worth reading (not a kernel splat).
NOTE='xone-fix: MCU command .* (failed|not answered|to retry|never answered|answered with event [12])|resetting the dongle|not resetting|request firmware failed|load firmware failed|init radio failed|handle event failed|enable pairing failed|disable pairing failed|remove failed|power off failed|set encryption key failed|compute PRF failed|send complete failed|gip_auth|firmware load attempt .*FAILED|error -(71|110|121)'

say()  { printf '\n\033[1m== %s\033[0m\n' "$*"; }
ask()  { printf '\n\033[1;33m>> %s\033[0m\n' "$*"; read -r -p "   (Enter when done) " _ </dev/tty; }
yesno(){ local a; read -r -p ">> $* [y/n] " a </dev/tty; echo "$a"; }
mark() { echo "xone-test: $*" > /dev/kmsg; }
die()  { echo "STOP: $*"; exit 1; }

result() { # result STEP STATUS TEXT
	printf '%-4s %-5s %s\n' "$1" "$2" "$3" | tee -a "$SUMMARY"
}

# ---------- devices ----------
dongle_if() { ls -d /sys/bus/usb/drivers/xone-dongle/*:* 2>/dev/null | head -1; }
dongle_usbdev() {
	local d; d=$(dirname "$(realpath "$(dongle_if)")")
	printf '/dev/bus/usb/%03d/%03d' "$(cat "$d/busnum")" "$(cat "$d/devnum")"
}
pairing() { cat "$(dongle_if)/pairing" 2>/dev/null || echo "?"; }
clients() { head -1 "$(dongle_if)/active_clients" 2>/dev/null | awk '{print $3}'; }
pads() { # gip input devices with force feedback = gamepads
	local e p ff
	for e in /sys/class/input/event*; do
		p=$(realpath "$e")
		[[ $p == */gip* ]] || continue
		ff=$(cat "$e/device/capabilities/ff" 2>/dev/null)
		[[ -n $ff && $ff != 0 ]] && echo "/dev/input/${e##*/}"
	done
}
npads() { pads | wc -l; }

wait_for() { # wait_for SECONDS DESCRIPTION COMMAND...
	local t=$1 what=$2 i; shift 2
	for ((i = 0; i < t * 2; i++)); do
		"$@" && return 0
		sleep 0.5
	done
	echo "   timed out after ${t}s waiting for: $what"
	return 1
}
is_ready()   { [[ $(pairing) == 1 ]]; }
pad_up()     { [[ $(npads) -ge 1 ]]; }
pad_down()   { [[ $(npads) -eq 0 ]]; }
pairing_off(){ [[ $(pairing) == 0 ]]; }

pad_on() { # ask for the controller and wait for it
	pad_up && return 0
	printf '\n\033[1;33m>> Turn the controller on (short press on the Xbox button).\033[0m\n'
	wait_for 90 "controller input device" pad_up || return 1
	sleep 5   # let authentication finish (the auth bugs hit at its last packet)
	pad_up
}

# ---------- modules ----------
mods_unload() {
	local i
	for ((i = ${#MODS[@]} - 1; i >= 0; i--)); do
		[[ -d /sys/module/${MODS[i]} ]] && { rmmod "${MODS[i]}" || return 1; }
	done
	return 0
}
mods_load() {
	local m d
	for m in "${MODS[@]}"; do
		for d in $(modinfo -F depends "$REPO/$m.ko" | tr ',' ' '); do
			[[ $d == xone_* ]] || modprobe "$d"
		done
		insmod "$REPO/$m.ko" || return 1
	done
	# same code as the tree? (a packaged copy could have been autoloaded)
	[[ $(cat /sys/module/xone_dongle/srcversion) == $(modinfo -F srcversion "$REPO/xone_dongle.ko") ]] ||
		die "the loaded xone_dongle is not the one built in $REPO"
}

# ---------- per-step log check ----------
begin() { STEP=$1; shift; say "Step $STEP: $*"; mark "BEGIN $STEP $*"; }
check() { # check [EXPECTATION_FAILED_TEXT]
	local slice="$OUT/steps/$STEP.log" nbad nnote xone=""
	sleep 2
	awk -v m="xone-test: BEGIN $STEP " 'index($0, m) { buf = "" } { buf = buf $0 "\n" } END { printf "%s", buf }' "$KMSG" > "$slice"
	nbad=$(grep -cE "$BAD" "$slice")
	nnote=$(grep -cE "$NOTE" "$slice")
	grep -E "$BAD" -A60 "$slice" | grep -qE 'xone|gip_|mt76' && xone=" (trace mentions xone)"
	if ((nbad)); then
		result "$STEP" FLAG "$nbad kernel report line(s)$xone, see steps/$STEP.log"
		grep -E "$BAD" "$slice" | head -5 | sed 's/^/     /'
	elif [[ -n ${1:-} ]]; then
		result "$STEP" FAIL "$1"
	else
		result "$STEP" OK "no kernel reports"
	fi
	((nnote)) && { result "$STEP" note "$nnote driver message(s):"; grep -E "$NOTE" "$slice" | sort | uniq -c | sort -rn | head -5 | sed 's/^/     /'; }
	grep -o 'xone-fix: MCU stats.*' "$slice" | tail -1 | sed 's/^/     /'
	if [[ $(awk '/debug_locks:/ {print $2}' /proc/lockdep_stats 2>/dev/null) == 0 && -z ${LOCKDEP_OFF_SAID:-} ]]; then
		LOCKDEP_OFF_SAID=1
		result "$STEP" note "lockdep switched itself off after a report: later steps aren't lock-checked; reboot and rerun them"
	fi
	return 0
}

# ======================================================================
say "Preflight"
[[ $EUID -eq 0 ]] || die "run as root"
uname -r | grep -q debug || echo "WARNING: $(uname -r) does not look like kernel-debug"
CFG=/boot/config-$(uname -r)
for c in CONFIG_KASAN CONFIG_PROVE_LOCKING CONFIG_DEBUG_ATOMIC_SLEEP CONFIG_DEBUG_OBJECTS_TIMERS CONFIG_DEBUG_KMEMLEAK; do
	printf '   %-28s %s\n' "$c" "$(grep -E "^$c=" "$CFG" 2>/dev/null | cut -d= -f2 || true)"
done
grep -q kasan_multi_shot /proc/cmdline || echo "WARNING: no kasan_multi_shot on the kernel command line: KASAN reports only the first bug"
[[ $(awk '/debug_locks:/ {print $2}' /proc/lockdep_stats 2>/dev/null) == 0 ]] &&
	die "lockdep is already off (an earlier report since boot). Reboot, then rerun."
lsusb -d 045e:02e6 >/dev/null || die "no 045e:02e6 dongle on USB (plug it in on the host, pass it to the VM)"
[[ -d /sys/module/mt76x2u ]] && ls /sys/bus/usb/drivers/mt76x2u/ 2>/dev/null | grep -q : &&
	die "mt76x2u has the dongle: blacklist it (install/modprobe.conf), reboot, replug"

cd "$REPO" || die "no repo at $REPO"
# The fixes this run is for, checked by their code (commit IDs change when history is cleaned up).
for marker in "crypto_shash_statesize:auth/crypto.c" "GFP_ATOMIC:auth/crypto.c" \
	"xone_dongle_forget_firmware_state:transport/dongle.c" "mcu_wait_seq:transport/mt76.c" \
	"gip_notify_authenticated:bus/protocol.c"; do
	grep -q "${marker%%:*}" "${marker#*:}" 2>/dev/null ||
		die "${marker#*:} has no ${marker%%:*}: check out master"
done
{ echo "repo HEAD: $(git rev-parse --short HEAD) $(git log -1 --format=%s)"; git status --short; uname -a; cat /proc/cmdline; lsusb -d 045e:; } > "$OUT/env.txt"
if [[ -z ${SKIP_BUILD:-} ]]; then
	say "Building (make debug)"
	make debug > "$OUT/build.log" 2>&1 || die "build failed, see $OUT/build.log"
	grep -c 'warning:' "$OUT/build.log" | xargs echo "   build warnings:"
fi
for m in "${MODS[@]}"; do [[ -f $REPO/$m.ko ]] || die "$m.ko not built"; done
gcc -O2 -Wall -o "$HELPER" "$HERE/xone-test-helper.c" || die "can't build xone-test-helper"

cat /dev/kmsg > "$KMSG" & KMSG_PID=$!
trap 'kill $KMSG_PID 2>/dev/null' EXIT
sleep 1
: > "$SUMMARY"
echo "   output: $OUT"

ask "Keep the controller OFF for now (it's paired with this dongle already)."
mods_unload || die "can't unload the xone modules (something holds them?)"

# ======================================================================
if [[ " $STEPS " == *" 1 "* ]]; then
	begin 1 "fresh load + 5 warm reloads, no controller"
	mods_load || die "insmod failed"
	if wait_for 60 "firmware ready" is_ready; then
		for i in 1 2 3 4 5; do
			echo "   warm reload $i/5"
			mods_unload && mods_load && wait_for 60 "firmware ready" is_ready || break
		done
		is_ready && check || check "firmware not ready after a reload"
	else
		check "firmware never got ready after the first load"
	fi
fi

# A power-off (step 2) ends pairing, and a known pad can only reconnect while pairing is on: turn it back on.
mods_ready() {
	[[ -d /sys/module/xone_dongle ]] || mods_load
	pairing_off && echo 1 > "$(dongle_if)/pairing"
	wait_for 60 "firmware ready" is_ready
}

# ======================================================================
if [[ " $STEPS " == *" 2 "* ]]; then
	mods_ready || die "dongle not ready"
	for i in 1 2 3; do
		begin "2.$i" "controller connection $i/3 (authentication)"
		if ! pad_on; then check "controller didn't connect"; continue; fi
		"$HELPER" rumble "$(pads | head -1)" 500
		echo -1 > "$(dongle_if)/poweroff" || echo "   power-off write failed"
		wait_for 15 "controller gone" pad_down
		check "$(pad_down || echo 'controller still there after power-off')"
	done
fi

# ======================================================================
if [[ " $STEPS " == *" 3 "* ]]; then
	mods_ready || die "dongle not ready"

	begin 3a "rumble, then the driver powers the controller off"
	if pad_on; then
		"$HELPER" rumble "$(pads | head -1)" 15000 & R=$!
		sleep 2
		echo -1 > "$(dongle_if)/poweroff"
		wait $R
		wait_for 15 "controller gone" pad_down
		sleep 5   # leftover rumble timers would fire now
		check "$(pad_down || echo 'controller still there')"
	else check "controller didn't connect"; fi

	begin 3b "rumble, then you switch the controller off"
	if pad_on; then
		printf '\n\033[1;33m>> When it starts rumbling: hold the Xbox button until the controller turns off (~6 s).\033[0m\n'
		sleep 3
		"$HELPER" rumble "$(pads | head -1)" 30000 & R=$!
		wait_for 40 "controller gone" pad_down
		wait $R; sleep 5
		check "$(pad_down || echo 'controller still there')"
	else check "controller didn't connect"; fi

	begin 3c "rumble, then the controller loses power (radio loss)"
	if [[ $(yesno "Can you pull the battery pack / batteries while it rumbles? (n skips)") == y* ]] && pad_on; then
		printf '\n\033[1;33m>> When it starts rumbling: pull the batteries. Put them back once I say the controller is gone.\033[0m\n'
		sleep 3
		"$HELPER" rumble "$(pads | head -1)" 40000 & R=$!
		wait_for 40 "controller gone" pad_down && echo "   controller gone: put the batteries back (no need to switch it on)"
		wait $R; sleep 5
		check "$(pad_down || echo 'controller still there')"
	else result 3c skip "not run"; fi
fi

# ======================================================================
if [[ " $STEPS " == *" 4 "* ]]; then
	mods_ready || die "dongle not ready"
	begin 4 "unload the modules while the controller rumbles, load again, reconnect"
	if pad_on; then
		"$HELPER" rumble "$(pads | head -1)" 20000 & R=$!
		sleep 2
		mods_unload || echo "   unload failed"
		wait $R
		sleep 3
		mods_load && wait_for 60 "firmware ready" is_ready
		echo "   the controller is off now (the unload powered it off)"
		if pad_on; then
			"$HELPER" rumble "$(pads | head -1)" 500
			check "$([[ $(npads) -eq 1 ]] || echo "$(npads) controller input devices after reconnect")"
		else check "controller didn't come back after the reload"; fi
		echo -1 > "$(dongle_if)/poweroff"; wait_for 15 "controller gone" pad_down
	else check "controller didn't connect"; fi
fi

# ======================================================================
usb_reset() { echo "   USB reset of $(dongle_usbdev)"; "$HELPER" reset "$(dongle_usbdev)"; }

if [[ " $STEPS " == *" 5 "* ]]; then
	mods_ready || die "dongle not ready"
	echo -1 > "$(dongle_if)/poweroff" 2>/dev/null; wait_for 15 "controller gone" pad_down

	begin 5a "reset while pairing: pairing must time out afterwards (reset forgets pairing)"
	echo "   waiting for the load's own pairing window to end (up to 70 s)"
	wait_for 70 "pairing off" pairing_off
	echo 1 > "$(dongle_if)/pairing"
	echo "   pairing on: $(pairing)"
	usb_reset
	echo "   right after the reset: pairing=$(pairing) clients=$(clients)"
	if wait_for 60 "firmware ready after reset" is_ready; then
		T0=$(date +%s)
		echo "   firmware ready, pairing on; it should switch off by itself in ~60 s"
		if wait_for 80 "pairing timeout" pairing_off; then
			echo "   pairing went off after $(($(date +%s) - T0)) s"
			LED=$(yesno "Has the dongle's LED stopped blinking (off)?")
			check "$([[ $LED == y* ]] || echo 'pairing off in sysfs but you saw the LED still on/blinking')"
		else
			check "pairing still on 80 s after the reset: the bug the reset fix removed"
		fi
	else check "firmware not ready after the USB reset (if every command answers -121/-71: qemu, replug on the host and rerun STEPS=5)"; fi

	begin 5b "reset with the controller connected: no ghost slot, it comes back once"
	if pad_on; then
		echo "   before: clients=$(clients) pads=$(npads)"
		usb_reset
		C=$(clients); P=$(npads)
		echo "   right after: clients=$C pads=$P (both should be 0)"
		wait_for 60 "firmware ready after reset" is_ready
		if wait_for 90 "controller reconnects by itself" pad_up; then
			sleep 5
			echo "   after: clients=$(clients) pads=$(npads)"
			"$HELPER" rumble "$(pads | head -1)" 500
			F=""
			[[ $C == 0 && $P == 0 ]] || F="slots survived the reset (clients=$C pads=$P)"
			[[ $(npads) -eq 1 && $(clients) == 1 ]] || F="${F:+$F; }after reconnect clients=$(clients) pads=$(npads), want 1/1"
			check "$F"
		else
			check "controller didn't come back by itself (try a short press: did it connect then?)"
		fi
		echo -1 > "$(dongle_if)/poweroff"; wait_for 15 "controller gone" pad_down
	else check "controller didn't connect"; fi

	begin 5c "reset, controller switched off during the reload: nothing left behind"
	if pad_on; then
		printf '\n\033[1;33m>> In 3 s I reset the dongle. When you see GO, hold the Xbox button until the controller is off.\033[0m\n'
		sleep 3; usb_reset; printf '\033[1;33m   GO\033[0m\n'
		wait_for 60 "firmware ready after reset" is_ready
		echo "   waiting 75 s (pairing window + margin)"
		sleep 75
		echo "   now: clients=$(clients) pads=$(npads) pairing=$(pairing)"
		LED=$(yesno "Is the dongle's LED off?")
		F=""
		[[ $(clients) == 0 && $(npads) -eq 0 ]] || F="clients=$(clients) pads=$(npads), want 0/0 (if it reconnected before you switched it off, rerun STEPS=5)"
		[[ $(pairing) == 0 ]] || F="${F:+$F; }pairing still on"
		[[ $LED == y* ]] || F="${F:+$F; }LED not off"
		check "$F"
	else check "controller didn't connect"; fi

	begin 5d "reset again while the firmware is loading (x3)"
	F=""
	for d in 0.2 0.8 1.5; do
		usb_reset; sleep "$d"; usb_reset
		wait_for 60 "firmware ready" is_ready || { F="not ready after resets ${d}s apart"; break; }
		echo "   resets ${d}s apart: ready"
	done
	if [[ -z $F ]] && pad_on; then
		"$HELPER" rumble "$(pads | head -1)" 500
		echo -1 > "$(dongle_if)/poweroff"; wait_for 15 "controller gone" pad_down
	fi
	check "$F"
fi

# ======================================================================
if [[ " $STEPS " == *" 6 "* ]]; then
	mods_ready || die "dongle not ready"
	begin 6 "final unload with the controller on"
	pad_on || echo "   (no controller: unloading anyway)"
	mods_unload || echo "   unload failed"
	if [[ -w /sys/kernel/debug/kmemleak ]]; then
		echo "   kmemleak scan (twice, ~1 min)"
		echo scan > /sys/kernel/debug/kmemleak; sleep 30
		echo scan > /sys/kernel/debug/kmemleak
		cat /sys/kernel/debug/kmemleak > "$OUT/kmemleak.txt"
		N=$(grep -c '^unreferenced object' "$OUT/kmemleak.txt")
		X=$(grep -cE 'xone|gip_|mt76' "$OUT/kmemleak.txt")
		echo "   kmemleak: $N suspected leak(s), $X stack line(s) mention xone"
		check "$( ((X)) && echo "kmemleak: leaks with xone in the stack, see kmemleak.txt")"
	else
		echo "   kmemleak not available (boot with kmemleak=on to include it)"
		check
	fi
fi

# ======================================================================
say "Collecting"
sleep 2
journalctl -k -b -o short-monotonic > "$OUT/journal-k.log" 2>/dev/null
dmesg > "$OUT/dmesg.txt"
TAR="$OUT.tar.gz"
tar -czf "$TAR" -C "$(dirname "$OUT")" "$(basename "$OUT")"
say "Summary"
cat "$SUMMARY"
echo
echo "Send back: $TAR"
