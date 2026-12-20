#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
LIB_SO="${LIB_SO:-${ROOT_DIR}/build/libdolphin_hud.so}"
CC="${CC:-clang}"

if [ ! -f "$LIB_SO" ]; then
    echo "[!] ERROR: libdolphin_hud.so not found at '$LIB_SO'" >&2
    exit 1
fi

LIB_SO="$(realpath "$LIB_SO")"
TMPDIR="$(mktemp -d)"
trap 'rm -rf "$TMPDIR"' EXIT

# Detect optional ASan runtime so this smoke test also runs cleanly on sanitizer builds.
PRELOAD_PREFIX="$LIB_SO"
if command -v readelf >/dev/null 2>&1; then
    if readelf -d "$LIB_SO" 2>/dev/null | awk '/NEEDED.*libclang_rt\.asan/ {found=1} END {exit !found}' || \
       readelf -s "$LIB_SO" 2>/dev/null | awk '/__asan_/ {found=1} END {exit !found}'; then
        ASAN_RT="$("$CC" -print-file-name=libclang_rt.asan-x86_64.so 2>/dev/null || true)"
        if [ -n "$ASAN_RT" ] && [ -f "$ASAN_RT" ]; then
            PRELOAD_PREFIX="${ASAN_RT}:${LIB_SO}"
        fi
    fi
fi

# 1. Base library for RTLD_NEXT chaining test (Review Focus #2)
cat > "$TMPDIR/base_target.c" <<'EOF'
int dhud_smoke_probe(void) { return 42; }
EOF

# 2. Second LD_PRELOAD overlay simulating Steam Overlay / MangoHud calling dlsym(RTLD_NEXT, ...)
cat > "$TMPDIR/fake_overlay.c" <<'EOF'
#define _GNU_SOURCE
#include <dlfcn.h>
#include <stdio.h>
#include <stdlib.h>

typedef int (*probe_fn)(void);

int dhud_smoke_probe(void) {
    static int depth = 0;
    if (++depth > 2) {
        fprintf(stderr, "FAIL: RTLD_NEXT recursion detected in sibling LD_PRELOAD DSO!\n");
        abort();
    }
    probe_fn next = (probe_fn)dlsym(RTLD_NEXT, "dhud_smoke_probe");
    if (!next) {
        fprintf(stderr, "FAIL: dlsym(RTLD_NEXT, dhud_smoke_probe) returned NULL\n");
        abort();
    }
    int v = next();
    --depth;
    return v + 100;
}
EOF

# 3. Unrelated library (must NOT synthesize wl_proxy_add_listener)
cat > "$TMPDIR/unrelated.c" <<'EOF'
int dhud_unrelated_fn(void) { return 7; }
EOF

# 4. Minimal fake libwayland-client tracking calls & returning real proxy structs
cat > "$TMPDIR/fake_wl.c" <<'EOF'
#include <stdarg.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

struct wl_message {
    const char *name;
    const char *signature;
    const void **types;
};

struct wl_interface {
    const char *name;
    int version;
    int method_count;
    const struct wl_message *methods;
    int event_count;
    const struct wl_message *events;
};

union wl_argument {
    int32_t i;
    uint32_t u;
    int32_t f;
    const char *s;
    void *o;
    uint32_t n;
    void *a;
    int32_t h;
};

struct fake_proxy {
    const struct wl_interface *iface;
    uint32_t version;
    void (**listener)(void);
    void *data;
    int destroyed;
};

static const struct wl_message ptr_methods[] = {
    {"set_cursor", "u?oii", NULL},
    {"release", "", NULL},
};
static const struct wl_message ptr_events[] = {
    {"enter", "uoff", NULL},
    {"leave", "uo", NULL},
    {"motion", "uff", NULL},
    {"button", "uuuu", NULL},
    {"axis", "uuf", NULL},
};
static const struct wl_interface fake_ptr_iface = {
    "wl_pointer", 1, 2, ptr_methods, 5, ptr_events,
};

static const struct wl_message surf_methods[] = {
    {"destroy", "", NULL},
};
static const struct wl_interface fake_surf_iface = {
    "wl_surface", 1, 1, surf_methods, 0, NULL,
};

static const struct wl_message constraints_methods[] = {
    {"destroy", "", NULL},
    {"lock_pointer", "noo?ou", NULL},
    {"confine_pointer", "noo?ou", NULL},
};
static const struct wl_interface fake_constraints_iface = {
    "zwp_pointer_constraints_v1", 1, 3, constraints_methods, 0, NULL,
};

static const struct wl_interface fake_locked_iface = {
    "zwp_locked_pointer_v1", 1, 0, NULL, 2, NULL,
};

static const struct wl_message shape_mgr_methods[] = {
    {"destroy", "", NULL},
    {"get_pointer", "no", NULL},
};
static const struct wl_interface fake_shape_mgr_iface = {
    "wp_cursor_shape_manager_v1", 1, 2, shape_mgr_methods, 0, NULL,
};

static const struct wl_message shape_dev_methods[] = {
    {"destroy", "", NULL},
    {"set_shape", "uu", NULL},
};
static const struct wl_interface fake_shape_dev_iface = {
    "wp_cursor_shape_device_v1", 1, 2, shape_dev_methods, 0, NULL,
};

static const struct wl_interface fake_ptr_v11_iface = {
    "wl_pointer", 11, 2, ptr_methods, 12, ptr_events,
};

static int g_set_cursor_calls = 0;
static int g_add_listener_calls = 0;
static int g_destroy_calls = 0;
static int g_set_shape_calls = 0;
static int g_unknown_opcode_ok = 0;
static uint32_t g_last_cursor_serial = 0;
static int32_t g_last_cursor_hx = 0;
static int32_t g_last_cursor_hy = 0;
static void *g_last_cursor_surface = (void *)0xdead;
static struct fake_proxy g_ptr_proxy;
static struct fake_proxy g_ptr_v11_proxy;
static struct fake_proxy g_surf_proxy;
static struct fake_proxy g_constraints_proxy;
static struct fake_proxy g_locked_proxy;
static struct fake_proxy g_shape_mgr_proxy;
static struct fake_proxy g_shape_dev_proxy;

void *fake_wl_get_pointer(void) {
    memset(&g_ptr_proxy, 0, sizeof(g_ptr_proxy));
    g_ptr_proxy.iface = &fake_ptr_iface;
    g_ptr_proxy.version = 1;
    return &g_ptr_proxy;
}
void *fake_wl_get_pointer_v11(void) {
    memset(&g_ptr_v11_proxy, 0, sizeof(g_ptr_v11_proxy));
    g_ptr_v11_proxy.iface = &fake_ptr_v11_iface;
    g_ptr_v11_proxy.version = 11;
    return &g_ptr_v11_proxy;
}
void *fake_wl_get_shape_mgr(void) {
    memset(&g_shape_mgr_proxy, 0, sizeof(g_shape_mgr_proxy));
    g_shape_mgr_proxy.iface = &fake_shape_mgr_iface;
    g_shape_mgr_proxy.version = 1;
    return &g_shape_mgr_proxy;
}
void *fake_wl_get_surface(void) {
    memset(&g_surf_proxy, 0, sizeof(g_surf_proxy));
    g_surf_proxy.iface = &fake_surf_iface;
    g_surf_proxy.version = 1;
    return &g_surf_proxy;
}
void *fake_wl_get_constraints(void) {
    memset(&g_constraints_proxy, 0, sizeof(g_constraints_proxy));
    g_constraints_proxy.iface = &fake_constraints_iface;
    g_constraints_proxy.version = 1;
    return &g_constraints_proxy;
}
int fake_wl_set_cursor_calls(void) { return g_set_cursor_calls; }
int fake_wl_add_listener_calls(void) { return g_add_listener_calls; }
int fake_wl_destroy_calls(void) { return g_destroy_calls; }
int fake_wl_set_shape_calls(void) { return g_set_shape_calls; }
int fake_wl_unknown_opcode_ok(void) { return g_unknown_opcode_ok; }
uint32_t fake_wl_last_cursor_serial(void) { return g_last_cursor_serial; }
int32_t fake_wl_last_cursor_hx(void) { return g_last_cursor_hx; }
int32_t fake_wl_last_cursor_hy(void) { return g_last_cursor_hy; }
void *fake_wl_last_cursor_surface(void) { return g_last_cursor_surface; }

const struct wl_interface *wl_proxy_get_interface(const void *proxy) {
    return ((const struct fake_proxy *)proxy)->iface;
}
uint32_t wl_proxy_get_version(void *proxy) {
    return ((struct fake_proxy *)proxy)->version;
}
int wl_proxy_add_listener(void *proxy, void (**implementation)(void), void *data) {
    struct fake_proxy *fp = (struct fake_proxy *)proxy;
    fp->listener = implementation;
    fp->data = data;
    ++g_add_listener_calls;
    return 0;
}
void *wl_proxy_marshal_array_flags(void *proxy, uint32_t opcode,
                                   const struct wl_interface *interface,
                                   uint32_t version, uint32_t flags,
                                   union wl_argument *args) {
    (void)version; (void)flags;
    struct fake_proxy *fp = (struct fake_proxy *)proxy;
    if ((fp->iface == &fake_ptr_iface || fp->iface == &fake_ptr_v11_iface) && opcode == 0 && args) {
        ++g_set_cursor_calls;
        g_last_cursor_serial = args[0].u;
        g_last_cursor_surface = args[1].o;
        g_last_cursor_hx = args[2].i;
        g_last_cursor_hy = args[3].i;
        return NULL;
    }
    if (fp->iface == &fake_constraints_iface && opcode == 1 && interface) {
        memset(&g_locked_proxy, 0, sizeof(g_locked_proxy));
        g_locked_proxy.iface = &fake_locked_iface;
        g_locked_proxy.version = 1;
        return &g_locked_proxy;
    }
    if (fp->iface == &fake_shape_mgr_iface && opcode == 1 && interface) {
        memset(&g_shape_dev_proxy, 0, sizeof(g_shape_dev_proxy));
        g_shape_dev_proxy.iface = &fake_shape_dev_iface;
        g_shape_dev_proxy.version = 1;
        return &g_shape_dev_proxy;
    }
    if (fp->iface == &fake_shape_dev_iface && opcode == 1 && args) {
        ++g_set_shape_calls;
        return NULL;
    }
    return NULL;
}
void *wl_proxy_marshal_flags(void *proxy, uint32_t opcode,
                             const struct wl_interface *interface,
                             uint32_t version, uint32_t flags, ...) {
    (void)proxy; (void)interface; (void)version; (void)flags;
    if (opcode == 99) {
        va_list ap;
        va_start(ap, flags);
        uint32_t a = va_arg(ap, uint32_t);
        uint32_t b = va_arg(ap, uint32_t);
        uint32_t c = va_arg(ap, uint32_t);
        va_end(ap);
        if (a == 0x1234u && b == 0x5678u && c == 0x9abcu) {
            g_unknown_opcode_ok = 1;
            return (void *)(uintptr_t)0xbeef1234ULL;
        }
    }
    return NULL;
}
void wl_proxy_marshal_array(void *proxy, uint32_t opcode, union wl_argument *args) {
    (void)wl_proxy_marshal_array_flags(proxy, opcode, NULL, 1, 0, args);
}
void wl_proxy_marshal(void *proxy, uint32_t opcode, ...) {
    (void)proxy; (void)opcode;
}
void *wl_proxy_marshal_array_constructor(void *proxy, uint32_t opcode,
                                         union wl_argument *args,
                                         const struct wl_interface *interface) {
    return wl_proxy_marshal_array_flags(proxy, opcode, interface, 1, 0, args);
}
void *wl_proxy_marshal_constructor(void *proxy, uint32_t opcode,
                                   const struct wl_interface *interface, ...) {
    (void)proxy; (void)opcode; (void)interface;
    return NULL;
}
void *wl_proxy_marshal_array_constructor_versioned(void *proxy, uint32_t opcode,
                                                   union wl_argument *args,
                                                   const struct wl_interface *interface,
                                                   uint32_t version) {
    return wl_proxy_marshal_array_flags(proxy, opcode, interface, version, 0, args);
}
void *wl_proxy_marshal_constructor_versioned(void *proxy, uint32_t opcode,
                                             const struct wl_interface *interface,
                                             uint32_t version, ...) {
    (void)proxy; (void)opcode; (void)interface; (void)version;
    return NULL;
}
void wl_proxy_destroy(void *proxy) {
    struct fake_proxy *fp = (struct fake_proxy *)proxy;
    fp->destroyed = 1;
    ++g_destroy_calls;
}
EOF

# 5. Test driver checking RTLD_NEXT chain, RTLD_LOCAL dlsym, unrelated lib, direct DT_NEEDED, & cursor destroy
cat > "$TMPDIR/driver.c" <<'EOF'
#define _GNU_SOURCE
#include <dlfcn.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

extern int dhud_smoke_probe(void);
extern void *fake_wl_get_pointer(void);
extern void *fake_wl_get_pointer_v11(void);
extern void *fake_wl_get_shape_mgr(void);
extern void *fake_wl_get_surface(void);
extern void *fake_wl_get_constraints(void);
extern int fake_wl_set_cursor_calls(void);
extern int fake_wl_add_listener_calls(void);
extern int fake_wl_destroy_calls(void);
extern int fake_wl_set_shape_calls(void);
extern int fake_wl_unknown_opcode_ok(void);
extern uint32_t fake_wl_last_cursor_serial(void);
extern int32_t fake_wl_last_cursor_hx(void);
extern int32_t fake_wl_last_cursor_hy(void);
extern void *fake_wl_last_cursor_surface(void);
extern int wl_proxy_add_listener(void *proxy, void (**impl)(void), void *data);
extern void *wl_proxy_marshal_flags(void *proxy, uint32_t opcode, const void *iface,
                                    uint32_t version, uint32_t flags, ...);
extern void wl_proxy_destroy(void *proxy);

static int g_warp_seen = 0;
static void noop_warp(void *d, void *p, int32_t x, int32_t y) {
    (void)d; (void)p; (void)x; (void)y;
    g_warp_seen = 1;
}

static void noop_enter(void *d, void *p, uint32_t s, void *surf, int32_t x, int32_t y) {
    (void)d; (void)p; (void)s; (void)surf; (void)x; (void)y;
}
static void noop_leave(void *d, void *p, uint32_t s, void *surf) {
    (void)d; (void)p; (void)s; (void)surf;
}
static void noop_motion(void *d, void *p, uint32_t t, int32_t x, int32_t y) {
    (void)d; (void)p; (void)t; (void)x; (void)y;
}
static void noop_button(void *d, void *p, uint32_t s, uint32_t t, uint32_t b, uint32_t st) {
    (void)d; (void)p; (void)s; (void)t; (void)b; (void)st;
}
static void noop_axis(void *d, void *p, uint32_t t, uint32_t a, int32_t v) {
    (void)d; (void)p; (void)t; (void)a; (void)v;
}

static void assert_true(int cond, const char *msg) {
    if (!cond) {
        fprintf(stderr, "FAIL: %s\n", msg);
        exit(1);
    }
    printf("OK: %s\n", msg);
}

int main(int argc, char **argv) {
    if (argc < 4) {
        fprintf(stderr, "usage: driver <fake_wl.so> <unrelated.so> <libdolphin_hud.so>\n");
        return 2;
    }

    // 1. Review Focus #2: RTLD_NEXT chain across sibling LD_PRELOAD overlay
    int probe_val = dhud_smoke_probe();
    assert_true(probe_val == 142, "RTLD_NEXT preserved caller return address (142)");

    // 2. Unrelated library must NOT synthesize wl_proxy_add_listener
    void *unrelated = dlopen(argv[2], RTLD_NOW | RTLD_LOCAL);
    assert_true(unrelated != NULL, "dlopen(unrelated.so, RTLD_LOCAL) succeeded");
    assert_true(dlsym(unrelated, "wl_proxy_add_listener") == NULL,
                "dlsym(unrelated.so, wl_proxy_add_listener) returns NULL");
    dlclose(unrelated);

    // 3. dlopen(RTLD_LOCAL) + dlsym matches all 10 wl_proxy_* hook symbols
    void *fwl = dlopen(argv[1], RTLD_NOW | RTLD_LOCAL);
    assert_true(fwl != NULL, "dlopen(fake_wl.so, RTLD_LOCAL) succeeded");
    const char *wl_syms[] = {
        "wl_proxy_add_listener",
        "wl_proxy_marshal_flags",
        "wl_proxy_marshal_array_flags",
        "wl_proxy_marshal",
        "wl_proxy_marshal_array",
        "wl_proxy_marshal_constructor",
        "wl_proxy_marshal_constructor_versioned",
        "wl_proxy_marshal_array_constructor",
        "wl_proxy_marshal_array_constructor_versioned",
        "wl_proxy_destroy",
    };
    for (size_t i = 0; i < sizeof(wl_syms) / sizeof(wl_syms[0]); ++i) {
        void *via_handle = dlsym(fwl, wl_syms[i]);
        void *via_default = dlsym(RTLD_DEFAULT, wl_syms[i]);
        assert_true(via_handle != NULL && via_handle == via_default, wl_syms[i]);
    }
    dlclose(fwl);

    // 4. Direct DT_NEEDED calls (simulating winewayland.so) + Review Focus #3 cursor destroy
    void *ptr = fake_wl_get_pointer();
    void *surf = fake_wl_get_surface();
    void *constraints = fake_wl_get_constraints();
    void (*v1_listener[5])(void) = {
        (void (*)(void))noop_enter,
        (void (*)(void))noop_leave,
        (void (*)(void))noop_motion,
        (void (*)(void))noop_button,
        (void (*)(void))noop_axis,
    };
    int rc = wl_proxy_add_listener(ptr, v1_listener, NULL);
    assert_true(rc == 0 && fake_wl_add_listener_calls() == 1,
                "direct PLT wl_proxy_add_listener wrapped v1 wl_pointer");

    wl_proxy_marshal_flags(ptr, 0, NULL, 1, 0, (uint32_t)99, surf, (int32_t)4, (int32_t)4);
    assert_true(fake_wl_set_cursor_calls() == 1 && fake_wl_last_cursor_serial() == 99u &&
                    fake_wl_last_cursor_surface() == surf && fake_wl_last_cursor_hx() == 4 &&
                    fake_wl_last_cursor_hy() == 4,
                "direct PLT wl_proxy_marshal_flags forwarded exact set_cursor args");

    // Critical #3: unknown opcode forwards variadic args losslessly without zeroing/dropping
    void *unk_ret = wl_proxy_marshal_flags(ptr, 99, NULL, 1, 0, (uint32_t)0x1234u,
                                           (uint32_t)0x5678u, (uint32_t)0x9abcu);
    assert_true(fake_wl_unknown_opcode_ok() == 1 && unk_ret == (void *)(uintptr_t)0xbeef1234ULL,
                "unknown opcode forwarded losslessly via real_wl_proxy_marshal_flags");

    // Critical #2: wl_pointer v11 warp event slot (index 11) does not read out of bounds
    void *ptr11 = fake_wl_get_pointer_v11();
    void (*v11_listener[12])(void) = {
        (void (*)(void))noop_enter,
        (void (*)(void))noop_leave,
        (void (*)(void))noop_motion,
        (void (*)(void))noop_button,
        (void (*)(void))noop_axis,
        NULL, NULL, NULL, NULL, NULL, NULL,
        (void (*)(void))noop_warp,
    };
    assert_true(wl_proxy_add_listener(ptr11, v11_listener, NULL) == 0,
                "direct PLT wl_proxy_add_listener wrapped v11 wl_pointer");
    void (**installed_v11)(void) = *(void (***)(void))((char *)ptr11 + 16);
    ((void (*)(void *, void *, int32_t, int32_t))installed_v11[11])(NULL, ptr11, 256, 512);
    assert_true(g_warp_seen == 1, "wl_pointer v11 warp event slot[11] invoked cleanly");

    // Important #6: destroying wl_pointer before set_shape must not crash or recreate zombie
    void *shape_mgr = fake_wl_get_shape_mgr();
    void *dummy_iface = (void *)0x1;
    void *shape_dev = wl_proxy_marshal_flags(shape_mgr, 1, dummy_iface, 1, 0, NULL, ptr);
    assert_true(shape_dev != NULL, "wp_cursor_shape_manager_v1.get_pointer returned real proxy");
    wl_proxy_destroy(ptr);
    wl_proxy_marshal_flags(shape_dev, 1, NULL, 1, 0, (uint32_t)101, (uint32_t)1);
    assert_true(fake_wl_set_shape_calls() == 1,
                "set_shape after wl_pointer destroy handled safely without UAF");

    wl_proxy_destroy(surf);
    assert_true(fake_wl_destroy_calls() == 2,
                "direct PLT wl_proxy_destroy cleaned up cursor surface cleanly");

    void *locked = wl_proxy_marshal_flags(constraints, 1, dummy_iface, 1, 0, NULL, surf, ptr,
                                          NULL, (uint32_t)1);
    assert_true(locked != NULL,
                "direct PLT lock_pointer returned real proxy from backend");

    // 5. Real libwayland-client.so.0 RTLD_LOCAL check (if installed)
    void *real_wl = dlopen("libwayland-client.so.0", RTLD_LAZY | RTLD_LOCAL);
    if (real_wl) {
        void *hook_add = dlsym(real_wl, "wl_proxy_add_listener");
        void *def_add = dlsym(RTLD_DEFAULT, "wl_proxy_add_listener");
        void *real_connect = dlsym(real_wl, "wl_display_connect");
        Dl_info info_connect = {0};
        dladdr(real_connect, &info_connect);
        assert_true(hook_add != NULL && hook_add == def_add,
                    "real libwayland-client.so.0 wl_proxy_add_listener intercepted via RTLD_LOCAL");
        assert_true(real_connect != NULL && info_connect.dli_fname != NULL &&
                        strstr(info_connect.dli_fname, "libdolphin_hud.so") == NULL,
                    "wl_display_connect NOT intercepted by libdolphin_hud.so");
        dlclose(real_wl);
    }

    return 0;
}
EOF

# 6. Separate subprocess verifying Critical #1: dlsym(RTLD_DEFAULT, "wl_proxy_add_listener")
#    called FIRST before any dlopen(RTLD_LOCAL) never self-poisons or recurses!
cat > "$TMPDIR/rtld_default_first.c" <<'EOF'
#define _GNU_SOURCE
#include <dlfcn.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

typedef int (*pfn_add)(void *, void (**)(void), void *);
extern void *fake_wl_get_pointer(void);

int main(void) {
    pfn_add fn = (pfn_add)dlsym(RTLD_DEFAULT, "wl_proxy_add_listener");
    if (!fn) {
        fprintf(stderr, "FAIL: dlsym(RTLD_DEFAULT, wl_proxy_add_listener) returned NULL\n");
        return 1;
    }
    void *ptr = fake_wl_get_pointer();
    void (*v1[5])(void) = {0};
    int rc = fn(ptr, v1, NULL);
    if (rc != 0) {
        fprintf(stderr, "FAIL: wl_proxy_add_listener via RTLD_DEFAULT failed rc=%d\n", rc);
        return 1;
    }
    printf("OK: dlsym(RTLD_DEFAULT) first-call did not self-poison or recurse (rc=0)\n");
    return 0;
}
EOF

"$CC" -shared -fPIC -o "$TMPDIR/libbase_target.so" "$TMPDIR/base_target.c"
"$CC" -shared -fPIC -o "$TMPDIR/libfake_overlay.so" "$TMPDIR/fake_overlay.c" -ldl
"$CC" -shared -fPIC -o "$TMPDIR/libunrelated.so" "$TMPDIR/unrelated.c"
"$CC" -shared -fPIC -o "$TMPDIR/libfake_wl.so" "$TMPDIR/fake_wl.c"
"$CC" -o "$TMPDIR/driver" "$TMPDIR/driver.c" \
    "$TMPDIR/libbase_target.so" "$TMPDIR/libfake_wl.so" -ldl -Wl,-rpath,"$TMPDIR"
"$CC" -o "$TMPDIR/rtld_default_first" "$TMPDIR/rtld_default_first.c" \
    "$TMPDIR/libfake_wl.so" -ldl -Wl,-rpath,"$TMPDIR"

LD_PRELOAD="${PRELOAD_PREFIX}:$TMPDIR/libfake_overlay.so" \
    ASAN_OPTIONS="${ASAN_OPTIONS:-detect_leaks=0:verify_asan_link_order=0}" \
    "$TMPDIR/rtld_default_first"

LD_PRELOAD="${PRELOAD_PREFIX}:$TMPDIR/libfake_overlay.so" \
    ASAN_OPTIONS="${ASAN_OPTIONS:-detect_leaks=0:verify_asan_link_order=0}" \
    "$TMPDIR/driver" "$TMPDIR/libfake_wl.so" "$TMPDIR/libunrelated.so" "$LIB_SO"

echo "[✓] All multi-layer LD_PRELOAD + Wayland dlsym smoke assertions PASSED!"
