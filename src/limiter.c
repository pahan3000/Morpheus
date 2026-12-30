// Morpheus's frame limiter: a minimal Vulkan layer. The cap is re-read from a small file
// ("<fps> early|late|hybrid"), so changing the cap or the method rebuilds nothing inside the game.
// The same library is LD_PRELOADed for OpenGL games (GLX / EGL swap hooks, at the end). No Vulkan / GL headers needed.
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

typedef void (*Fn)(void);
typedef Fn (*GPA)(void *, const char *);
typedef int (*CreateInst)(const void *, const void *, void **);
typedef int (*CreateDev)(void *, const void *, const void *, void **);
typedef int (*Present)(void *, const void *);
typedef struct Link { struct Link *next; GPA gipa; GPA gdpa; } Link;
typedef struct Info { int sType; const struct Info *next; int function; Link *link; } Info;

static pthread_mutex_t mu = PTHREAD_MUTEX_INITIALIZER;
#define N 32
static struct { void *key; void *inst; GPA gipa; } insts[N];
static struct { void *key; GPA gdpa; Present present; } devs[N];
static void *key_of(const void *h) { return *(void *const *)h; }  // loader dispatch table

static int64_t now_ns(void) {
    struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec * 1000000000LL + t.tv_nsec;
}
static int64_t interval, next_frame, checked;
static double period;            // exact nanoseconds per frame (1e9 / fps), not rounded
static int64_t sched_start, sched_n;  // the frame grid: slot n is sched_start + n * period
static int mode;                 // 0 early, 1 late, 2 hybrid
static int64_t gl_seen;          // last OpenGL swap: stops Zink's Vulkan present being paced a second time
static int64_t frame_start, est; // hybrid: when the game's frame began, and its predicted CPU time
static int64_t overshoot = 100000;  // how late a sleep tends to wake (ns), peak-hold with slow decay

// Sleeps to just before `until`, then spins the rest. Special K sizes that spin from the timer resolution
// (3.33 x the resolution); the Linux counterpart is the wake-up lateness measured right here: a sleep is
// asked to end `2 x overshoot` early (100 us .. 2 ms) and the spin covers the remainder.
#if defined(__x86_64__) || defined(__i386__)
#define RELAX() __builtin_ia32_pause()
#else
#define RELAX() ((void)0)
#endif
static void wait_until(int64_t until) {
    pthread_mutex_lock(&mu);
    int64_t spin = 2 * overshoot;
    pthread_mutex_unlock(&mu);
    if (spin < 100000) spin = 100000;
    if (spin > 2000000) spin = 2000000;
    if (until - now_ns() > spin) {
        int64_t s = until - spin;
        struct timespec t = { s / 1000000000LL, s % 1000000000LL };
        while (clock_nanosleep(CLOCK_MONOTONIC, TIMER_ABSTIME, &t, NULL) == EINTR) {}
        int64_t late = now_ns() - s;
        if (late < 0) late = 0;
        pthread_mutex_lock(&mu);
        overshoot = late > overshoot ? late : (overshoot * 15 + late) / 16;
        pthread_mutex_unlock(&mu);
    }
    while (now_ns() < until) RELAX();
}

// The next present slot on the frame grid (called with `mu` held). Like Special K's limiter the slots are
// start + n * exact-period, so rounding never drifts, and a late frame skips WHOLE slots: the grid keeps its
// phase instead of the schedule restarting from "now" (no burst of catch-up frames after a hitch). Only a
// long stall (over 60 frames), a stale or far-future slot starts a new grid.
static int64_t next_slot(int64_t now) {
    if (!sched_start) { sched_start = now; sched_n = 0; }
    else sched_n++;
    int64_t t = sched_start + (int64_t)((double)sched_n * period);
    if (t < now - interval) {
        int64_t missed = (now - t) / interval;
        if (missed > 60) { sched_start = now; sched_n = 0; t = now; }
        else { sched_n += missed; t = sched_start + (int64_t)((double)sched_n * period); }
    } else if (t > now + interval) {
        sched_start = now; sched_n = 0; t = now;
    }
    return t;
}

// Frame times for the performance log: with MORPHEUS_FRAMES_DIR set, one line a second goes to <dir>/<pid>:
//   <unix seconds> <frames> <average ms> <99th percentile ms> <worst ms> <frames over 50 ms> <average ms inside present>
#define FRAMES 2048
static float ft[FRAMES];
static int ft_n, ft_slow;
static int64_t ft_last, ft_since;
static double ft_sum, ft_present;
static float ft_worst;

static int by_value(const void *a, const void *b) {
    float x = *(const float *)a, y = *(const float *)b;
    return x < y ? -1 : x > y;
}

// called once per frame, with the time the previous present itself took
static void frame_mark(int64_t present_ns) {
    static const char *dir;
    static int asked;
    pthread_mutex_lock(&mu);
    if (!asked) { dir = getenv("MORPHEUS_FRAMES_DIR"); asked = 1; }
    if (!dir) { pthread_mutex_unlock(&mu); return; }
    int64_t now = now_ns();
    if (ft_last) {
        float ms = (float)((now - ft_last) / 1e6);
        if (ft_n < FRAMES) ft[ft_n++] = ms;
        ft_sum += ms;
        ft_present += present_ns / 1e6;
        if (ms > ft_worst) ft_worst = ms;
        if (ms > 50) ft_slow++;
    } else {
        ft_since = now;
    }
    ft_last = now;
    if (ft_n && (now - ft_since >= 1000000000LL || ft_n == FRAMES)) {
        qsort(ft, ft_n, sizeof ft[0], by_value);
        char path[1024];
        snprintf(path, sizeof path, "%s/%d", dir, (int)getpid());
        FILE *f = fopen(path, "a");
        if (f) {
            fprintf(f, "%lld %d %.2f %.2f %.2f %d %.2f\n", (long long)time(NULL), ft_n, ft_sum / ft_n,
                    ft[(ft_n - 1) * 99 / 100], ft_worst, ft_slow, ft_present / ft_n);
            fclose(f);
        }
        ft_n = ft_slow = 0; ft_sum = ft_present = 0; ft_worst = 0; ft_since = now;
    }
    pthread_mutex_unlock(&mu);
}

// Called twice per present: pass 0 before the real vkQueuePresentKHR, pass 1 after it.
// Early and late mean what MangoHud's fps_limit_method means (src/fps_limiter.h, vulkan.cpp, inject_glx.cpp):
//   early : waits in pass 0, before the present: smoothest frametimes. Special K's "Normal" mode waits here.
//   late  : waits in pass 1, after the present: lowest latency. Special K's "Low-Latency" mode waits here.
//   hybrid: waits in BOTH. Pass 0 holds the present on its slot like early. Pass 1 holds the next frame back until
//           (its slot - the game's predicted CPU time - a margin), so input is read as late as it safely can be.
static void pace(int pass) {
    pthread_mutex_lock(&mu);
    int64_t now = now_ns(), until = 0;
    if (now - checked > 250000000LL) {
        checked = now;
        const char *p = getenv("MORPHEUS_LIMIT_FILE");
        FILE *f = p ? fopen(p, "r") : NULL;
        if (f) {
            double fps = 0; char m[8] = "";
            if (fscanf(f, "%lf %7s", &fps, m) >= 1) {
                int64_t iv = fps > 0 ? (int64_t)(1e9 / fps) : 0;
                double pd = fps > 0 ? 1e9 / fps : 0;
                int md = !strcmp(m, "late") ? 1 : !strcmp(m, "hybrid") ? 2 : 0;
                // a new cap or a switch of method: start the schedule (and the prediction) again, so no
                // pass wakes up on a stale deadline (no burst, no stall)
                if (iv != interval || md != mode) { next_frame = 0; sched_start = 0; sched_n = 0; frame_start = 0; est = 0; }
                interval = iv;
                period = pd;
                mode = md;
            }
            fclose(f);
        }
    }
    int hybrid = mode == 2;
    if (interval > 0) {
        if (hybrid && pass == 1) {
            if (est > 0 && next_frame) {
                int64_t start = next_frame + interval - est - (500000 + est / 8);
                if (start > now) until = start;
            }
        } else if (hybrid || pass == mode) {
            if (hybrid && frame_start) {  // pass 0: how long the game worked since its frame began
                int64_t w = now - frame_start;
                if (w > interval) w = interval;
                est = est ? est - est / 16 + w / 16 : w;
                if (w > est) est = w;   // quick to believe a slower frame, slow to forget it
            }
            next_frame = next_slot(now);
            until = next_frame;
        }
    }
    pthread_mutex_unlock(&mu);
    if (until > now) wait_until(until);
    if (hybrid && pass == 1) {
        pthread_mutex_lock(&mu);
        frame_start = interval > 0 ? now_ns() : 0;
        pthread_mutex_unlock(&mu);
    }
}

static int QueuePresent(void *queue, const void *info) {
    Present next = NULL;
    pthread_mutex_lock(&mu);
    for (int i = 0; i < N; i++) if (devs[i].key == key_of(queue)) next = devs[i].present;
    pthread_mutex_unlock(&mu);
    if (!next) return -3;
    pthread_mutex_lock(&mu);
    int zink = gl_seen && now_ns() - gl_seen < 1000000000LL;
    pthread_mutex_unlock(&mu);
    if (zink) return next(queue, info);
    pace(0);
    int64_t before = now_ns();
    int r = next(queue, info);
    frame_mark(now_ns() - before);
    pace(1);
    return r;
}

static Info *chain(const void *ci, int stype) {
    Info *i = (Info *)((const Info *)ci)->next;
    while (i && !(i->sType == stype && i->function == 0)) i = (Info *)i->next;
    return i;
}
static int CreateInstance(const void *ci, const void *alloc, void **out) {
    Info *c = chain(ci, 47);
    if (!c) return -3;
    GPA gipa = c->link->gipa;
    c->link = c->link->next;
    CreateInst create = (CreateInst)gipa(NULL, "vkCreateInstance");
    int r = create(ci, alloc, out);
    if (r) return r;
    pthread_mutex_lock(&mu);
    for (int i = 0; i < N; i++)
        if (!insts[i].key || insts[i].key == key_of(*out)) {
            insts[i].key = key_of(*out); insts[i].inst = *out; insts[i].gipa = gipa; break;
        }
    pthread_mutex_unlock(&mu);
    return 0;
}
static int CreateDevice(void *phys, const void *ci, const void *alloc, void **out) {
    Info *c = chain(ci, 48);
    void *inst = NULL;
    pthread_mutex_lock(&mu);
    for (int i = 0; i < N; i++) if (insts[i].key == key_of(phys)) inst = insts[i].inst;
    pthread_mutex_unlock(&mu);
    if (!c) return -3;
    GPA gipa = c->link->gipa, gdpa = c->link->gdpa;
    c->link = c->link->next;
    CreateDev create = (CreateDev)gipa(inst, "vkCreateDevice");
    int r = create(phys, ci, alloc, out);
    if (r) return r;
    pthread_mutex_lock(&mu);
    for (int i = 0; i < N; i++)
        if (!devs[i].key || devs[i].key == key_of(*out)) {
            devs[i].key = key_of(*out); devs[i].gdpa = gdpa;
            devs[i].present = (Present)gdpa(*out, "vkQueuePresentKHR"); break;
        }
    pthread_mutex_unlock(&mu);
    return 0;
}

static Fn DeviceProc(void *dev, const char *name);
static Fn InstanceProc(void *inst, const char *name) {
    if (!strcmp(name, "vkGetInstanceProcAddr")) return (Fn)InstanceProc;
    if (!strcmp(name, "vkGetDeviceProcAddr")) return (Fn)DeviceProc;
    if (!strcmp(name, "vkCreateInstance")) return (Fn)CreateInstance;
    if (!strcmp(name, "vkCreateDevice")) return (Fn)CreateDevice;
    if (!inst) return NULL;
    GPA next = NULL;
    pthread_mutex_lock(&mu);
    for (int i = 0; i < N; i++) if (insts[i].key == key_of(inst)) next = insts[i].gipa;
    pthread_mutex_unlock(&mu);
    return next ? next(inst, name) : NULL;
}
static Fn DeviceProc(void *dev, const char *name) {
    if (!strcmp(name, "vkGetDeviceProcAddr")) return (Fn)DeviceProc;
    GPA next = NULL;
    pthread_mutex_lock(&mu);
    for (int i = 0; i < N; i++) if (devs[i].key == key_of(dev)) next = devs[i].gdpa;
    pthread_mutex_unlock(&mu);
    if (!next) return NULL;
    Fn real = next(dev, name);
    return real && !strcmp(name, "vkQueuePresentKHR") ? (Fn)QueuePresent : real;
}

struct Negotiate { int sType; void *pNext; uint32_t version; Fn gipa, gdpa, gpdpa; };
__attribute__((visibility("default"))) int vkNegotiateLoaderLayerInterfaceVersion(struct Negotiate *n) {
    if (n->version > 2) n->version = 2;
    n->gipa = (Fn)InstanceProc; n->gdpa = (Fn)DeviceProc; n->gpdpa = NULL;
    return 0;
}

// ---- OpenGL: LD_PRELOAD hooks on the buffer swap. Games reach it by linking, by glX/eglGetProcAddress, or by
// dlopen + dlsym (SDL, GLFW), so all three are caught. ----
#define EXPORT __attribute__((visibility("default")))
typedef void *(*Dlsym)(void *, const char *);
static Dlsym real_dlsym(void) {
    static Dlsym f;
    const char *v[] = { "GLIBC_2.34", "GLIBC_2.2.5", "GLIBC_2.0" };
    for (int i = 0; i < 3 && !f; i++) f = (Dlsym)dlvsym(RTLD_NEXT, "dlsym", v[i]);
    return f;
}
static void *got[6];  // the real functions as the game's own lookups returned them
static const char *const names[6] = { "glXSwapBuffers", "eglSwapBuffers", "glXGetProcAddress", "glXGetProcAddressARB",
                                      "eglGetProcAddress", "glXSwapBuffersMscOML" };
// The next one in line (MangoHud or libGL); else what the game looked up; else the library if it is loaded.
static void *real_of(int i) {
    Dlsym d = real_dlsym();
    void *f = d(RTLD_NEXT, names[i]);
    if (!f) f = got[i];
    if (!f) {
        void *lib = dlopen(names[i][0] == 'e' ? "libEGL.so.1" : "libGL.so.1", RTLD_LAZY | RTLD_NOLOAD);
        if (lib) { f = d(lib, names[i]); dlclose(lib); }
    }
    return f;
}
static __thread int in_swap;  // a swap that calls another swap is paced once
static void swap_begin(void) {
    if (in_swap++) return;
    pthread_mutex_lock(&mu);
    gl_seen = now_ns();
    pthread_mutex_unlock(&mu);
    pace(0);
}
static void swap_end(void) { if (!--in_swap) pace(1); }

EXPORT void glXSwapBuffers(void *dpy, unsigned long drawable) {
    void (*f)(void *, unsigned long) = (void (*)(void *, unsigned long))real_of(0);
    if (!f) return;
    swap_begin(); int64_t before = now_ns(); f(dpy, drawable); if (in_swap == 1) frame_mark(now_ns() - before); swap_end();
}
EXPORT unsigned int eglSwapBuffers(void *dpy, void *surface) {
    unsigned int (*f)(void *, void *) = (unsigned int (*)(void *, void *))real_of(1);
    if (!f) return 0;
    swap_begin(); int64_t before = now_ns(); unsigned int r = f(dpy, surface); if (in_swap == 1) frame_mark(now_ns() - before); swap_end();
    return r;
}
EXPORT int64_t glXSwapBuffersMscOML(void *dpy, unsigned long drawable, int64_t msc, int64_t div, int64_t rem) {
    int64_t (*f)(void *, unsigned long, int64_t, int64_t, int64_t) =
        (int64_t (*)(void *, unsigned long, int64_t, int64_t, int64_t))real_of(5);
    if (!f) return -1;
    swap_begin(); int64_t before = now_ns(); int64_t r = f(dpy, drawable, msc, div, rem); if (in_swap == 1) frame_mark(now_ns() - before); swap_end();
    return r;
}
static void *hook_of(const char *name, void *real);
static void *proc(int i, const char *name) {
    void *(*f)(const char *) = (void *(*)(const char *))real_of(i);
    void *r = f ? f(name) : NULL;
    return r ? hook_of(name, r) : NULL;
}
EXPORT void *glXGetProcAddress(const unsigned char *n) { return proc(2, (const char *)n); }
EXPORT void *glXGetProcAddressARB(const unsigned char *n) { return proc(3, (const char *)n); }
EXPORT void *eglGetProcAddress(const char *n) { return proc(4, n); }
static void *hook_of(const char *name, void *real) {
    void *const mine[6] = { (void *)glXSwapBuffers, (void *)eglSwapBuffers, (void *)glXGetProcAddress,
                            (void *)glXGetProcAddressARB, (void *)eglGetProcAddress, (void *)glXSwapBuffersMscOML };
    for (int i = 0; i < 6; i++)
        if (!strcmp(name, names[i])) {
            if (real != mine[i]) got[i] = real;
            return mine[i];
        }
    return real;
}
EXPORT void *dlsym(void *handle, const char *name) {
    Dlsym d = real_dlsym();
    // everything else is handed straight on (a tail call, so RTLD_NEXT still means "after the caller")
    if (handle == RTLD_NEXT || (strncmp(name, "glX", 3) && strncmp(name, "egl", 3))) return d(handle, name);
    void *r = d(handle, name);
    return r ? hook_of(name, r) : NULL;
}
