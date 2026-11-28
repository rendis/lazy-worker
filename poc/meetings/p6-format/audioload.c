// Audio stand-in for P6: a thread that must finish a small job in every 10 ms period, the way a
// call's audio path processes 10 ms buffers. It counts periods whose job ends after the period
// ends (missed deadlines) and records how late it wakes up.
//
// Usage: audioload SECONDS [rt]    rt: ask for a Mach time-constraint (real-time) thread, as
// Core Audio's I/O thread has. Prints one JSON line.

#include <mach/mach.h>
#include <mach/mach_time.h>
#include <mach/thread_policy.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static mach_timebase_info_data_t tb;
static uint64_t ns_to_abs(uint64_t ns) { return ns * tb.denom / tb.numer; }
static double abs_to_ms(uint64_t a) { return (double)a * tb.numer / tb.denom / 1e6; }
static int cmp(const void *a, const void *b) {
    double x = *(const double *)a, y = *(const double *)b;
    return (x > y) - (x < y);
}

int main(int argc, char **argv) {
    if (argc < 2) { fprintf(stderr, "usage: audioload SECONDS [rt]\n"); return 2; }
    mach_timebase_info(&tb);
    int seconds = atoi(argv[1]);
    int rt = argc > 2 && strcmp(argv[2], "rt") == 0;
    const uint64_t period = ns_to_abs(10000000);  // 10 ms
    if (rt) {
        thread_time_constraint_policy_data_t p = {(uint32_t)period, (uint32_t)ns_to_abs(2000000),
                                                  (uint32_t)ns_to_abs(5000000), 1};
        kern_return_t k = thread_policy_set(mach_thread_self(), THREAD_TIME_CONSTRAINT_POLICY,
                                            (thread_policy_t)&p, THREAD_TIME_CONSTRAINT_POLICY_COUNT);
        if (k != KERN_SUCCESS) fprintf(stderr, "time-constraint policy failed: %d\n", k);
    }
    int n = seconds * 100, missed = 0;
    double *late = calloc((size_t)n, sizeof *late), *work = calloc((size_t)n, sizeof *work);
    float buf[960];  // 10 ms of 48 kHz stereo
    volatile float sink = 0;
    uint64_t next = mach_absolute_time() + period;
    for (int i = 0; i < n; i++) {
        mach_wait_until(next);
        uint64_t woke = mach_absolute_time();
        // The job: a few filter passes over the buffer, well under 1 ms on an idle core.
        for (int r = 0; r < 60; r++) {
            float y = 0;
            for (int s = 0; s < 960; s++) {
                buf[s] = sinf((float)(s + r + i)) * 0.5f;
                y = 0.9f * y + 0.1f * buf[s];
                buf[s] = y;
            }
            sink += buf[959];
        }
        uint64_t done = mach_absolute_time();
        late[i] = abs_to_ms(woke - next);
        work[i] = abs_to_ms(done - woke);
        if (done > next + period) missed++;
        next += period;
        if (mach_absolute_time() > next) next = mach_absolute_time() + period;  // skip lost periods
    }
    qsort(late, (size_t)n, sizeof *late, cmp);
    qsort(work, (size_t)n, sizeof *work, cmp);
    printf("{\"periods\":%d,\"missed\":%d,\"late_p50_ms\":%.3f,\"late_p99_ms\":%.3f,\"late_max_ms\":%.3f,"
           "\"work_p50_ms\":%.3f,\"work_p99_ms\":%.3f,\"work_max_ms\":%.3f,\"rt\":%s}\n",
           n, missed, late[n / 2], late[n * 99 / 100], late[n - 1], work[n / 2], work[n * 99 / 100],
           work[n - 1], rt ? "true" : "false");
    return 0;
}
