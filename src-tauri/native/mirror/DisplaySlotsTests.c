// No WindowServer or display devices. The only files are in the test's temporary directory.
#include "DisplaySlots.h"
#include <assert.h>
#include <signal.h>
#include <sys/wait.h>

static uint32_t lingering;

static int online(uint32_t primary, uint32_t desk) {
    return primary == lingering || desk == lingering;
}

static int unavailable(uint32_t primary, uint32_t desk) {
    (void)primary;
    (void)desk;
    return -1;
}

static LWMirrorPair take(const char *dir) {
    LWMirrorPair pair = LWReserveMirrorPair(dir, online);
    assert(pair.fd >= 0 && (fcntl(pair.fd, F_GETFD) & FD_CLOEXEC));
    assert((pair.primary & 1) && pair.desk == pair.primary + 1);
    return pair;
}

int main(int argc, char **argv) {
    assert(argc == 2);
    const char *dir = argv[1];
    LWMirrorPair first = take(dir);
    close(first.fd);
    for (int i = 0; i < 1000; ++i) {
        LWMirrorPair next = take(dir);
        assert(next.primary == first.primary && next.desk == first.desk);
        close(next.fd);
    }

    // The previous helper is gone but the desk is still visible to Core Graphics.
    lingering = first.desk;
    LWMirrorPair next = take(dir);
    assert(next.primary != first.primary);
    close(next.fd);
    lingering = 0;
    assert(LWReserveMirrorPair(dir, unavailable).fd < 0);

    // A real second process owns the first pair. No sleeps or display calls.
    int ready[2], lifetime[2];
    assert(pipe(lifetime) == 0);
    assert(pipe(ready) == 0);
    pid_t child = fork();
    assert(child >= 0);
    if (child == 0) {
        close(ready[0]);
        close(lifetime[1]);
        LWMirrorPair held = take(dir);
        assert(held.primary == first.primary);
        assert(write(ready[1], "x", 1) == 1);
        char unused;
        (void)read(lifetime[0], &unused, 1); // EOF if the parent fails a check.
        _exit(1);
    }
    close(lifetime[0]);
    close(ready[1]);
    char byte;
    assert(read(ready[0], &byte, 1) == 1);
    close(ready[0]);
    next = take(dir);
    assert(next.primary != first.primary);
    assert(kill(child, SIGKILL) == 0);
    int status;
    assert(waitpid(child, &status, 0) == child && WIFSIGNALED(status));
    close(lifetime[1]);
    LWMirrorPair back = take(dir);
    assert(back.primary == first.primary);
    close(back.fd);
    close(next.fd);

    LWMirrorPair all[LWMirrorSlots];
    for (int i = 0; i < LWMirrorSlots; ++i) {
        all[i] = take(dir);
        for (int j = 0; j < i; ++j) assert(all[i].primary != all[j].primary);
    }
    assert(LWReserveMirrorPair(dir, online).fd < 0);
    for (int i = 0; i < LWMirrorSlots; ++i) close(all[i].fd);
    puts("1000 reconnects, lingering display, query failure, concurrent hosts, crash recovery and capacity passed");
}
