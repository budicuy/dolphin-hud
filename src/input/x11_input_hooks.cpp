#include "x11_input_hooks.hpp"

#include <X11/Xlib.h>
#ifdef None
#undef None
#endif
#include <dlfcn.h>

#include <atomic>
#include <cstdint>

namespace {

// XInput2 event type constants (from <X11/extensions/XI2.h>, inlined to avoid header dependency)
constexpr int kXiButtonPress = 4;
constexpr int kXiButtonRelease = 5;
constexpr int kXiMotion = 6;
constexpr int kXiRawButtonPress = 15;
constexpr int kXiRawButtonRelease = 16;
constexpr int kXiRawMotion = 17;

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

using PFN_XNextEvent = int (*)(Display*, XEvent*);
using PFN_XPeekEvent = int (*)(Display*, XEvent*);
using PFN_XCheckMaskEvent = Bool (*)(Display*, long, XEvent*);
using PFN_XCheckWindowEvent = Bool (*)(Display*, Window, long, XEvent*);
using PFN_XCheckTypedEvent = Bool (*)(Display*, int, XEvent*);
using PFN_XCheckTypedWindowEvent = Bool (*)(Display*, Window, int, XEvent*);
using PFN_XCheckIfEvent = Bool (*)(Display*, XEvent*, Bool (*)(Display*, XEvent*, XPointer),
                                   XPointer);
using PFN_XGetEventData = Bool (*)(Display*, XGenericEventCookie*);
using PFN_XFreeEventData = void (*)(Display*, XGenericEventCookie*);
using PFN_XQueryPointer = Bool (*)(Display*, Window, Window*, Window*, int*, int*, int*, int*,
                                   unsigned int*);
using PFN_XWarpPointer = int (*)(Display*, Window, Window, int, int, unsigned int, unsigned int,
                                 int, int);
using PFN_XDefineCursor = int (*)(Display*, Window, Cursor);
using PFN_XUndefineCursor = int (*)(Display*, Window);

std::atomic<void*> g_real_XNextEvent{nullptr};
std::atomic<void*> g_real_XPeekEvent{nullptr};
std::atomic<void*> g_real_XCheckMaskEvent{nullptr};
std::atomic<void*> g_real_XCheckWindowEvent{nullptr};
std::atomic<void*> g_real_XCheckTypedEvent{nullptr};
std::atomic<void*> g_real_XCheckTypedWindowEvent{nullptr};
std::atomic<void*> g_real_XCheckIfEvent{nullptr};
std::atomic<void*> g_real_XGetEventData{nullptr};
std::atomic<void*> g_real_XFreeEventData{nullptr};
std::atomic<void*> g_real_XQueryPointer{nullptr};
std::atomic<void*> g_real_XWarpPointer{nullptr};
std::atomic<void*> g_real_XDefineCursor{nullptr};
std::atomic<void*> g_real_XUndefineCursor{nullptr};

// Track last cursor defined by the game on its own X11 thread/Display so we can reveal the native
// OS arrow cursor via XUndefineCursor when the HUD menu opens and restore it on close.
thread_local Display* tl_cursor_display = nullptr;
thread_local Window tl_cursor_window = 0;
thread_local Cursor tl_saved_cursor = 0;
thread_local bool tl_cursor_overridden = false;

void sync_game_cursor_on_this_thread(Display* dpy, Window live_window) noexcept {
  if (!dpy || dpy != tl_cursor_display || tl_cursor_window == 0 ||
      live_window != tl_cursor_window) {
    return;
  }
  const bool suppressed = dolphin_hud::is_x11_game_input_suppressed();
  if (suppressed && !tl_cursor_overridden) {
    auto fn_undef = resolve_x11_fn<PFN_XUndefineCursor>("XUndefineCursor", g_real_XUndefineCursor);
    if (fn_undef) {
      fn_undef(dpy, tl_cursor_window);
      tl_cursor_overridden = true;
    }
  } else if (!suppressed && tl_cursor_overridden) {
    auto fn_def = resolve_x11_fn<PFN_XDefineCursor>("XDefineCursor", g_real_XDefineCursor);
    if (fn_def && tl_saved_cursor != 0) {
      fn_def(dpy, tl_cursor_window, tl_saved_cursor);
    }
    tl_cursor_overridden = false;
  }
}

void suppress_event_if_mouse(XEvent* ev) noexcept {
  if (!ev) return;
  if (ev->type == ButtonPress || ev->type == ButtonRelease || ev->type == MotionNotify) {
    // Convert to harmless NoExpose event ignored by Wine (winex11.drv), SDL2, and GLFW
    ev->type = NoExpose;
  }
}

bool is_xi2_mouse_event(int evtype) noexcept {
  return evtype == kXiButtonPress || evtype == kXiButtonRelease || evtype == kXiMotion ||
         evtype == kXiRawButtonPress || evtype == kXiRawButtonRelease || evtype == kXiRawMotion;
}

}  // namespace

extern "C" {

__attribute__((visibility("default"))) int XNextEvent(Display* display, XEvent* event_return) {
  auto real_fn = resolve_x11_fn<PFN_XNextEvent>("XNextEvent", g_real_XNextEvent);
  if (!real_fn) return 0;
  int res = real_fn(display, event_return);
  if (event_return) {
    sync_game_cursor_on_this_thread(display, event_return->xany.window);
  }
  if (dolphin_hud::is_x11_game_input_suppressed()) {
    suppress_event_if_mouse(event_return);
  }
  return res;
}

__attribute__((visibility("default"))) int XPeekEvent(Display* display, XEvent* event_return) {
  auto real_fn = resolve_x11_fn<PFN_XPeekEvent>("XPeekEvent", g_real_XPeekEvent);
  if (!real_fn) return 0;
  int res = real_fn(display, event_return);
  if (event_return) {
    sync_game_cursor_on_this_thread(display, event_return->xany.window);
  }
  if (dolphin_hud::is_x11_game_input_suppressed()) {
    suppress_event_if_mouse(event_return);
  }
  return res;
}

__attribute__((visibility("default"))) Bool XCheckMaskEvent(Display* display, long event_mask,
                                                            XEvent* event_return) {
  auto real_fn = resolve_x11_fn<PFN_XCheckMaskEvent>("XCheckMaskEvent", g_real_XCheckMaskEvent);
  if (!real_fn) return False;
  Bool res = real_fn(display, event_mask, event_return);
  if (res && event_return) {
    sync_game_cursor_on_this_thread(display, event_return->xany.window);
    if (dolphin_hud::is_x11_game_input_suppressed()) {
      suppress_event_if_mouse(event_return);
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
  sync_game_cursor_on_this_thread(display, w);
  Bool res = real_fn(display, w, event_mask, event_return);
  if (res && dolphin_hud::is_x11_game_input_suppressed()) {
    suppress_event_if_mouse(event_return);
  }
  return res;
}

__attribute__((visibility("default"))) Bool XCheckTypedEvent(Display* display, int event_type,
                                                             XEvent* event_return) {
  auto real_fn = resolve_x11_fn<PFN_XCheckTypedEvent>("XCheckTypedEvent", g_real_XCheckTypedEvent);
  if (!real_fn) return False;
  Bool res = real_fn(display, event_type, event_return);
  if (res && event_return) {
    sync_game_cursor_on_this_thread(display, event_return->xany.window);
    if (dolphin_hud::is_x11_game_input_suppressed()) {
      suppress_event_if_mouse(event_return);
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
  sync_game_cursor_on_this_thread(display, w);
  Bool res = real_fn(display, w, event_type, event_return);
  if (res && dolphin_hud::is_x11_game_input_suppressed()) {
    suppress_event_if_mouse(event_return);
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
    sync_game_cursor_on_this_thread(display, event_return->xany.window);
    if (dolphin_hud::is_x11_game_input_suppressed()) {
      suppress_event_if_mouse(event_return);
    }
  }
  return res;
}

__attribute__((visibility("default"))) Bool XGetEventData(Display* display,
                                                          XGenericEventCookie* cookie) {
  auto real_fn = resolve_x11_fn<PFN_XGetEventData>("XGetEventData", g_real_XGetEventData);
  if (!real_fn) return False;
  Bool res = real_fn(display, cookie);
  if (res && cookie && dolphin_hud::is_x11_game_input_suppressed() &&
      cookie->type == GenericEvent && is_xi2_mouse_event(cookie->evtype)) {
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
  sync_game_cursor_on_this_thread(display, w);
  Bool res = real_fn(display, w, root_return, child_return, root_x_return, root_y_return,
                     win_x_return, win_y_return, mask_return);
  if (res && mask_return && dolphin_hud::is_x11_game_input_suppressed()) {
    *mask_return &= ~kAllMouseButtonMasks;
  }
  return res;
}

__attribute__((visibility("default"))) int XWarpPointer(Display* display, Window src_w,
                                                        Window dest_w, int src_x, int src_y,
                                                        unsigned int src_width,
                                                        unsigned int src_height, int dest_x,
                                                        int dest_y) {
  if (dolphin_hud::is_x11_game_input_suppressed()) {
    // Prevent 3D games / Wine from snapping the cursor back to screen center while HUD menu is open
    return 1;
  }
  auto real_fn = resolve_x11_fn<PFN_XWarpPointer>("XWarpPointer", g_real_XWarpPointer);
  if (!real_fn) return 0;
  return real_fn(display, src_w, dest_w, src_x, src_y, src_width, src_height, dest_x, dest_y);
}

__attribute__((visibility("default"))) int XDefineCursor(Display* display, Window w,
                                                         Cursor cursor) {
  tl_cursor_display = display;
  tl_cursor_window = w;
  tl_saved_cursor = cursor;

  if (dolphin_hud::is_x11_game_input_suppressed()) {
    // Keep the native OS default arrow cursor visible while HUD menu is open
    auto fn_undef = resolve_x11_fn<PFN_XUndefineCursor>("XUndefineCursor", g_real_XUndefineCursor);
    if (fn_undef) {
      fn_undef(display, w);
      tl_cursor_overridden = true;
    }
    return 1;
  }
  tl_cursor_overridden = false;
  auto real_fn = resolve_x11_fn<PFN_XDefineCursor>("XDefineCursor", g_real_XDefineCursor);
  if (!real_fn) return 0;
  return real_fn(display, w, cursor);
}

}  // extern "C"
