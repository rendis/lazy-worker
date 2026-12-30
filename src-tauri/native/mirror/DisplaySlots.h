// Each host is a separate process. Reserve both identities even when only the first
// screen is needed: the second is decided after WindowServer brings the first online.
#pragma once
#include <errno.h>
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <sys/file.h>
#include <unistd.h>

enum { LWMirrorSlots = 32 };
// Odd for the screen of the app and even for the desk, and outside the range that a PID gave the versions before.
enum { LWMirrorFirstSerial = 0x4c570001 };
typedef struct {
    int fd;
    uint32_t primary;
    uint32_t desk;
} LWMirrorPair;

// Never unlink a slot file: another helper might already have the same inode open.
// The host keeps the winning descriptor until process exit, including on SIGKILL.
// A previous display can still be online briefly after its owner has exited.
static inline LWMirrorPair LWReserveMirrorPair(const char *directory,
                                               int (*online)(uint32_t, uint32_t)) {
    LWMirrorPair result = { -1, 0, 0 };
    int dir = open(directory, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC);
    if (dir < 0) return result;
    for (unsigned slot = 0; slot < LWMirrorSlots; ++slot) {
        char name[32];
        snprintf(name, sizeof name, "display-%u.lock", slot);
        int fd = openat(dir, name, O_CREAT | O_RDWR | O_NOFOLLOW | O_CLOEXEC, 0600);
        if (fd < 0) break;
        if (flock(fd, LOCK_EX | LOCK_NB) < 0) {
            int error = errno;
            close(fd);
            if (error == EWOULDBLOCK) continue;
            break;
        }
        uint32_t primary = LWMirrorFirstSerial + 2 * slot;
        int busy = online(primary, primary + 1);
        if (busy == 0) {
            result = (LWMirrorPair){ fd, primary, primary + 1 };
            break;
        }
        close(fd);
        if (busy < 0) break;
    }
    close(dir);
    return result;
}
