# Debug-kernel run

Goal: run, under Fedora's `kernel-debug` (KASAN, lockdep, atomic-sleep and timer-object checks), the fixes in
`main` that were built but never run, with the `045e:02e6` dongle and the Elite Series 1 pad.

| Commit | What it fixes | Exercised by | Pass looks like |
|---|---|---|---|
| `3c2d5a7` auth: GFP_ATOMIC in the transcript export | lockdep "inconsistent lock state (fs_reclaim)" on the 1st connection | step 2 (3 connections), and every later connection | no lockdep report at any connection |
| `b016a89` auth: export buffer sized with `statesize` | KASAN slab-out-of-bounds in `__crypto_sha256_export` on the 2nd connection | step 2 | no KASAN report at connections 2 and 3 |
| `54a636d` confirmed MCU commands (mutex + wait + resend) | sleeps while sending firmware commands, so any atomic caller would be a bug | every step: firmware init (1, 4, 5), set key (2), remove client and LED (3), pairing (5) | no "sleeping function called from invalid context", no lockdep; `failed` stays 0 in the MCU stats line |
| `9d099db` reset forgets clients and pairing | after a self-reset: pairing on forever (LED blinking), ghost client slots | step 5 (USB reset: same `pre_reset`/`post_reset` as the self-reset) | 5a: pairing off ~60 s after the reset; 5b: 0 slots right after, 1 pad after reconnect; 5c: nothing left, LED off; 5d: no report when resetting mid-load |
| `d0083aa` rumble timer after remove | rumble re-arming a timer on a freed gamepad | steps 3 and 4 | no ODEBUG / KASAN use-after-free |
| `90dadc7` auth callback under `drv_lock` | auth finishing while the driver unbinds | every connection takes the lock (steps 2 to 5); the race itself isn't forced | no lockdep report, no hung task |
| `4b0283d` OUT buffer error paths | use-after-free when a send to the pad fails | only on a failed send; steps 3c and 6 may hit it | no KASAN use-after-free |

Why a USB reset stands in for the self-reset: the driver's self-reset is `usb_queue_reset_device()`, which runs
`usb_reset_device()` from a work item. `USBDEVFS_RESET` runs the same function, so the driver goes through the
same `pre_reset` → reset → `post_reset`. What it doesn't cover is the decision to reset (address read-back), which
needs the firmware to misbehave on its own (about 1 session in 10).

## Before you start

1. The Fedora 45 VM with `kernel-debug` from the 2026-11-22 run, booted with `kasan_multi_shot`
   (and `kmemleak=on` if you want the leak scan in step 6).
   `sudo grubby --update-kernel=ALL --args="kasan_multi_shot kmemleak=on"`
2. `kernel-debug-devel`, `gcc`, `make`, `git`, `usbutils` in the VM.
3. A xonedo checkout of `main` in the VM (`git fetch && git checkout main && git pull`).
4. The lesson from last time: keep the host's driver off the dongle (blacklist `xone_dongle` on the host for the
   test, or unplug and plug the dongle only once the VM is up), and give qemu a freshly plugged dongle.
   Fresh boot of the VM too: lockdep switches itself off after its first report, so the script refuses to start
   if something was already reported since boot.
5. The pad is already paired with this dongle and switched off.

## Running it

From the checkout in the VM:

```
sudo tests/hardware/xone-debug-run.sh ~/xonedo
```

It builds with `make debug`, loads the tree's modules with `insmod` (and checks the loaded `xone_dongle` is that
build), records the whole kernel log, and walks through the steps. It tells you when to switch the pad on or
off, and asks two or three yes/no questions about the dongle's LED. About 25 minutes.

| Step | What happens | What you do |
|---|---|---|
| 1 | load, then 5 unload/load cycles with no pad | nothing |
| 2.1–2.3 | 3 connections: connect, short rumble, driver powers the pad off | press the Xbox button 3 times when asked |
| 3a | rumble (effect updated every 20 ms), driver powers the pad off mid-rumble | switch the pad on |
| 3b | rumble, you switch the pad off mid-rumble | hold the Xbox button ~6 s |
| 3c | rumble, you pull the batteries (radio loss) | optional: answer n to skip |
| 4 | unload all modules while it rumbles, load, reconnect | switch the pad on twice |
| 5a | turn pairing on, USB reset, check pairing ends by itself | say whether the LED stopped blinking |
| 5b | USB reset with the pad connected: slots gone at once, pad back by itself, once | switch the pad on |
| 5c | USB reset, you switch the pad off during the reload; 75 s later nothing must remain | hold the Xbox button at GO; LED question |
| 5d | two resets 0.2 / 0.8 / 1.5 s apart (reset during the firmware load), then a connection | switch the pad on |
| 6 | unload with the pad on; kmemleak scan if enabled | switch the pad on |

Only some steps: `sudo STEPS="2 5" tests/hardware/xone-debug-run.sh ~/xonedo`. Skip the rebuild: `SKIP_BUILD=1`.

## Reading the result

Each step prints one line, also in `summary.txt`:

- `OK`: no kernel report and the expectation held.
- `FLAG`: KASAN, lockdep, UBSAN, ODEBUG, a hung task or another splat in that step. "(trace mentions xone)"
  means it's very likely ours. The step's kernel log is in `steps/<step>.log`.
- `FAIL`: no splat, but the driver didn't do what the fix promises (pairing still on, ghost slot, pad missing).
- `note`: driver messages worth a look (MCU resends or failures, a self-reset, firmware errors), and the last
  MCU stats line of the step.

If step 5 says the firmware isn't ready after the reset and the log is full of `-121`/`-71`, that's most likely
qemu's passthrough losing the chip (as on 2026-11-22), not the driver. Replug the dongle on the host and rerun
`STEPS=5`. If it repeats, the same reset on bare-metal Bazzite (normal kernel) tells the two apart:
`gcc -O2 -o xone-test-helper tests/hardware/xone-test-helper.c`, then
`sudo ./xone-test-helper reset /dev/bus/usb/BBB/DDD` with the numbers from `lsusb -d 045e:02e6`.

## What to send back

The script ends with `Send back: /root/xone-debug-run-<date>.tar.gz`. Attach that file to the report (or the Claude thread). It holds the
full kernel log, per-step slices, the summary, the build log, the environment (kernel, cmdline, git HEAD) and the
kmemleak report.
