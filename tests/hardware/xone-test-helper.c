// SPDX-License-Identifier: GPL-2.0
/*
 * xone-test-helper: two small tools for xone-debug-run.sh
 *
 *   xone-test-helper rumble /dev/input/eventN MS
 *       Rumble at full strength for MS milliseconds. The effect is re-uploaded
 *       and replayed every 20 ms with a changing strength, so the driver's
 *       rumble timer keeps being re-armed (the rumble-timer-after-remove fix) while the
 *       controller is switched off under it. Exits 0 when the time is up or
 *       the controller went away (ENODEV), 1 on any other error.
 *
 *   xone-test-helper reset /dev/bus/usb/BBB/DDD
 *       USBDEVFS_RESET: the kernel calls the driver's pre_reset/post_reset,
 *       the same callbacks as the driver's own self-reset
 *       (usb_queue_reset_device).
 *
 * Build: gcc -O2 -Wall -o xone-test-helper xone-test-helper.c
 */
#include <errno.h>
#include <fcntl.h>
#include <linux/input.h>
#include <linux/usbdevice_fs.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <time.h>
#include <unistd.h>

static long now_ms(void)
{
	struct timespec ts;

	clock_gettime(CLOCK_MONOTONIC, &ts);
	return ts.tv_sec * 1000L + ts.tv_nsec / 1000000L;
}

static int rumble(const char *path, long ms)
{
	struct ff_effect e;
	struct input_event ev;
	long end = now_ms() + ms;
	int fd, i = 0;

	fd = open(path, O_RDWR);
	if (fd < 0) {
		perror("rumble: open");
		return 1;
	}

	memset(&e, 0, sizeof(e));
	e.type = FF_RUMBLE;
	e.id = -1;
	e.replay.length = 1000;

	fprintf(stderr, "rumble: %ld ms on %s\n", ms, path);

	while (now_ms() < end) {
		e.u.rumble.strong_magnitude = (i & 1) ? 0xffff : 0xc000;
		e.u.rumble.weak_magnitude = (i & 1) ? 0xc000 : 0xffff;

		if (ioctl(fd, EVIOCSFF, &e) < 0)
			goto gone;

		memset(&ev, 0, sizeof(ev));
		ev.type = EV_FF;
		ev.code = e.id;
		ev.value = 1;
		if (write(fd, &ev, sizeof(ev)) != sizeof(ev))
			goto gone;

		usleep(20000);
		i++;
	}

	fprintf(stderr, "rumble: done (%d updates)\n", i);
	close(fd);
	return 0;

gone:
	if (errno == ENODEV) {
		fprintf(stderr, "rumble: controller went away after %d updates\n", i);
		close(fd);
		return 0;
	}
	perror("rumble");
	close(fd);
	return 1;
}

static int reset(const char *path)
{
	int fd = open(path, O_WRONLY);

	if (fd < 0) {
		perror("reset: open");
		return 1;
	}
	if (ioctl(fd, USBDEVFS_RESET, 0) < 0) {
		perror("reset: USBDEVFS_RESET");
		close(fd);
		return 1;
	}
	close(fd);
	return 0;
}

int main(int argc, char **argv)
{
	if (argc == 4 && !strcmp(argv[1], "rumble"))
		return rumble(argv[2], atol(argv[3]));
	if (argc == 3 && !strcmp(argv[1], "reset"))
		return reset(argv[2]);

	fprintf(stderr, "usage: %s rumble /dev/input/eventN MS\n"
			"       %s reset /dev/bus/usb/BBB/DDD\n", argv[0], argv[0]);
	return 2;
}
