#include "x11_input_hooks.hpp"

#include <X11/Xlib.h>
#ifdef None
#undef None
#endif
#include <dlfcn.h>
#include <time.h>

#include <atomic>
#include <cstdint>

namespace {

// XInput2 event type constants (from <X11/extensions/XI2.h>, inlined to avoid header dependency)
constexpr int kXiKeyPress = 2;
constexpr int kXiKeyRelease = 3;
constexpr int kXiButtonPress = 4;
constexpr int kXiButtonRelease = 5;
constexpr int kXiMotion = 6;
constexpr int kXiRawKeyPress = 13;
constexpr int kXiRawKeyRelease = 14;
constexpr int kXiRawButtonPress = 15;
constexpr int kXiRawButtonRelease = 16;
constexpr int kXiRawMotion = 17;

// Common leading header shared by both XIDeviceEvent and XIRawEvent (from
// <X11/extensions/XInput2.h>)
struct XiEventHeader {
  int type;
  unsigned long serial;
  Bool send_event;
  Display* display;
  int extension;
  int evtype;
  Time time;
  int deviceid;
  int sourceid;
  int detail;
};

// X11 button mask bits (Button1Mask..Button5Mask = bits 8..12)
constexpr unsigned int kAllMouseButtonMasks =
    Button1Mask | Button2Mask | Button3Mask | Button4Mask | Button5Mask;

template <typename FnPtr>
FnPtr resolve_x11_fn(const char* name, std::atomic<void*>& cache) noexcept {
  void* cached = cache.load(std::memory_order_acquire);
  if (cached) {
    return reinterpret_cast<FnPtr>(cached);
  }
  void* sym = dlsym(RTLD_NEXT, name);
  if (!sym) {
    void* lib = dlopen("libX11.so.6", RTLD_LAZY | RTLD_NOLOAD);
    if (lib) {
      sym = dlsym(lib, name);
      dlclose(lib);
    }
  }
  if (sym) {
    cache.store(sym, std::memory_order_release);
  }
  return reinterpret_cast<FnPtr>(sym);
}

template <typename FnPtr>
FnPtr resolve_xfixes_fn(const char* name, std::atomic<void*>& cache) noexcept {
  void* cached = cache.load(std::memory_order_acquire);
  if (cached) {
    return reinterpret_cast<FnPtr>(cached);
  }
  void* lib = dlopen("libXfixes.so.3", RTLD_LAZY | RTLD_NOLOAD);
  if (!lib) return nullptr;
  void* sym = dlsym(lib, name);
  dlclose(lib);
  if (sym) {
    cache.store(sym, std::memory_order_release);
  }
  return reinterpret_cast<FnPtr>(sym);
}

using PFN_XNextEvent = int (*)(Display*, XEvent*);
using PFN_XPeekEvent = int (*)(Display*, XEvent*);
using PFN_XCheckMaskEvent = Bool (*)(Display*, long, XEvent*);
using PFN_XCheckWindowEvent = Bool (*)(Display*, Window, long, XEvent*);
using PFN_XCheckTypedEvent = Bool (*)(Display*, int, XEvent*);
using PFN_XCheckTypedWindowEvent = Bool (*)(Display*, Window, int, XEvent*);
using PFN_XCheckIfEvent = Bool (*)(Display*, XEvent*, Bool (*)(Display*, XEvent*, XPointer),
                                   XPointer);
using PFN_XWindowEvent = int (*)(Display*, Window, long, XEvent*);
using PFN_XGetEventData = Bool (*)(Display*, XGenericEventCookie*);
using PFN_XFreeEventData = void (*)(Display*, XGenericEventCookie*);
using PFN_XQueryPointer = Bool (*)(Display*, Window, Window*, Window*, int*, int*, int*, int*,
                                   unsigned int*);
using PFN_XWarpPointer = int (*)(Display*, Window, Window, int, int, unsigned int, unsigned int,
                                 int, int);
using PFN_XGrabPointer = int (*)(Display*, Window, Bool, unsigned int, int, int, Window, Cursor,
                                 Time);
using PFN_XUngrabPointer = int (*)(Display*, Time);
using PFN_XDefineCursor = int (*)(Display*, Window, Cursor);
using PFN_XUndefineCursor = int (*)(Display*, Window);
using PFN_XCreateFontCursor = Cursor (*)(Display*, unsigned int);
using PFN_XGetInputFocus = int (*)(Display*, Window*, int*);
using PFN_XFlush = int (*)(Display*);
using PFN_XQueryExtension = Bool (*)(Display*, const char*, int*, int*, int*);
using PFN_XFixesShowCursor = void (*)(Display*, Window);
using PFN_XFixesHideCursor = void (*)(Display*, Window);

std::atomic<void*> g_real_XNextEvent{nullptr};
std::atomic<void*> g_real_XPeekEvent{nullptr};
std::atomic<void*> g_real_XCheckMaskEvent{nullptr};
std::atomic<void*> g_real_XCheckWindowEvent{nullptr};
std::atomic<void*> g_real_XCheckTypedEvent{nullptr};
std::atomic<void*> g_real_XCheckTypedWindowEvent{nullptr};
std::atomic<void*> g_real_XCheckIfEvent{nullptr};
std::atomic<void*> g_real_XWindowEvent{nullptr};
std::atomic<void*> g_real_XGetEventData{nullptr};
std::atomic<void*> g_real_XFreeEventData{nullptr};
std::atomic<void*> g_real_XQueryPointer{nullptr};
std::atomic<void*> g_real_XWarpPointer{nullptr};
std::atomic<void*> g_real_XGrabPointer{nullptr};
std::atomic<void*> g_real_XUngrabPointer{nullptr};
std::atomic<void*> g_real_XDefineCursor{nullptr};
std::atomic<void*> g_real_XUndefineCursor{nullptr};
std::atomic<void*> g_real_XCreateFontCursor{nullptr};
std::atomic<void*> g_real_XGetInputFocus{nullptr};
std::atomic<void*> g_real_XFlush{nullptr};
std::atomic<void*> g_real_XQueryExtension{nullptr};
std::atomic<void*> g_real_XFixesShowCursor{nullptr};
std::atomic<void*> g_real_XFixesHideCursor{nullptr};

// Per-thread state for the game's own X11 thread/Display (e.g., Wine's winex11.drv).
struct SavedGameGrab {
  bool active = false;
  Display* display = nullptr;
  Window grab_window = 0;
  Bool owner_events = False;
  unsigned int event_mask = 0;
  int pointer_mode = GrabModeAsync;
  int keyboard_mode = GrabModeAsync;
  Window confine_to = 0;
  Cursor cursor = 0;
};

thread_local SavedGameGrab tl_saved_grab{};
thread_local bool tl_grab_temporarily_released = false;

struct TrackedWindowCursor {
  Display* display = nullptr;
  Window window = 0;
  Cursor saved_cursor = 0;
  bool overridden = false;
};

constexpr int kMaxTrackedWindows = 8;
thread_local TrackedWindowCursor tl_tracked_cursors[kMaxTrackedWindows]{};
thread_local bool tl_xfixes_shown_root = false;
thread_local Window tl_xfixes_shown_window = 0;
thread_local int64_t tl_last_cursor_reassert_ns = 0;
thread_local Display* tl_arrow_cursor_display = nullptr;
thread_local Cursor tl_arrow_cursor = 0;
thread_local Display* tl_xi_opcode_display = nullptr;
thread_local int tl_xi_opcode = -1;

TrackedWindowCursor* find_or_add_tracked_window(Display* dpy, Window w) noexcept {
  if (!dpy || w <= 1) return nullptr;
  TrackedWindowCursor* empty_slot = nullptr;
  for (int i = 0; i < kMaxTrackedWindows; ++i) {
    if (tl_tracked_cursors[i].display == dpy && tl_tracked_cursors[i].window == w) {
      return &tl_tracked_cursors[i];
    }
    if (!empty_slot && tl_tracked_cursors[i].window == 0) {
      empty_slot = &tl_tracked_cursors[i];
    }
  }
  TrackedWindowCursor* slot = empty_slot ? empty_slot : &tl_tracked_cursors[0];
  slot->display = dpy;
  slot->window = w;
  slot->saved_cursor = 0;
  slot->overridden = false;
  return slot;
}

int64_t monotonic_now_ns() noexcept {
  struct timespec ts{};
  clock_gettime(CLOCK_MONOTONIC, &ts);
  return static_cast<int64_t>(ts.tv_sec) * 1000000000LL + static_cast<int64_t>(ts.tv_nsec);
}

// XC_left_ptr = 68 from <X11/cursorfont.h> (inlined to avoid header dependency)
constexpr unsigned int kXcLeftPtr = 68;

Cursor get_native_arrow_cursor(Display* dpy) noexcept {
  if (!dpy) return 0;
  if (tl_arrow_cursor_display == dpy && tl_arrow_cursor != 0) {
    return tl_arrow_cursor;
  }
  auto fn_create =
      resolve_x11_fn<PFN_XCreateFontCursor>("XCreateFontCursor", g_real_XCreateFontCursor);
  if (!fn_create) return 0;
  Cursor c = fn_create(dpy, kXcLeftPtr);
  if (c != 0) {
    tl_arrow_cursor_display = dpy;
    tl_arrow_cursor = c;
  }
  return c;
}

// Frozen pointer coordinates for XQueryPointer while HUD menu is open.
thread_local bool tl_has_frozen_ptr = false;
thread_local int tl_frozen_root_x = 0;
thread_local int tl_frozen_root_y = 0;
thread_local int tl_frozen_win_x = 0;
thread_local int tl_frozen_win_y = 0;

// Deduplicate scroll wheel if both core Button4/5 and XI2 RawButtonPress arrive with same timestamp
thread_local Time tl_last_wheel_time = 0;
thread_local int tl_last_wheel_dir = 0;

void emit_wheel_dedup(int dir, Time ev_time) noexcept {
  if (ev_time != 0 && ev_time == tl_last_wheel_time && dir == tl_last_wheel_dir) {
    return;
  }
  tl_last_wheel_time = ev_time;
  tl_last_wheel_dir = dir;
  dolphin_hud::add_x11_pending_wheel_y(dir);
}

bool is_xi2_suppressed_event(int evtype) noexcept {
  return evtype == kXiKeyPress || evtype == kXiKeyRelease || evtype == kXiButtonPress ||
         evtype == kXiButtonRelease || evtype == kXiMotion || evtype == kXiRawKeyPress ||
         evtype == kXiRawKeyRelease || evtype == kXiRawButtonPress ||
         evtype == kXiRawButtonRelease || evtype == kXiRawMotion;
}

int get_xi2_opcode(Display* dpy) noexcept {
  if (!dpy) return -1;
  if (tl_xi_opcode_display == dpy && tl_xi_opcode >= 0) {
    return tl_xi_opcode;
  }
  auto fn_qext = resolve_x11_fn<PFN_XQueryExtension>("XQueryExtension", g_real_XQueryExtension);
  if (!fn_qext) return -1;
  int opcode = 0;
  int event_base = 0;
  int error_base = 0;
  if (fn_qext(dpy, "XInputExtension", &opcode, &event_base, &error_base)) {
    tl_xi_opcode_display = dpy;
    tl_xi_opcode = opcode;
    return opcode;
  }
  return -1;
}

Window safe_event_window(const XEvent* ev) noexcept {
  if (!ev) return 0;
  switch (ev->type) {
    case ButtonPress:
    case ButtonRelease:
    case MotionNotify:
    case KeyPress:
    case KeyRelease:
    case EnterNotify:
    case FocusIn:
      return ev->xany.window;
    default:
      return 0;
  }
}

void sync_game_cursor_and_grab_on_this_thread(Display* dpy, Window live_window) noexcept {
  if (!dpy) return;
  const bool suppressed = dolphin_hud::is_x11_game_input_suppressed();
  bool need_flush = false;

  // 1. Temporarily release the game's own XGrabPointer (Wine 3D camera lock + blank cursor)
  //    when the HUD menu opens so the native OS arrow cursor appears immediately without Alt-Tab.
  if (suppressed && !tl_grab_temporarily_released) {
    auto fn_ungrab = resolve_x11_fn<PFN_XUngrabPointer>("XUngrabPointer", g_real_XUngrabPointer);
    if (fn_ungrab) {
      fn_ungrab(dpy, CurrentTime);
      tl_grab_temporarily_released = true;
      need_flush = true;
    }
  } else if (!suppressed && tl_grab_temporarily_released) {
    tl_grab_temporarily_released = false;
    if (tl_saved_grab.active && tl_saved_grab.display == dpy && tl_saved_grab.grab_window != 0) {
      auto fn_grab = resolve_x11_fn<PFN_XGrabPointer>("XGrabPointer", g_real_XGrabPointer);
      if (fn_grab) {
        fn_grab(dpy, tl_saved_grab.grab_window, tl_saved_grab.owner_events,
                tl_saved_grab.event_mask, tl_saved_grab.pointer_mode, tl_saved_grab.keyboard_mode,
                tl_saved_grab.confine_to, tl_saved_grab.cursor, CurrentTime);
        need_flush = true;
      }
    }
  }

  // 2. Collect all active candidate windows on this Display (live event window, focused window,
  //    grab window, and any windows previously passed to XDefineCursor — critical for Unity/Wine
  //    games like ZZZ that have both a 1x1 clip_window and a fullscreen main window!).
  Window root_win = DefaultRootWindow(dpy);
  if (live_window > 1 && live_window != root_win) {
    find_or_add_tracked_window(dpy, live_window);
  }
  if (tl_saved_grab.active && tl_saved_grab.display == dpy && tl_saved_grab.grab_window > 1 &&
      tl_saved_grab.grab_window != root_win) {
    find_or_add_tracked_window(dpy, tl_saved_grab.grab_window);
  }

  // 3. Unhide cursor ONCE per window when the HUD menu opens if Wine (game process OR
  //    explorer.exe /desktop) hid it via XFixesHideCursor. Do NOT repeat Hide+Show periodically,
  //    because XWayland forwards Hide->Show to kwin_wayland as wl_pointer_set_cursor(NULL->arrow)
  //    which causes visible cursor flicker.
  Window live_focus_win = 0;
  if (suppressed) {
    const int64_t now_ns = monotonic_now_ns();
    const bool check_focus =
        !tl_xfixes_shown_root || (now_ns - tl_last_cursor_reassert_ns >= 100'000'000LL);
    if (check_focus) {
      tl_last_cursor_reassert_ns = now_ns;
      auto fn_focus = resolve_x11_fn<PFN_XGetInputFocus>("XGetInputFocus", g_real_XGetInputFocus);
      if (fn_focus) {
        int revert_to = 0;
        fn_focus(dpy, &live_focus_win, &revert_to);
        if (live_focus_win > 1 && live_focus_win != root_win) {
          find_or_add_tracked_window(dpy, live_focus_win);
        } else {
          live_focus_win = 0;
        }
      }
    }
    const bool need_xfixes_root = !tl_xfixes_shown_root;
    const bool need_xfixes_live =
        (live_window > 1 && live_window != root_win && tl_xfixes_shown_window != live_window);
    if (need_xfixes_root || need_xfixes_live) {
      auto fn_hide =
          resolve_xfixes_fn<PFN_XFixesHideCursor>("XFixesHideCursor", g_real_XFixesHideCursor);
      auto fn_show =
          resolve_xfixes_fn<PFN_XFixesShowCursor>("XFixesShowCursor", g_real_XFixesShowCursor);
      if (fn_hide && fn_show) {
        if (need_xfixes_root && root_win != 0) {
          fn_hide(dpy, root_win);
          fn_show(dpy, root_win);
          tl_xfixes_shown_root = true;
          need_flush = true;
        }
        if (need_xfixes_live) {
          fn_hide(dpy, live_window);
          fn_show(dpy, live_window);
          tl_xfixes_shown_window = live_window;
          need_flush = true;
        }
      }
    }
  } else if (tl_xfixes_shown_root || tl_xfixes_shown_window != 0) {
    tl_xfixes_shown_root = false;
    tl_xfixes_shown_window = 0;
    tl_last_cursor_reassert_ns = 0;
  }

  // 4. Explicitly set the native OS default arrow cursor (XC_left_ptr) on currently live game
  //    windows (live event window + focused window), and restore each on menu close.
  //    Setting XC_left_ptr once per newly-entered window is 100% flicker-free.
  auto fn_def = resolve_x11_fn<PFN_XDefineCursor>("XDefineCursor", g_real_XDefineCursor);
  auto fn_undef = resolve_x11_fn<PFN_XUndefineCursor>("XUndefineCursor", g_real_XUndefineCursor);
  Cursor arrow = suppressed ? get_native_arrow_cursor(dpy) : 0;
  for (int i = 0; i < kMaxTrackedWindows; ++i) {
    auto& entry = tl_tracked_cursors[i];
    if (entry.display != dpy || entry.window <= 1) continue;
    const bool is_live_now = (entry.window == live_window || entry.window == live_focus_win ||
                              (tl_saved_grab.active && entry.window == tl_saved_grab.grab_window));
    if (suppressed && is_live_now && !entry.overridden) {
      if (fn_def && arrow != 0) {
        fn_def(dpy, entry.window, arrow);
        entry.overridden = true;
        need_flush = true;
      } else if (fn_undef) {
        fn_undef(dpy, entry.window);
        entry.overridden = true;
        need_flush = true;
      }
    } else if (!suppressed && entry.overridden) {
      if (entry.saved_cursor != 0 && fn_def) {
        fn_def(dpy, entry.window, entry.saved_cursor);
        need_flush = true;
      } else if (fn_undef) {
        fn_undef(dpy, entry.window);
        need_flush = true;
      }
      entry.overridden = false;
    }
  }

  if (need_flush) {
    auto fn_flush = resolve_x11_fn<PFN_XFlush>("XFlush", g_real_XFlush);
    if (fn_flush) {
      fn_flush(dpy);
    }
  }
}

void suppress_event_if_input(Display* dpy, XEvent* ev) noexcept {
  if (!ev) return;

  // 1. Core X11 mouse button / wheel / motion / keyboard events
  if (ev->type == ButtonPress) {
    if (ev->xbutton.button == Button4) {
      emit_wheel_dedup(1, ev->xbutton.time);
    } else if (ev->xbutton.button == Button5) {
      emit_wheel_dedup(-1, ev->xbutton.time);
    }
    ev->type = NoExpose;
    return;
  }
  if (ev->type == ButtonRelease || ev->type == MotionNotify || ev->type == KeyPress ||
      ev->type == KeyRelease) {
    ev->type = NoExpose;
    return;
  }

  // 2. XInput2 GenericEvent (XI_RawMotion, XI_Motion, XI_RawButtonPress/Release, XI_RawKey*, etc.)
  //    Intercepted directly here because Wine's winex11.so resolves XGetEventData via dlsym()
  //    instead of PLT, which would otherwise bypass an LD_PRELOAD XGetEventData hook.
  //    Verify ev->xcookie.extension matches XInputExtension opcode so non-XI2 generic events
  //    (Present/DRI3/RandR) are never touched.
  if (ev->type == GenericEvent && is_xi2_suppressed_event(ev->xcookie.evtype)) {
    const int xi_opcode = get_xi2_opcode(dpy);
    if (xi_opcode >= 0 && ev->xcookie.extension != xi_opcode) {
      return;
    }
    auto get_fn = resolve_x11_fn<PFN_XGetEventData>("XGetEventData", g_real_XGetEventData);
    auto free_fn = resolve_x11_fn<PFN_XFreeEventData>("XFreeEventData", g_real_XFreeEventData);
    if (get_fn && get_fn(dpy, &ev->xcookie)) {
      if (ev->xcookie.data &&
          (ev->xcookie.evtype == kXiButtonPress || ev->xcookie.evtype == kXiRawButtonPress)) {
        const auto* hdr = static_cast<const XiEventHeader*>(ev->xcookie.data);
        if (hdr->detail == 4) {
          emit_wheel_dedup(1, hdr->time);
        } else if (hdr->detail == 5) {
          emit_wheel_dedup(-1, hdr->time);
        }
      }
      if (free_fn) {
        free_fn(dpy, &ev->xcookie);
      }
    }
    ev->type = NoExpose;
  }
}

}  // namespace

extern "C" {

__attribute__((visibility("default"))) int XNextEvent(Display* display, XEvent* event_return) {
  auto real_fn = resolve_x11_fn<PFN_XNextEvent>("XNextEvent", g_real_XNextEvent);
  if (!real_fn) return 0;
  int res = real_fn(display, event_return);
  if (event_return) {
    Window live_w = safe_event_window(event_return);
    sync_game_cursor_and_grab_on_this_thread(display, live_w);
  }
  if (dolphin_hud::is_x11_game_input_suppressed()) {
    suppress_event_if_input(display, event_return);
  }
  return res;
}

__attribute__((visibility("default"))) int XPeekEvent(Display* display, XEvent* event_return) {
  auto real_fn = resolve_x11_fn<PFN_XPeekEvent>("XPeekEvent", g_real_XPeekEvent);
  if (!real_fn) return 0;
  int res = real_fn(display, event_return);
  if (event_return) {
    Window live_w = safe_event_window(event_return);
    sync_game_cursor_and_grab_on_this_thread(display, live_w);
  }
  if (dolphin_hud::is_x11_game_input_suppressed()) {
    suppress_event_if_input(display, event_return);
  }
  return res;
}

__attribute__((visibility("default"))) Bool XCheckMaskEvent(Display* display, long event_mask,
                                                            XEvent* event_return) {
  auto real_fn = resolve_x11_fn<PFN_XCheckMaskEvent>("XCheckMaskEvent", g_real_XCheckMaskEvent);
  if (!real_fn) return False;
  Bool res = real_fn(display, event_mask, event_return);
  if (res && event_return) {
    Window live_w = safe_event_window(event_return);
    sync_game_cursor_and_grab_on_this_thread(display, live_w);
    if (dolphin_hud::is_x11_game_input_suppressed()) {
      suppress_event_if_input(display, event_return);
    }
  }
  return res;
}

__attribute__((visibility("default"))) Bool XCheckWindowEvent(Display* display, Window w,
                                                              long event_mask,
                                                              XEvent* event_return) {
  auto real_fn =
      resolve_x11_fn<PFN_XCheckWindowEvent>("XCheckWindowEvent", g_real_XCheckWindowEvent);
  if (!real_fn) return False;
  sync_game_cursor_and_grab_on_this_thread(display, w);
  Bool res = real_fn(display, w, event_mask, event_return);
  if (res && dolphin_hud::is_x11_game_input_suppressed()) {
    suppress_event_if_input(display, event_return);
  }
  return res;
}

__attribute__((visibility("default"))) Bool XCheckTypedEvent(Display* display, int event_type,
                                                             XEvent* event_return) {
  auto real_fn = resolve_x11_fn<PFN_XCheckTypedEvent>("XCheckTypedEvent", g_real_XCheckTypedEvent);
  if (!real_fn) return False;
  Bool res = real_fn(display, event_type, event_return);
  if (res && event_return) {
    Window live_w = safe_event_window(event_return);
    sync_game_cursor_and_grab_on_this_thread(display, live_w);
    if (dolphin_hud::is_x11_game_input_suppressed()) {
      suppress_event_if_input(display, event_return);
    }
  }
  return res;
}

__attribute__((visibility("default"))) Bool XCheckTypedWindowEvent(Display* display, Window w,
                                                                   int event_type,
                                                                   XEvent* event_return) {
  auto real_fn = resolve_x11_fn<PFN_XCheckTypedWindowEvent>("XCheckTypedWindowEvent",
                                                            g_real_XCheckTypedWindowEvent);
  if (!real_fn) return False;
  sync_game_cursor_and_grab_on_this_thread(display, w);
  Bool res = real_fn(display, w, event_type, event_return);
  if (res && dolphin_hud::is_x11_game_input_suppressed()) {
    suppress_event_if_input(display, event_return);
  }
  return res;
}

__attribute__((visibility("default"))) Bool XCheckIfEvent(Display* display, XEvent* event_return,
                                                          Bool (*predicate)(Display*, XEvent*,
                                                                            XPointer),
                                                          XPointer arg) {
  auto real_fn = resolve_x11_fn<PFN_XCheckIfEvent>("XCheckIfEvent", g_real_XCheckIfEvent);
  if (!real_fn) return False;
  Bool res = real_fn(display, event_return, predicate, arg);
  if (res && event_return) {
    Window live_w = safe_event_window(event_return);
    sync_game_cursor_and_grab_on_this_thread(display, live_w);
    if (dolphin_hud::is_x11_game_input_suppressed()) {
      suppress_event_if_input(display, event_return);
    }
  } else {
    sync_game_cursor_and_grab_on_this_thread(display, 0);
  }
  return res;
}

__attribute__((visibility("default"))) int XWindowEvent(Display* display, Window w, long event_mask,
                                                        XEvent* event_return) {
  auto real_fn = resolve_x11_fn<PFN_XWindowEvent>("XWindowEvent", g_real_XWindowEvent);
  if (!real_fn) return 0;
  sync_game_cursor_and_grab_on_this_thread(display, w);
  int res = real_fn(display, w, event_mask, event_return);
  if (dolphin_hud::is_x11_game_input_suppressed()) {
    suppress_event_if_input(display, event_return);
  }
  return res;
}

__attribute__((visibility("default"))) Bool XGetEventData(Display* display,
                                                          XGenericEventCookie* cookie) {
  auto real_fn = resolve_x11_fn<PFN_XGetEventData>("XGetEventData", g_real_XGetEventData);
  if (!real_fn) return False;
  Bool res = real_fn(display, cookie);
  if (res && cookie && dolphin_hud::is_x11_game_input_suppressed() &&
      cookie->type == GenericEvent && is_xi2_suppressed_event(cookie->evtype)) {
    if (cookie->data && (cookie->evtype == kXiButtonPress || cookie->evtype == kXiRawButtonPress)) {
      const auto* hdr = static_cast<const XiEventHeader*>(cookie->data);
      if (hdr->detail == 4) {
        emit_wheel_dedup(1, hdr->time);
      } else if (hdr->detail == 5) {
        emit_wheel_dedup(-1, hdr->time);
      }
    }
    auto free_fn = resolve_x11_fn<PFN_XFreeEventData>("XFreeEventData", g_real_XFreeEventData);
    if (free_fn) {
      free_fn(display, cookie);
    }
    return False;
  }
  return res;
}

__attribute__((visibility("default"))) Bool XQueryPointer(Display* display, Window w,
                                                          Window* root_return, Window* child_return,
                                                          int* root_x_return, int* root_y_return,
                                                          int* win_x_return, int* win_y_return,
                                                          unsigned int* mask_return) {
  auto real_fn = resolve_x11_fn<PFN_XQueryPointer>("XQueryPointer", g_real_XQueryPointer);
  if (!real_fn) return False;
  sync_game_cursor_and_grab_on_this_thread(display, w);
  Bool res = real_fn(display, w, root_return, child_return, root_x_return, root_y_return,
                     win_x_return, win_y_return, mask_return);
  if (res) {
    if (dolphin_hud::is_x11_game_input_suppressed()) {
      if (!tl_has_frozen_ptr) {
        if (root_x_return) tl_frozen_root_x = *root_x_return;
        if (root_y_return) tl_frozen_root_y = *root_y_return;
        if (win_x_return) tl_frozen_win_x = *win_x_return;
        if (win_y_return) tl_frozen_win_y = *win_y_return;
        tl_has_frozen_ptr = true;
      } else {
        if (root_x_return) *root_x_return = tl_frozen_root_x;
        if (root_y_return) *root_y_return = tl_frozen_root_y;
        if (win_x_return) *win_x_return = tl_frozen_win_x;
        if (win_y_return) *win_y_return = tl_frozen_win_y;
      }
      if (mask_return) {
        *mask_return &= ~kAllMouseButtonMasks;
      }
    } else {
      if (root_x_return) tl_frozen_root_x = *root_x_return;
      if (root_y_return) tl_frozen_root_y = *root_y_return;
      if (win_x_return) tl_frozen_win_x = *win_x_return;
      if (win_y_return) tl_frozen_win_y = *win_y_return;
      tl_has_frozen_ptr = true;
    }
  }
  return res;
}

__attribute__((visibility("default"))) int XWarpPointer(Display* display, Window src_w,
                                                        Window dest_w, int src_x, int src_y,
                                                        unsigned int src_width,
                                                        unsigned int src_height, int dest_x,
                                                        int dest_y) {
  if (dolphin_hud::is_x11_game_input_suppressed()) {
    return 1;
  }
  auto real_fn = resolve_x11_fn<PFN_XWarpPointer>("XWarpPointer", g_real_XWarpPointer);
  if (!real_fn) return 0;
  return real_fn(display, src_w, dest_w, src_x, src_y, src_width, src_height, dest_x, dest_y);
}

__attribute__((visibility("default"))) int XGrabPointer(Display* display, Window grab_window,
                                                        Bool owner_events, unsigned int event_mask,
                                                        int pointer_mode, int keyboard_mode,
                                                        Window confine_to, Cursor cursor,
                                                        Time time) {
  tl_saved_grab = {true,         display,       grab_window, owner_events, event_mask,
                   pointer_mode, keyboard_mode, confine_to,  cursor};

  if (dolphin_hud::is_x11_game_input_suppressed()) {
    auto fn_ungrab = resolve_x11_fn<PFN_XUngrabPointer>("XUngrabPointer", g_real_XUngrabPointer);
    if (fn_ungrab) {
      fn_ungrab(display, CurrentTime);
    }
    tl_grab_temporarily_released = true;
    return GrabSuccess;
  }
  tl_grab_temporarily_released = false;
  auto real_fn = resolve_x11_fn<PFN_XGrabPointer>("XGrabPointer", g_real_XGrabPointer);
  if (!real_fn) return GrabSuccess;
  return real_fn(display, grab_window, owner_events, event_mask, pointer_mode, keyboard_mode,
                 confine_to, cursor, time);
}

__attribute__((visibility("default"))) int XUngrabPointer(Display* display, Time time) {
  tl_saved_grab.active = false;
  tl_grab_temporarily_released = false;
  auto real_fn = resolve_x11_fn<PFN_XUngrabPointer>("XUngrabPointer", g_real_XUngrabPointer);
  if (!real_fn) return 0;
  return real_fn(display, time);
}

__attribute__((visibility("default"))) int XDefineCursor(Display* display, Window w,
                                                         Cursor cursor) {
  TrackedWindowCursor* entry = find_or_add_tracked_window(display, w);
  if (entry) {
    entry->saved_cursor = cursor;
  }

  if (dolphin_hud::is_x11_game_input_suppressed()) {
    auto real_fn = resolve_x11_fn<PFN_XDefineCursor>("XDefineCursor", g_real_XDefineCursor);
    Cursor arrow = get_native_arrow_cursor(display);
    if (real_fn && arrow != 0) {
      real_fn(display, w, arrow);
      if (entry) entry->overridden = true;
    } else {
      auto fn_undef =
          resolve_x11_fn<PFN_XUndefineCursor>("XUndefineCursor", g_real_XUndefineCursor);
      if (fn_undef) {
        fn_undef(display, w);
        if (entry) entry->overridden = true;
      }
    }
    auto fn_flush = resolve_x11_fn<PFN_XFlush>("XFlush", g_real_XFlush);
    if (fn_flush) fn_flush(display);
    return 1;
  }
  if (entry) entry->overridden = false;
  auto real_fn = resolve_x11_fn<PFN_XDefineCursor>("XDefineCursor", g_real_XDefineCursor);
  if (!real_fn) return 0;
  return real_fn(display, w, cursor);
}

}  // extern "C"
