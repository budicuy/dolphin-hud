#include "game_input_state.hpp"
#include "wayland_hook_logic.hpp"

#include <dlfcn.h>
#include <linux/input.h>
#include <time.h>

#include <algorithm>
#include <array>
#include <atomic>
#include <cstdarg>
#include <cstdint>
#include <cstring>
#include <mutex>
#include <map>

namespace {

// ----------------------------------------------------------------------------
// Minimal Wayland client ABI structs (zero DT_NEEDED / no wayland-client header)
// ----------------------------------------------------------------------------
struct wl_proxy;
struct wl_surface;
struct wl_array;
struct wl_pointer;
struct wl_keyboard;
struct wl_region;
struct zwp_relative_pointer_v1;
struct zwp_locked_pointer_v1;
struct zwp_confined_pointer_v1;

struct WlMessage {
  const char* name;
  const char* signature;
  const void** types;
};

struct WlInterface {
  const char* name;
  int version;
  int method_count;
  const WlMessage* methods;
  int event_count;
  const WlMessage* events;
};

struct WlPointerListener {
  void (*enter)(void* data, wl_pointer* pointer, uint32_t serial, wl_surface* surface, int32_t sx,
                int32_t sy);
  void (*leave)(void* data, wl_pointer* pointer, uint32_t serial, wl_surface* surface);
  void (*motion)(void* data, wl_pointer* pointer, uint32_t time, int32_t sx, int32_t sy);
  void (*button)(void* data, wl_pointer* pointer, uint32_t serial, uint32_t time, uint32_t button,
                 uint32_t state);
  void (*axis)(void* data, wl_pointer* pointer, uint32_t time, uint32_t axis, int32_t value);
  void (*frame)(void* data, wl_pointer* pointer);
  void (*axis_source)(void* data, wl_pointer* pointer, uint32_t axis_source);
  void (*axis_stop)(void* data, wl_pointer* pointer, uint32_t time, uint32_t axis);
  void (*axis_discrete)(void* data, wl_pointer* pointer, uint32_t axis, int32_t discrete);
  void (*axis_value120)(void* data, wl_pointer* pointer, uint32_t axis, int32_t value120);
  void (*axis_relative_direction)(void* data, wl_pointer* pointer, uint32_t axis,
                                  uint32_t direction);
  void (*warp)(void* data, wl_pointer* pointer, int32_t sx, int32_t sy);
};

struct WlKeyboardListener {
  void (*keymap)(void* data, wl_keyboard* keyboard, uint32_t format, int32_t fd, uint32_t size);
  void (*enter)(void* data, wl_keyboard* keyboard, uint32_t serial, wl_surface* surface,
                wl_array* keys);
  void (*leave)(void* data, wl_keyboard* keyboard, uint32_t serial, wl_surface* surface);
  void (*key)(void* data, wl_keyboard* keyboard, uint32_t serial, uint32_t time, uint32_t key,
              uint32_t state);
  void (*modifiers)(void* data, wl_keyboard* keyboard, uint32_t serial, uint32_t mods_depressed,
                    uint32_t mods_latched, uint32_t mods_locked, uint32_t group);
  void (*repeat_info)(void* data, wl_keyboard* keyboard, int32_t rate, int32_t delay);
};

struct ZwpRelativePointerListener {
  void (*relative_motion)(void* data, zwp_relative_pointer_v1* rel, uint32_t utime_hi,
                          uint32_t utime_lo, int32_t dx, int32_t dy, int32_t dx_unaccel,
                          int32_t dy_unaccel);
};

struct ZwpLockedPointerListener {
  void (*locked)(void* data, zwp_locked_pointer_v1* locked_ptr);
  void (*unlocked)(void* data, zwp_locked_pointer_v1* locked_ptr);
};

struct ZwpConfinedPointerListener {
  void (*confined)(void* data, zwp_confined_pointer_v1* confined_ptr);
  void (*unconfined)(void* data, zwp_confined_pointer_v1* confined_ptr);
};

using dolphin_hud::wl_hook::WlArgument;

extern "C" {
int wl_proxy_add_listener(wl_proxy* proxy, void (**implementation)(void), void* data);
wl_proxy* wl_proxy_marshal_array_flags(wl_proxy* proxy, uint32_t opcode,
                                       const WlInterface* interface, uint32_t version,
                                       uint32_t flags, WlArgument* args);
wl_proxy* wl_proxy_marshal_flags(wl_proxy* proxy, uint32_t opcode, const WlInterface* interface,
                                 uint32_t version, uint32_t flags, ...);
void wl_proxy_marshal_array(wl_proxy* proxy, uint32_t opcode, WlArgument* args);
void wl_proxy_marshal(wl_proxy* proxy, uint32_t opcode, ...);
wl_proxy* wl_proxy_marshal_array_constructor(wl_proxy* proxy, uint32_t opcode, WlArgument* args,
                                             const WlInterface* interface);
wl_proxy* wl_proxy_marshal_constructor(wl_proxy* proxy, uint32_t opcode,
                                       const WlInterface* interface, ...);
wl_proxy* wl_proxy_marshal_array_constructor_versioned(wl_proxy* proxy, uint32_t opcode,
                                                       WlArgument* args,
                                                       const WlInterface* interface,
                                                       uint32_t version);
wl_proxy* wl_proxy_marshal_constructor_versioned(wl_proxy* proxy, uint32_t opcode,
                                                 const WlInterface* interface, uint32_t version,
                                                 ...);
void wl_proxy_destroy(wl_proxy* proxy);
}  // extern "C"

constexpr uint32_t kWlMarshalFlagDestroy = 1u;

// Zero-TLS, sanitizer-free exact string comparison for early pre-constructor dlsym().
__attribute__((no_sanitize("address", "thread", "undefined"))) bool dhud_streq_raw(
    const char* a, const char* b) noexcept {
  if (!a || !b) return false;
  while (*a && *b) {
    if (*a != *b) return false;
    ++a;
    ++b;
  }
  return *a == *b;
}

__attribute__((no_sanitize("address", "thread", "undefined"))) bool dhud_is_wl_sym_raw(
    const char* symbol) noexcept {
  if (!symbol) return false;
  constexpr char kPrefix[] = "wl_proxy_";
  for (size_t i = 0; i < 9; ++i) {
    if (symbol[i] != kPrefix[i]) return false;
  }
  const char* suffix = symbol + 9;
  return dhud_streq_raw(suffix, "add_listener") || dhud_streq_raw(suffix, "marshal_flags") ||
         dhud_streq_raw(suffix, "marshal_array_flags") || dhud_streq_raw(suffix, "marshal") ||
         dhud_streq_raw(suffix, "marshal_array") || dhud_streq_raw(suffix, "marshal_constructor") ||
         dhud_streq_raw(suffix, "marshal_constructor_versioned") ||
         dhud_streq_raw(suffix, "marshal_array_constructor") ||
         dhud_streq_raw(suffix, "marshal_array_constructor_versioned") ||
         dhud_streq_raw(suffix, "destroy");
}

// ----------------------------------------------------------------------------
// 3-tier dynamic Wayland resolver (RTLD_NEXT -> NOLOAD -> RTLD_LOCAL cache)
// ----------------------------------------------------------------------------
using PFN_add_listener = int (*)(wl_proxy*, void (**)(void), void*);
using PFN_marshal_array_flags = wl_proxy* (*)(wl_proxy*, uint32_t, const WlInterface*, uint32_t,
                                              uint32_t, WlArgument*);
using PFN_marshal_array = void (*)(wl_proxy*, uint32_t, WlArgument*);
using PFN_marshal_array_ctor = wl_proxy* (*)(wl_proxy*, uint32_t, WlArgument*, const WlInterface*);
using PFN_marshal_array_ctor_ver = wl_proxy* (*)(wl_proxy*, uint32_t, WlArgument*,
                                                 const WlInterface*, uint32_t);
using PFN_destroy = void (*)(wl_proxy*);
using PFN_get_interface = const WlInterface* (*)(const wl_proxy*);
using PFN_get_version = uint32_t (*)(wl_proxy*);

std::atomic<void*> g_real_add_listener{nullptr};
std::atomic<void*> g_real_marshal_flags{nullptr};
std::atomic<void*> g_real_marshal_array_flags{nullptr};
std::atomic<void*> g_real_marshal{nullptr};
std::atomic<void*> g_real_marshal_array{nullptr};
std::atomic<void*> g_real_marshal_ctor{nullptr};
std::atomic<void*> g_real_marshal_ctor_ver{nullptr};
std::atomic<void*> g_real_marshal_array_ctor{nullptr};
std::atomic<void*> g_real_marshal_array_ctor_ver{nullptr};
std::atomic<void*> g_real_destroy{nullptr};
std::atomic<void*> g_real_get_interface{nullptr};
std::atomic<void*> g_real_get_version{nullptr};

void* hook_symbol_for_name(const char* name) noexcept {
  if (std::strcmp(name, "wl_proxy_add_listener") == 0) {
    return reinterpret_cast<void*>(&wl_proxy_add_listener);
  }
  if (std::strcmp(name, "wl_proxy_marshal_flags") == 0) {
    return reinterpret_cast<void*>(&wl_proxy_marshal_flags);
  }
  if (std::strcmp(name, "wl_proxy_marshal_array_flags") == 0) {
    return reinterpret_cast<void*>(&wl_proxy_marshal_array_flags);
  }
  if (std::strcmp(name, "wl_proxy_marshal") == 0) {
    return reinterpret_cast<void*>(&wl_proxy_marshal);
  }
  if (std::strcmp(name, "wl_proxy_marshal_array") == 0) {
    return reinterpret_cast<void*>(&wl_proxy_marshal_array);
  }
  if (std::strcmp(name, "wl_proxy_marshal_constructor") == 0) {
    return reinterpret_cast<void*>(&wl_proxy_marshal_constructor);
  }
  if (std::strcmp(name, "wl_proxy_marshal_constructor_versioned") == 0) {
    return reinterpret_cast<void*>(&wl_proxy_marshal_constructor_versioned);
  }
  if (std::strcmp(name, "wl_proxy_marshal_array_constructor") == 0) {
    return reinterpret_cast<void*>(&wl_proxy_marshal_array_constructor);
  }
  if (std::strcmp(name, "wl_proxy_marshal_array_constructor_versioned") == 0) {
    return reinterpret_cast<void*>(&wl_proxy_marshal_array_constructor_versioned);
  }
  if (std::strcmp(name, "wl_proxy_destroy") == 0) {
    return reinterpret_cast<void*>(&wl_proxy_destroy);
  }
  return nullptr;
}

void cache_observed_wl_sym(const char* name, void* sym) noexcept {
  if (!name || !sym || sym == hook_symbol_for_name(name)) {
    return;  // Never self-poison g_real_* with our own hook pointer.
  }
  auto store_if_empty = [sym](std::atomic<void*>& slot) noexcept {
    void* expected = nullptr;
    slot.compare_exchange_strong(expected, sym, std::memory_order_release,
                                 std::memory_order_relaxed);
  };
  if (std::strcmp(name, "wl_proxy_add_listener") == 0) {
    store_if_empty(g_real_add_listener);
  } else if (std::strcmp(name, "wl_proxy_marshal_flags") == 0) {
    store_if_empty(g_real_marshal_flags);
  } else if (std::strcmp(name, "wl_proxy_marshal_array_flags") == 0) {
    store_if_empty(g_real_marshal_array_flags);
  } else if (std::strcmp(name, "wl_proxy_marshal") == 0) {
    store_if_empty(g_real_marshal);
  } else if (std::strcmp(name, "wl_proxy_marshal_array") == 0) {
    store_if_empty(g_real_marshal_array);
  } else if (std::strcmp(name, "wl_proxy_marshal_constructor") == 0) {
    store_if_empty(g_real_marshal_ctor);
  } else if (std::strcmp(name, "wl_proxy_marshal_constructor_versioned") == 0) {
    store_if_empty(g_real_marshal_ctor_ver);
  } else if (std::strcmp(name, "wl_proxy_marshal_array_constructor") == 0) {
    store_if_empty(g_real_marshal_array_ctor);
  } else if (std::strcmp(name, "wl_proxy_marshal_array_constructor_versioned") == 0) {
    store_if_empty(g_real_marshal_array_ctor_ver);
  } else if (std::strcmp(name, "wl_proxy_destroy") == 0) {
    store_if_empty(g_real_destroy);
  }
}

void seed_companion_wl_syms(void* handle, void* (*raw_dlsym)(void*, const char*)) noexcept {
  if (!handle || !raw_dlsym) return;
  void* lookup_handle = (handle == RTLD_DEFAULT) ? RTLD_NEXT : handle;
  auto seed = [lookup_handle, raw_dlsym](const char* name, std::atomic<void*>& slot) noexcept {
    if (slot.load(std::memory_order_acquire) != nullptr) return;
    void* s = raw_dlsym(lookup_handle, name);
    if (s && s != hook_symbol_for_name(name)) {
      void* expected = nullptr;
      slot.compare_exchange_strong(expected, s, std::memory_order_release,
                                   std::memory_order_relaxed);
    }
  };
  seed("wl_proxy_marshal_flags", g_real_marshal_flags);
  seed("wl_proxy_marshal_array_flags", g_real_marshal_array_flags);
  seed("wl_proxy_marshal", g_real_marshal);
  seed("wl_proxy_marshal_array", g_real_marshal_array);
  seed("wl_proxy_marshal_constructor", g_real_marshal_ctor);
  seed("wl_proxy_marshal_array_constructor", g_real_marshal_array_ctor);
  seed("wl_proxy_marshal_constructor_versioned", g_real_marshal_ctor_ver);
  seed("wl_proxy_marshal_array_constructor_versioned", g_real_marshal_array_ctor_ver);
  seed("wl_proxy_get_interface", g_real_get_interface);
  seed("wl_proxy_get_version", g_real_get_version);
}

template <typename FnPtr>
FnPtr resolve_wl_fn(const char* name, std::atomic<void*>& cache) noexcept {
  void* cached = cache.load(std::memory_order_acquire);
  if (cached) {
    return reinterpret_cast<FnPtr>(cached);
  }
  void* self_hook = hook_symbol_for_name(name);
  void* sym = dolphin_hud::real_dlsym(RTLD_NEXT, name);
  if (!sym || sym == self_hook) {
    sym = nullptr;
    void* lib = dlopen("libwayland-client.so.0", RTLD_LAZY | RTLD_NOLOAD);
    if (!lib) {
      lib = dlopen("libwayland-client.so", RTLD_LAZY | RTLD_NOLOAD);
    }
    if (lib) {
      void* candidate = dolphin_hud::real_dlsym(lib, name);
      if (candidate && candidate != self_hook) {
        sym = candidate;
      }
      dlclose(lib);
    }
  }
  if (sym) {
    cache.store(sym, std::memory_order_release);
  }
  return reinterpret_cast<FnPtr>(sym);
}

const WlInterface* safe_get_interface(const wl_proxy* proxy) noexcept {
  if (!proxy) return nullptr;
  auto fn = resolve_wl_fn<PFN_get_interface>("wl_proxy_get_interface", g_real_get_interface);
  return fn ? fn(proxy) : nullptr;
}

uint32_t safe_get_version(wl_proxy* proxy) noexcept {
  if (!proxy) return 0;
  auto fn = resolve_wl_fn<PFN_get_version>("wl_proxy_get_version", g_real_get_version);
  return fn ? fn(proxy) : 0;
}

// ----------------------------------------------------------------------------
// Tracked proxy states (never hold g_state_mutex across callbacks or real_* calls)
// ----------------------------------------------------------------------------
enum class CursorMode : uint8_t {
  None = 0,
  Surface = 1,
  Shape = 2,
};

struct PointerState {
  std::array<void (*)(void), 12> orig_listener{};
  size_t slot_count = 0;
  void* orig_data = nullptr;
  uint32_t version = 1;
  uint32_t last_enter_serial = 0;
  void* last_surface = nullptr;
  CursorMode cursor_mode = CursorMode::None;
  void* saved_cursor_surface = nullptr;
  int32_t saved_hx = 0;
  int32_t saved_hy = 0;
  uint32_t saved_shape = 1;
  void* cursor_shape_device_proxy = nullptr;
  bool cursor_hidden_by_us = false;
  dolphin_hud::wl_hook::SuppressStateTracker tracker{};
};

struct KeyboardState {
  std::array<void (*)(void), 6> orig_listener{};
  size_t slot_count = 0;
  void* orig_data = nullptr;
  uint32_t version = 1;
  dolphin_hud::wl_hook::SuppressStateTracker tracker{};
};

struct RelativePointerState {
  std::array<void (*)(void), 1> orig_listener{};
  void* orig_data = nullptr;
  void* pointer_proxy = nullptr;
};

struct ConstraintState {
  bool is_lock = false;
  bool active = false;
  bool has_listener = false;
  std::array<void (*)(void), 2> orig_listener{};
  void* orig_data = nullptr;
  void* pointer_proxy = nullptr;
};

// Lock order: g_cursor_rpc_mutex -> g_state_mutex (never reversed).
// g_cursor_rpc_mutex prevents concurrent destruction of a wl_pointer/wl_surface/shape device while
// sync_pointer_cursor_state() dispatches an outbound set_cursor/set_shape request.
std::mutex g_cursor_rpc_mutex;
std::mutex g_state_mutex;
uintptr_t proxy_key(const void* p) noexcept { return reinterpret_cast<uintptr_t>(p); }

// Ordered by integer address for deterministic iteration across all proxy tables.
std::map<uintptr_t, PointerState> g_pointers;
std::map<uintptr_t, KeyboardState> g_keyboards;
std::map<uintptr_t, RelativePointerState> g_rel_pointers;
std::map<uintptr_t, ConstraintState> g_constraints;
std::map<uintptr_t, void*> g_shape_device_to_pointer;
std::map<uintptr_t, void*> g_rel_to_pointer_hint;

void update_constrained_flag_locked() noexcept {
  bool constrained = false;
  for (const auto& [_, cs] : g_constraints) {
    if (cs.active || !cs.has_listener) {
      constrained = true;
      break;
    }
  }
  dolphin_hud::set_wayland_pointer_constrained(constrained);
}

void update_cursor_hidden_flag_locked() noexcept {
  bool any_hidden = false;
  for (const auto& [_, ps] : g_pointers) {
    if (ps.cursor_hidden_by_us) {
      any_hidden = true;
      break;
    }
  }
  dolphin_hud::set_wayland_cursor_hidden_by_hook(any_hidden);
}

void cleanup_destroyed_proxy(void* proxy) noexcept {
  if (!proxy) return;
  bool notify_unlocked = false;
  bool notify_unconfined = false;
  bool notify_kbd_leave = false;
  {
    std::lock_guard<std::mutex> lock(g_state_mutex);

    bool ptr_removed = (g_pointers.erase(proxy_key(proxy)) > 0);
    bool cursor_hidden_changed = ptr_removed;
    notify_kbd_leave = (g_keyboards.erase(proxy_key(proxy)) > 0);
    g_rel_pointers.erase(proxy_key(proxy));
    g_rel_to_pointer_hint.erase(proxy_key(proxy));
    g_shape_device_to_pointer.erase(proxy_key(proxy));

    bool removed_active_lock = false;
    bool removed_active_confine = false;
    bool constraint_removed = false;
    if (auto cit = g_constraints.find(proxy_key(proxy)); cit != g_constraints.end()) {
      constraint_removed = true;
      if (cit->second.active) {
        if (cit->second.is_lock) {
          removed_active_lock = true;
        } else {
          removed_active_confine = true;
        }
      }
      g_constraints.erase(cit);
    }

    // Clear all back-references pointing to proxy (prevents UAF when wl_pointer is destroyed
    // before wp_cursor_shape_device_v1 / zwp_relative_pointer_v1 / constraints).
    for (auto it = g_shape_device_to_pointer.begin(); it != g_shape_device_to_pointer.end();) {
      if (it->second == proxy) {
        it = g_shape_device_to_pointer.erase(it);
      } else {
        ++it;
      }
    }
    for (auto it = g_rel_to_pointer_hint.begin(); it != g_rel_to_pointer_hint.end();) {
      if (it->second == proxy) {
        it = g_rel_to_pointer_hint.erase(it);
      } else {
        ++it;
      }
    }
    for (auto& [_, rs] : g_rel_pointers) {
      if (rs.pointer_proxy == proxy) {
        rs.pointer_proxy = nullptr;
      }
    }
    for (auto& [_, cs] : g_constraints) {
      if (cs.pointer_proxy == proxy) {
        cs.pointer_proxy = nullptr;
      }
    }

    for (auto& [_, ps] : g_pointers) {
      if (ps.saved_cursor_surface == proxy) {
        ps.saved_cursor_surface = nullptr;
        if (ps.cursor_mode == CursorMode::Surface) {
          ps.cursor_mode = CursorMode::None;
        }
      }
      if (ps.last_surface == proxy) {
        ps.last_surface = nullptr;
        ps.last_enter_serial = 0;
        if (ps.cursor_hidden_by_us) {
          ps.cursor_hidden_by_us = false;
          cursor_hidden_changed = true;
        }
      }
      if (ps.cursor_shape_device_proxy == proxy) {
        ps.cursor_shape_device_proxy = nullptr;
        if (ps.cursor_mode == CursorMode::Shape) {
          ps.cursor_mode = CursorMode::None;
        }
      }
    }

    if (constraint_removed) {
      update_constrained_flag_locked();
      if (removed_active_lock) {
        bool any_lock = false;
        for (const auto& [_, cs] : g_constraints) {
          if (cs.is_lock && cs.active) {
            any_lock = true;
            break;
          }
        }
        notify_unlocked = !any_lock;
      }
      if (removed_active_confine) {
        bool any_confine = false;
        for (const auto& [_, cs] : g_constraints) {
          if (!cs.is_lock && cs.active) {
            any_confine = true;
            break;
          }
        }
        notify_unconfined = !any_confine;
      }
    }
    if (cursor_hidden_changed) {
      update_cursor_hidden_flag_locked();
    }
  }

  if (notify_unlocked) {
    dolphin_hud::push_wayland_hook_event(
        {dolphin_hud::WaylandHookEventType::PointerLockedChanged, 0, 0, 0.0f, 0.0f});
  }
  if (notify_unconfined) {
    dolphin_hud::push_wayland_hook_event(
        {dolphin_hud::WaylandHookEventType::PointerConfinedChanged, 0, 0, 0.0f, 0.0f});
  }
  if (notify_kbd_leave) {
    dolphin_hud::push_wayland_hook_event(
        {dolphin_hud::WaylandHookEventType::KeyboardLeave, 0, 0, 0.0f, 0.0f});
  }
}

void sync_pointer_cursor_state(void* ptr_proxy) noexcept {
  if (!ptr_proxy) return;
  const bool suppressed = dolphin_hud::is_game_input_suppressed();

  std::lock_guard<std::mutex> rpc_lock(g_cursor_rpc_mutex);
  bool do_hide = false;
  bool do_restore_surface = false;
  bool do_restore_shape = false;
  uint32_t serial = 0;
  uint32_t ptr_ver = 1;
  void* restore_surface = nullptr;
  int32_t hx = 0;
  int32_t hy = 0;
  void* shape_dev = nullptr;
  uint32_t saved_shape = 1;

  {
    std::lock_guard<std::mutex> lock(g_state_mutex);
    auto it = g_pointers.find(proxy_key(ptr_proxy));
    if (it == g_pointers.end()) {
      return;
    }
    PointerState& ps = it->second;
    serial = ps.last_enter_serial;
    ptr_ver = (ps.version > 0) ? ps.version : 1u;

    if (suppressed && !ps.cursor_hidden_by_us && serial != 0) {
      ps.cursor_hidden_by_us = true;
      do_hide = true;
      update_cursor_hidden_flag_locked();
    } else if (!suppressed && ps.cursor_hidden_by_us) {
      ps.cursor_hidden_by_us = false;
      update_cursor_hidden_flag_locked();
      if (serial != 0) {
        if (ps.cursor_mode == CursorMode::Shape && ps.cursor_shape_device_proxy != nullptr) {
          do_restore_shape = true;
          shape_dev = ps.cursor_shape_device_proxy;
          saved_shape = ps.saved_shape;
        } else if (ps.cursor_mode == CursorMode::Surface) {
          do_restore_surface = true;
          restore_surface = ps.saved_cursor_surface;
          hx = ps.saved_hx;
          hy = ps.saved_hy;
        }
      }
    }
  }

  auto fn_maf = resolve_wl_fn<PFN_marshal_array_flags>("wl_proxy_marshal_array_flags",
                                                       g_real_marshal_array_flags);
  if (!fn_maf) return;

  if (do_hide) {
    WlArgument args[4]{};
    args[0].u = serial;
    args[1].o = nullptr;
    args[2].i = 0;
    args[3].i = 0;
    fn_maf(static_cast<wl_proxy*>(ptr_proxy), 0u /* set_cursor */, nullptr, ptr_ver, 0u, args);
  } else if (do_restore_shape && shape_dev) {
    const uint32_t shape_ver = std::max(1u, safe_get_version(static_cast<wl_proxy*>(shape_dev)));
    WlArgument args[2]{};
    args[0].u = serial;
    args[1].u = saved_shape;
    fn_maf(static_cast<wl_proxy*>(shape_dev), 1u /* set_shape */, nullptr, shape_ver, 0u, args);
  } else if (do_restore_surface) {
    WlArgument args[4]{};
    args[0].u = serial;
    args[1].o = restore_surface;
    args[2].i = hx;
    args[3].i = hy;
    fn_maf(static_cast<wl_proxy*>(ptr_proxy), 0u /* set_cursor */, nullptr, ptr_ver, 0u, args);
  }
}

void sync_all_pointer_cursors() noexcept {
  void* ptrs[8]{};
  size_t count = 0;
  {
    std::lock_guard<std::mutex> lock(g_state_mutex);
    for (const auto& [ptr, _] : g_pointers) {
      if (count >= 8) break;
      ptrs[count++] = reinterpret_cast<void*>(ptr);
    }
  }
  for (size_t i = 0; i < count; ++i) {
    sync_pointer_cursor_state(ptrs[i]);
  }
}

// ----------------------------------------------------------------------------
// Wrapped Wayland listener callbacks
// ----------------------------------------------------------------------------
void wrap_ptr_enter(void* /*data*/, wl_pointer* pointer, uint32_t serial, wl_surface* surface,
                    int32_t sx, int32_t sy) {
  void (*fn)(void*, wl_pointer*, uint32_t, wl_surface*, int32_t, int32_t) = nullptr;
  void* orig_data = nullptr;
  {
    std::lock_guard<std::mutex> lock(g_state_mutex);
    auto it = g_pointers.find(proxy_key(pointer));
    if (it == g_pointers.end()) return;
    it->second.last_enter_serial = serial;
    it->second.last_surface = surface;
    // Wayland requires clients to re-set the cursor image on every wl_pointer.enter.
    it->second.cursor_hidden_by_us = false;
    update_cursor_hidden_flag_locked();
    if (it->second.slot_count > 0) {
      fn = reinterpret_cast<decltype(fn)>(it->second.orig_listener[0]);
      orig_data = it->second.orig_data;
    }
  }
  dolphin_hud::push_wayland_hook_event({dolphin_hud::WaylandHookEventType::PointerEnter, serial, 0,
                                        static_cast<float>(sx) / 256.0f,
                                        static_cast<float>(sy) / 256.0f});
  sync_pointer_cursor_state(pointer);
  if (fn) fn(orig_data, pointer, serial, surface, sx, sy);
}

void wrap_ptr_leave(void* /*data*/, wl_pointer* pointer, uint32_t serial, wl_surface* surface) {
  void (*fn)(void*, wl_pointer*, uint32_t, wl_surface*) = nullptr;
  void* orig_data = nullptr;
  {
    std::lock_guard<std::mutex> lock(g_state_mutex);
    auto it = g_pointers.find(proxy_key(pointer));
    if (it == g_pointers.end()) return;
    it->second.last_enter_serial = 0;
    it->second.last_surface = nullptr;
    it->second.cursor_hidden_by_us = false;
    update_cursor_hidden_flag_locked();
    if (it->second.slot_count > 1) {
      fn = reinterpret_cast<decltype(fn)>(it->second.orig_listener[1]);
      orig_data = it->second.orig_data;
    }
  }
  dolphin_hud::push_wayland_hook_event(
      {dolphin_hud::WaylandHookEventType::PointerLeave, serial, 0, 0.0f, 0.0f});
  if (fn) fn(orig_data, pointer, serial, surface);
}

void wrap_ptr_motion(void* /*data*/, wl_pointer* pointer, uint32_t time, int32_t sx, int32_t sy) {
  sync_pointer_cursor_state(pointer);
  const bool suppressed = dolphin_hud::is_game_input_suppressed();
  void (*fn)(void*, wl_pointer*, uint32_t, int32_t, int32_t) = nullptr;
  void* orig_data = nullptr;
  {
    std::lock_guard<std::mutex> lock(g_state_mutex);
    auto it = g_pointers.find(proxy_key(pointer));
    if (it == g_pointers.end()) return;
    if (!suppressed && it->second.slot_count > 2) {
      fn = reinterpret_cast<decltype(fn)>(it->second.orig_listener[2]);
      orig_data = it->second.orig_data;
    }
  }
  if (suppressed) {
    if (!dolphin_hud::is_wayland_pointer_constrained()) {
      dolphin_hud::push_wayland_hook_event({dolphin_hud::WaylandHookEventType::PointerMotion, 0, 0,
                                            static_cast<float>(sx) / 256.0f,
                                            static_cast<float>(sy) / 256.0f});
    }
    return;
  }
  if (fn) fn(orig_data, pointer, time, sx, sy);
}

void wrap_ptr_button(void* /*data*/, wl_pointer* pointer, uint32_t serial, uint32_t time,
                     uint32_t button, uint32_t state) {
  sync_pointer_cursor_state(pointer);
  const bool suppressed = dolphin_hud::is_game_input_suppressed();
  bool forward = false;
  void (*fn)(void*, wl_pointer*, uint32_t, uint32_t, uint32_t, uint32_t) = nullptr;
  void* orig_data = nullptr;
  {
    std::lock_guard<std::mutex> lock(g_state_mutex);
    auto it = g_pointers.find(proxy_key(pointer));
    if (it == g_pointers.end()) return;
    forward = it->second.tracker.should_forward_button(button, state, suppressed);
    if (forward && it->second.slot_count > 3) {
      fn = reinterpret_cast<decltype(fn)>(it->second.orig_listener[3]);
      orig_data = it->second.orig_data;
    }
  }
  // Always enqueue releases (state == 0) so InputManager::mouse_buttons_ never stays stuck true
  // if the HUD menu closed while a button was still held.
  if (suppressed || state == 0u) {
    dolphin_hud::push_wayland_hook_event(
        {dolphin_hud::WaylandHookEventType::PointerButton, button, state, 0.0f, 0.0f});
  }
  if (fn) fn(orig_data, pointer, serial, time, button, state);
}

void wrap_ptr_axis(void* /*data*/, wl_pointer* pointer, uint32_t time, uint32_t axis,
                   int32_t value) {
  const bool suppressed = dolphin_hud::is_game_input_suppressed();
  void (*fn)(void*, wl_pointer*, uint32_t, uint32_t, int32_t) = nullptr;
  void* orig_data = nullptr;
  {
    std::lock_guard<std::mutex> lock(g_state_mutex);
    auto it = g_pointers.find(proxy_key(pointer));
    if (it == g_pointers.end()) return;
    if (!suppressed && it->second.slot_count > 4) {
      fn = reinterpret_cast<decltype(fn)>(it->second.orig_listener[4]);
      orig_data = it->second.orig_data;
    }
  }
  if (suppressed) {
    if (value != 0) {
      const float delta = static_cast<float>(-static_cast<double>(value) / 256.0 / 15.0);
      const float wx = (axis == 1u) ? delta : 0.0f;
      const float wy = (axis == 0u) ? delta : 0.0f;
      dolphin_hud::push_wayland_hook_event(
          {dolphin_hud::WaylandHookEventType::PointerAxis, axis, 0, wx, wy});
    }
    return;
  }
  if (fn) fn(orig_data, pointer, time, axis, value);
}

void wrap_ptr_frame(void* /*data*/, wl_pointer* pointer) {
  void (*fn)(void*, wl_pointer*) = nullptr;
  void* orig_data = nullptr;
  {
    std::lock_guard<std::mutex> lock(g_state_mutex);
    auto it = g_pointers.find(proxy_key(pointer));
    if (it == g_pointers.end()) return;
    if (it->second.slot_count > 5) {
      fn = reinterpret_cast<decltype(fn)>(it->second.orig_listener[5]);
      orig_data = it->second.orig_data;
    }
  }
  if (fn) fn(orig_data, pointer);
}

void wrap_ptr_axis_source(void* /*data*/, wl_pointer* pointer, uint32_t axis_source) {
  if (dolphin_hud::is_game_input_suppressed()) return;
  void (*fn)(void*, wl_pointer*, uint32_t) = nullptr;
  void* orig_data = nullptr;
  {
    std::lock_guard<std::mutex> lock(g_state_mutex);
    auto it = g_pointers.find(proxy_key(pointer));
    if (it == g_pointers.end() || it->second.slot_count <= 6) return;
    fn = reinterpret_cast<decltype(fn)>(it->second.orig_listener[6]);
    orig_data = it->second.orig_data;
  }
  if (fn) fn(orig_data, pointer, axis_source);
}

void wrap_ptr_axis_stop(void* /*data*/, wl_pointer* pointer, uint32_t time, uint32_t axis) {
  if (dolphin_hud::is_game_input_suppressed()) return;
  void (*fn)(void*, wl_pointer*, uint32_t, uint32_t) = nullptr;
  void* orig_data = nullptr;
  {
    std::lock_guard<std::mutex> lock(g_state_mutex);
    auto it = g_pointers.find(proxy_key(pointer));
    if (it == g_pointers.end() || it->second.slot_count <= 7) return;
    fn = reinterpret_cast<decltype(fn)>(it->second.orig_listener[7]);
    orig_data = it->second.orig_data;
  }
  if (fn) fn(orig_data, pointer, time, axis);
}

void wrap_ptr_axis_discrete(void* /*data*/, wl_pointer* pointer, uint32_t axis, int32_t discrete) {
  if (dolphin_hud::is_game_input_suppressed()) return;
  void (*fn)(void*, wl_pointer*, uint32_t, int32_t) = nullptr;
  void* orig_data = nullptr;
  {
    std::lock_guard<std::mutex> lock(g_state_mutex);
    auto it = g_pointers.find(proxy_key(pointer));
    if (it == g_pointers.end() || it->second.slot_count <= 8) return;
    fn = reinterpret_cast<decltype(fn)>(it->second.orig_listener[8]);
    orig_data = it->second.orig_data;
  }
  if (fn) fn(orig_data, pointer, axis, discrete);
}

void wrap_ptr_axis_value120(void* /*data*/, wl_pointer* pointer, uint32_t axis, int32_t value120) {
  if (dolphin_hud::is_game_input_suppressed()) return;
  void (*fn)(void*, wl_pointer*, uint32_t, int32_t) = nullptr;
  void* orig_data = nullptr;
  {
    std::lock_guard<std::mutex> lock(g_state_mutex);
    auto it = g_pointers.find(proxy_key(pointer));
    if (it == g_pointers.end() || it->second.slot_count <= 9) return;
    fn = reinterpret_cast<decltype(fn)>(it->second.orig_listener[9]);
    orig_data = it->second.orig_data;
  }
  if (fn) fn(orig_data, pointer, axis, value120);
}

void wrap_ptr_axis_rel_dir(void* /*data*/, wl_pointer* pointer, uint32_t axis, uint32_t direction) {
  if (dolphin_hud::is_game_input_suppressed()) return;
  void (*fn)(void*, wl_pointer*, uint32_t, uint32_t) = nullptr;
  void* orig_data = nullptr;
  {
    std::lock_guard<std::mutex> lock(g_state_mutex);
    auto it = g_pointers.find(proxy_key(pointer));
    if (it == g_pointers.end() || it->second.slot_count <= 10) return;
    fn = reinterpret_cast<decltype(fn)>(it->second.orig_listener[10]);
    orig_data = it->second.orig_data;
  }
  if (fn) fn(orig_data, pointer, axis, direction);
}

void wrap_ptr_warp(void* /*data*/, wl_pointer* pointer, int32_t sx, int32_t sy) {
  if (dolphin_hud::is_game_input_suppressed()) return;
  void (*fn)(void*, wl_pointer*, int32_t, int32_t) = nullptr;
  void* orig_data = nullptr;
  {
    std::lock_guard<std::mutex> lock(g_state_mutex);
    auto it = g_pointers.find(proxy_key(pointer));
    if (it == g_pointers.end() || it->second.slot_count <= 11) return;
    fn = reinterpret_cast<decltype(fn)>(it->second.orig_listener[11]);
    orig_data = it->second.orig_data;
  }
  if (fn) fn(orig_data, pointer, sx, sy);
}

void wrap_kbd_keymap(void* /*data*/, wl_keyboard* kbd, uint32_t format, int32_t fd, uint32_t size) {
  void (*fn)(void*, wl_keyboard*, uint32_t, int32_t, uint32_t) = nullptr;
  void* orig_data = nullptr;
  {
    std::lock_guard<std::mutex> lock(g_state_mutex);
    auto it = g_keyboards.find(proxy_key(kbd));
    if (it == g_keyboards.end() || it->second.slot_count <= 0) return;
    fn = reinterpret_cast<decltype(fn)>(it->second.orig_listener[0]);
    orig_data = it->second.orig_data;
  }
  if (fn) fn(orig_data, kbd, format, fd, size);
}

void wrap_kbd_enter(void* /*data*/, wl_keyboard* kbd, uint32_t serial, wl_surface* surface,
                    wl_array* keys) {
  void (*fn)(void*, wl_keyboard*, uint32_t, wl_surface*, wl_array*) = nullptr;
  void* orig_data = nullptr;
  {
    std::lock_guard<std::mutex> lock(g_state_mutex);
    auto it = g_keyboards.find(proxy_key(kbd));
    if (it == g_keyboards.end() || it->second.slot_count <= 1) return;
    fn = reinterpret_cast<decltype(fn)>(it->second.orig_listener[1]);
    orig_data = it->second.orig_data;
  }
  if (fn) fn(orig_data, kbd, serial, surface, keys);
}

void wrap_kbd_leave(void* /*data*/, wl_keyboard* kbd, uint32_t serial, wl_surface* surface) {
  void (*fn)(void*, wl_keyboard*, uint32_t, wl_surface*) = nullptr;
  void* orig_data = nullptr;
  bool found = false;
  {
    std::lock_guard<std::mutex> lock(g_state_mutex);
    auto it = g_keyboards.find(proxy_key(kbd));
    if (it != g_keyboards.end()) {
      found = true;
      it->second.tracker.game_keys_down.reset();
      if (it->second.slot_count > 2) {
        fn = reinterpret_cast<decltype(fn)>(it->second.orig_listener[2]);
        orig_data = it->second.orig_data;
      }
    }
  }
  if (!found) return;
  dolphin_hud::push_wayland_hook_event(
      {dolphin_hud::WaylandHookEventType::KeyboardLeave, 0, 0, 0.0f, 0.0f});
  if (fn) fn(orig_data, kbd, serial, surface);
}

void wrap_kbd_key(void* /*data*/, wl_keyboard* kbd, uint32_t serial, uint32_t time, uint32_t key,
                  uint32_t state) {
  // Always forward key events to HUD queue so F12 / F11 hotkeys work even when unsuppressed.
  dolphin_hud::push_wayland_hook_event(
      {dolphin_hud::WaylandHookEventType::Key, key, state, 0.0f, 0.0f});
  // Trigger cursor hide/restore transition promptly when toggling via keyboard without mouse
  // motion.
  sync_all_pointer_cursors();

  const bool suppressed = dolphin_hud::is_game_input_suppressed();
  void (*fn)(void*, wl_keyboard*, uint32_t, uint32_t, uint32_t, uint32_t) = nullptr;
  void* orig_data = nullptr;
  {
    std::lock_guard<std::mutex> lock(g_state_mutex);
    auto it = g_keyboards.find(proxy_key(kbd));
    if (it == g_keyboards.end()) return;
    const bool forward = it->second.tracker.should_forward_key(key, state, suppressed);
    if (forward && it->second.slot_count > 3) {
      fn = reinterpret_cast<decltype(fn)>(it->second.orig_listener[3]);
      orig_data = it->second.orig_data;
    }
  }
  if (fn) fn(orig_data, kbd, serial, time, key, state);
}

void wrap_kbd_modifiers(void* /*data*/, wl_keyboard* kbd, uint32_t serial, uint32_t depressed,
                        uint32_t latched, uint32_t locked, uint32_t group) {
  dolphin_hud::push_wayland_hook_event(
      {dolphin_hud::WaylandHookEventType::KeyboardModifiers, depressed, 0, 0.0f, 0.0f});
  void (*fn)(void*, wl_keyboard*, uint32_t, uint32_t, uint32_t, uint32_t, uint32_t) = nullptr;
  void* orig_data = nullptr;
  {
    std::lock_guard<std::mutex> lock(g_state_mutex);
    auto it = g_keyboards.find(proxy_key(kbd));
    if (it == g_keyboards.end() || it->second.slot_count <= 4) return;
    fn = reinterpret_cast<decltype(fn)>(it->second.orig_listener[4]);
    orig_data = it->second.orig_data;
  }
  if (fn) fn(orig_data, kbd, serial, depressed, latched, locked, group);
}

void wrap_kbd_repeat_info(void* /*data*/, wl_keyboard* kbd, int32_t rate, int32_t delay) {
  void (*fn)(void*, wl_keyboard*, int32_t, int32_t) = nullptr;
  void* orig_data = nullptr;
  {
    std::lock_guard<std::mutex> lock(g_state_mutex);
    auto it = g_keyboards.find(proxy_key(kbd));
    if (it == g_keyboards.end() || it->second.slot_count <= 5) return;
    fn = reinterpret_cast<decltype(fn)>(it->second.orig_listener[5]);
    orig_data = it->second.orig_data;
  }
  if (fn) fn(orig_data, kbd, rate, delay);
}

void wrap_rel_motion(void* /*data*/, zwp_relative_pointer_v1* rel, uint32_t utime_hi,
                     uint32_t utime_lo, int32_t dx, int32_t dy, int32_t dx_unaccel,
                     int32_t dy_unaccel) {
  void* ptr_proxy = nullptr;
  void (*fn)(void*, zwp_relative_pointer_v1*, uint32_t, uint32_t, int32_t, int32_t, int32_t,
             int32_t) = nullptr;
  void* orig_data = nullptr;
  {
    std::lock_guard<std::mutex> lock(g_state_mutex);
    auto it = g_rel_pointers.find(proxy_key(rel));
    if (it == g_rel_pointers.end()) return;
    ptr_proxy = it->second.pointer_proxy;
    fn = reinterpret_cast<decltype(fn)>(it->second.orig_listener[0]);
    orig_data = it->second.orig_data;
  }
  if (ptr_proxy) {
    sync_pointer_cursor_state(ptr_proxy);
  }
  if (dolphin_hud::is_game_input_suppressed()) {
    dolphin_hud::push_wayland_hook_event({dolphin_hud::WaylandHookEventType::RelativeMotion, 0, 0,
                                          static_cast<float>(dx) / 256.0f,
                                          static_cast<float>(dy) / 256.0f});
    return;
  }
  if (fn) fn(orig_data, rel, utime_hi, utime_lo, dx, dy, dx_unaccel, dy_unaccel);
}

void wrap_locked_locked(void* /*data*/, zwp_locked_pointer_v1* locked_ptr) {
  void (*fn)(void*, zwp_locked_pointer_v1*) = nullptr;
  void* orig_data = nullptr;
  {
    std::lock_guard<std::mutex> lock(g_state_mutex);
    auto it = g_constraints.find(proxy_key(locked_ptr));
    if (it != g_constraints.end()) {
      it->second.active = true;
      fn = reinterpret_cast<decltype(fn)>(it->second.orig_listener[0]);
      orig_data = it->second.orig_data;
      update_constrained_flag_locked();
    }
  }
  dolphin_hud::push_wayland_hook_event(
      {dolphin_hud::WaylandHookEventType::PointerLockedChanged, 0, 1, 0.0f, 0.0f});
  if (fn) fn(orig_data, locked_ptr);
}

void wrap_locked_unlocked(void* /*data*/, zwp_locked_pointer_v1* locked_ptr) {
  void (*fn)(void*, zwp_locked_pointer_v1*) = nullptr;
  void* orig_data = nullptr;
  {
    std::lock_guard<std::mutex> lock(g_state_mutex);
    auto it = g_constraints.find(proxy_key(locked_ptr));
    if (it != g_constraints.end()) {
      it->second.active = false;
      fn = reinterpret_cast<decltype(fn)>(it->second.orig_listener[1]);
      orig_data = it->second.orig_data;
      update_constrained_flag_locked();
    }
  }
  dolphin_hud::push_wayland_hook_event(
      {dolphin_hud::WaylandHookEventType::PointerLockedChanged, 0, 0, 0.0f, 0.0f});
  if (fn) fn(orig_data, locked_ptr);
}

void wrap_confined_confined(void* /*data*/, zwp_confined_pointer_v1* confined_ptr) {
  void (*fn)(void*, zwp_confined_pointer_v1*) = nullptr;
  void* orig_data = nullptr;
  {
    std::lock_guard<std::mutex> lock(g_state_mutex);
    auto it = g_constraints.find(proxy_key(confined_ptr));
    if (it != g_constraints.end()) {
      it->second.active = true;
      fn = reinterpret_cast<decltype(fn)>(it->second.orig_listener[0]);
      orig_data = it->second.orig_data;
      update_constrained_flag_locked();
    }
  }
  dolphin_hud::push_wayland_hook_event(
      {dolphin_hud::WaylandHookEventType::PointerConfinedChanged, 0, 1, 0.0f, 0.0f});
  if (fn) fn(orig_data, confined_ptr);
}

void wrap_confined_unconfined(void* /*data*/, zwp_confined_pointer_v1* confined_ptr) {
  void (*fn)(void*, zwp_confined_pointer_v1*) = nullptr;
  void* orig_data = nullptr;
  {
    std::lock_guard<std::mutex> lock(g_state_mutex);
    auto it = g_constraints.find(proxy_key(confined_ptr));
    if (it != g_constraints.end()) {
      it->second.active = false;
      fn = reinterpret_cast<decltype(fn)>(it->second.orig_listener[1]);
      orig_data = it->second.orig_data;
      update_constrained_flag_locked();
    }
  }
  dolphin_hud::push_wayland_hook_event(
      {dolphin_hud::WaylandHookEventType::PointerConfinedChanged, 0, 0, 0.0f, 0.0f});
  if (fn) fn(orig_data, confined_ptr);
}

WlPointerListener g_wrapped_pointer_listener = {
    wrap_ptr_enter,         wrap_ptr_leave,         wrap_ptr_motion,       wrap_ptr_button,
    wrap_ptr_axis,          wrap_ptr_frame,         wrap_ptr_axis_source,  wrap_ptr_axis_stop,
    wrap_ptr_axis_discrete, wrap_ptr_axis_value120, wrap_ptr_axis_rel_dir, wrap_ptr_warp,
};

WlKeyboardListener g_wrapped_keyboard_listener = {
    wrap_kbd_keymap, wrap_kbd_enter,     wrap_kbd_leave,
    wrap_kbd_key,    wrap_kbd_modifiers, wrap_kbd_repeat_info,
};

ZwpRelativePointerListener g_wrapped_rel_pointer_listener = {
    wrap_rel_motion,
};

ZwpLockedPointerListener g_wrapped_locked_listener = {
    wrap_locked_locked,
    wrap_locked_unlocked,
};

ZwpConfinedPointerListener g_wrapped_confined_listener = {
    wrap_confined_confined,
    wrap_confined_unconfined,
};

// ----------------------------------------------------------------------------
// Shared request interception logic for all marshal variants
// ----------------------------------------------------------------------------
bool is_intercepted_request_opcode(const WlInterface* iface, uint32_t opcode) noexcept {
  if (!iface || !iface->name || !iface->methods ||
      opcode >= static_cast<uint32_t>(iface->method_count) || !iface->methods[opcode].signature) {
    return false;
  }
  if (std::strcmp(iface->name, "wl_pointer") == 0) {
    return opcode == 0u;  // set_cursor
  }
  if (std::strcmp(iface->name, "wp_cursor_shape_device_v1") == 0) {
    return opcode == 1u;  // set_shape
  }
  if (std::strcmp(iface->name, "wp_cursor_shape_manager_v1") == 0) {
    return opcode == 1u;  // get_pointer
  }
  if (std::strcmp(iface->name, "wp_pointer_warp_v1") == 0) {
    return opcode == 1u;  // warp_pointer
  }
  if (std::strcmp(iface->name, "zwp_relative_pointer_manager_v1") == 0) {
    return opcode == 1u;  // get_relative_pointer
  }
  if (std::strcmp(iface->name, "zwp_pointer_constraints_v1") == 0) {
    return opcode == 1u || opcode == 2u;  // lock_pointer / confine_pointer
  }
  return false;
}

bool should_suppress_request(wl_proxy* proxy, uint32_t opcode, WlArgument* args,
                             const WlInterface** out_iface) noexcept {
  const WlInterface* iface = safe_get_interface(proxy);
  if (out_iface) {
    *out_iface = iface;
  }
  if (!iface || !iface->name) {
    return false;
  }
  const bool suppressed = dolphin_hud::is_game_input_suppressed();

  if (std::strcmp(iface->name, "wl_pointer") == 0 && opcode == 0u /* set_cursor */) {
    if (args) {
      std::lock_guard<std::mutex> lock(g_state_mutex);
      auto& ps = g_pointers[proxy_key(proxy)];
      ps.cursor_mode = CursorMode::Surface;
      ps.saved_cursor_surface = args[1].o;
      ps.saved_hx = args[2].i;
      ps.saved_hy = args[3].i;
      if (ps.last_surface != nullptr && args[0].u != 0) {
        ps.last_enter_serial = args[0].u;
      }
      if (!suppressed && ps.cursor_hidden_by_us) {
        ps.cursor_hidden_by_us = false;
        update_cursor_hidden_flag_locked();
      }
    }
    if (suppressed) {
      sync_pointer_cursor_state(proxy);
      return true;
    }
    return false;
  }

  if (std::strcmp(iface->name, "wp_cursor_shape_device_v1") == 0 && opcode == 1u /* set_shape */) {
    void* ptr_proxy = nullptr;
    if (args) {
      std::lock_guard<std::mutex> lock(g_state_mutex);
      auto sit = g_shape_device_to_pointer.find(proxy_key(proxy));
      if (sit != g_shape_device_to_pointer.end() && sit->second != nullptr) {
        auto pit = g_pointers.find(proxy_key(sit->second));
        if (pit != g_pointers.end()) {
          ptr_proxy = sit->second;
          pit->second.cursor_mode = CursorMode::Shape;
          pit->second.saved_shape = args[1].u;
          pit->second.cursor_shape_device_proxy = proxy;
          if (pit->second.last_surface != nullptr && args[0].u != 0) {
            pit->second.last_enter_serial = args[0].u;
          }
          if (!suppressed && pit->second.cursor_hidden_by_us) {
            pit->second.cursor_hidden_by_us = false;
            update_cursor_hidden_flag_locked();
          }
        }
      }
    }
    if (suppressed) {
      if (ptr_proxy) sync_pointer_cursor_state(ptr_proxy);
      return true;
    }
    return false;
  }

  if (std::strcmp(iface->name, "wp_pointer_warp_v1") == 0 && opcode == 1u /* warp_pointer */) {
    return suppressed;
  }

  return false;
}

void record_constructed_proxy(const WlInterface* iface, uint32_t opcode, WlArgument* args,
                              wl_proxy* new_proxy) noexcept {
  if (!iface || !iface->name || !args || !new_proxy) return;
  std::lock_guard<std::mutex> lock(g_state_mutex);
  if (std::strcmp(iface->name, "wp_cursor_shape_manager_v1") == 0 &&
      opcode == 1u /* get_pointer */) {
    if (args[1].o != nullptr) {
      g_shape_device_to_pointer[proxy_key(new_proxy)] = args[1].o;
      if (auto pit = g_pointers.find(proxy_key(args[1].o)); pit != g_pointers.end()) {
        pit->second.cursor_shape_device_proxy = new_proxy;
      }
    }
  } else if (std::strcmp(iface->name, "zwp_relative_pointer_manager_v1") == 0 &&
             opcode == 1u /* get_relative_pointer */) {
    if (args[1].o != nullptr) {
      g_rel_to_pointer_hint[proxy_key(new_proxy)] = args[1].o;
    }
  } else if (std::strcmp(iface->name, "zwp_pointer_constraints_v1") == 0 &&
             (opcode == 1u /* lock_pointer */ || opcode == 2u /* confine_pointer */)) {
    ConstraintState& cs = g_constraints[proxy_key(new_proxy)];
    cs.is_lock = (opcode == 1u);
    cs.active = false;
    cs.has_listener = false;
    cs.pointer_proxy = args[2].o;
    update_constrained_flag_locked();
  }
}

bool parse_method_args(wl_proxy* proxy, uint32_t opcode, va_list ap, WlArgument* out_args,
                       const WlInterface** out_iface) noexcept {
  const WlInterface* iface = safe_get_interface(proxy);
  if (out_iface) {
    *out_iface = iface;
  }
  if (!iface || !iface->methods || opcode >= static_cast<uint32_t>(iface->method_count)) {
    return false;
  }
  const char* sig = iface->methods[opcode].signature;
  if (!sig) return false;
  size_t count = 0;
  return dolphin_hud::wl_hook::parse_wl_signature_args(
      sig, ap, out_args, dolphin_hud::wl_hook::kWlClosureMaxArgs, &count);
}

}  // namespace

// Shared raw function pointer defined in game_input_state.cpp (single cache for both
// dolphin_hud::real_dlsym() and the x86-64 naked dlsym fast-path stub).
extern "C" {
extern __attribute__((visibility("hidden"))) void* g_dhud_real_dlsym_raw;

// Zero-TLS, sanitizer-free bootstrap resolver safe to invoke from early LD_PRELOAD init
// (e.g. libclang_rt.asan calling dlsym(RTLD_NEXT, ...) before libdolphin_hud.so's constructor).
__attribute__((visibility("hidden"), used, no_sanitize("address", "thread", "undefined"))) void*
dolphin_hud_bootstrap_real_dlsym() {
  void* fn = __atomic_load_n(&g_dhud_real_dlsym_raw, __ATOMIC_ACQUIRE);
  if (fn) {
    return fn;
  }
  fn = dlvsym(RTLD_NEXT, "dlsym", "GLIBC_2.2.5");
  if (!fn) {
    fn = dlvsym(RTLD_NEXT, "dlsym", "GLIBC_2.34");
  }
  if (fn) {
    __atomic_store_n(&g_dhud_real_dlsym_raw, fn, __ATOMIC_RELEASE);
  }
  return fn;
}

__attribute__((visibility("hidden"), used, no_sanitize("address", "thread", "undefined"))) void*
dolphin_hud_dlsym_slow(void* handle, const char* symbol) {
  if (!symbol) {
    return nullptr;
  }
  void* real_fn = dolphin_hud_bootstrap_real_dlsym();
  if (!real_fn) {
    return nullptr;
  }
  using PFN_dlsym = void* (*)(void*, const char*);
  auto raw_dlsym = reinterpret_cast<PFN_dlsym>(real_fn);
  if (handle == RTLD_NEXT) {
    return raw_dlsym(handle, symbol);
  }
  // Fast zero-TLS byte-by-byte exit for non-Wayland symbols (safe during pre-constructor init).
  if (!dhud_is_wl_sym_raw(symbol)) {
    return raw_dlsym(handle, symbol);
  }
  // For RTLD_DEFAULT (nullptr), search RTLD_NEXT so we never resolve to our own hook and
  // self-poison g_real_*.
  void* real_sym =
      (handle == RTLD_DEFAULT) ? raw_dlsym(RTLD_NEXT, symbol) : raw_dlsym(handle, symbol);
  if (!real_sym) {
    return nullptr;
  }
  void* hook = hook_symbol_for_name(symbol);
  if (real_sym == hook) {
    return real_sym;
  }
  cache_observed_wl_sym(symbol, real_sym);
  seed_companion_wl_syms(handle, raw_dlsym);
  return hook ? hook : real_sym;
}

// Routers for lossless variadic pass-through on x86-64 (Critical #3):
// Return non-null real function pointer to tail-jump straight to with untouched regs/stack,
// or NULL to jump into the C++ parsed handler.
__attribute__((visibility("hidden"), used)) void* dhud_route_marshal_flags(
    wl_proxy* proxy, uint32_t opcode, const WlInterface* iface, uint32_t version, uint32_t flags) {
  (void)iface;
  (void)version;
  const WlInterface* actual_iface = safe_get_interface(proxy);
  if (is_intercepted_request_opcode(actual_iface, opcode)) {
    return nullptr;
  }
  if ((flags & kWlMarshalFlagDestroy) != 0u) {
    cleanup_destroyed_proxy(proxy);
  }
  return resolve_wl_fn<void*>("wl_proxy_marshal_flags", g_real_marshal_flags);
}

__attribute__((visibility("hidden"), used)) void* dhud_route_marshal(wl_proxy* proxy,
                                                                     uint32_t opcode) {
  const WlInterface* actual_iface = safe_get_interface(proxy);
  if (is_intercepted_request_opcode(actual_iface, opcode)) {
    return nullptr;
  }
  return resolve_wl_fn<void*>("wl_proxy_marshal", g_real_marshal);
}

__attribute__((visibility("hidden"), used)) void* dhud_route_marshal_ctor(
    wl_proxy* proxy, uint32_t opcode, const WlInterface* iface) {
  (void)iface;
  const WlInterface* actual_iface = safe_get_interface(proxy);
  if (is_intercepted_request_opcode(actual_iface, opcode)) {
    return nullptr;
  }
  return resolve_wl_fn<void*>("wl_proxy_marshal_constructor", g_real_marshal_ctor);
}

__attribute__((visibility("hidden"), used)) void* dhud_route_marshal_ctor_ver(
    wl_proxy* proxy, uint32_t opcode, const WlInterface* iface, uint32_t version) {
  (void)iface;
  (void)version;
  const WlInterface* actual_iface = safe_get_interface(proxy);
  if (is_intercepted_request_opcode(actual_iface, opcode)) {
    return nullptr;
  }
  return resolve_wl_fn<void*>("wl_proxy_marshal_constructor_versioned", g_real_marshal_ctor_ver);
}

__attribute__((visibility("hidden"), used)) wl_proxy* dhud_marshal_flags_parsed(
    wl_proxy* proxy, uint32_t opcode, const WlInterface* interface, uint32_t version,
    uint32_t flags, ...) {
  WlArgument args[dolphin_hud::wl_hook::kWlClosureMaxArgs]{};
  const WlInterface* iface = nullptr;
  va_list ap;
  va_start(ap, flags);
  const bool parsed = parse_method_args(proxy, opcode, ap, args, &iface);
  va_end(ap);
  if (!parsed) {
    if ((flags & kWlMarshalFlagDestroy) != 0u) {
      cleanup_destroyed_proxy(proxy);
    }
    return nullptr;
  }
  return wl_proxy_marshal_array_flags(proxy, opcode, interface, version, flags, args);
}

__attribute__((visibility("hidden"), used)) void dhud_marshal_parsed(wl_proxy* proxy,
                                                                     uint32_t opcode, ...) {
  WlArgument args[dolphin_hud::wl_hook::kWlClosureMaxArgs]{};
  va_list ap;
  va_start(ap, opcode);
  const bool parsed = parse_method_args(proxy, opcode, ap, args, nullptr);
  va_end(ap);
  if (parsed) {
    wl_proxy_marshal_array(proxy, opcode, args);
  }
}

__attribute__((visibility("hidden"), used)) wl_proxy* dhud_marshal_ctor_parsed(
    wl_proxy* proxy, uint32_t opcode, const WlInterface* interface, ...) {
  WlArgument args[dolphin_hud::wl_hook::kWlClosureMaxArgs]{};
  va_list ap;
  va_start(ap, interface);
  const bool parsed = parse_method_args(proxy, opcode, ap, args, nullptr);
  va_end(ap);
  if (parsed) {
    return wl_proxy_marshal_array_constructor(proxy, opcode, args, interface);
  }
  return nullptr;
}

__attribute__((visibility("hidden"), used)) wl_proxy* dhud_marshal_ctor_ver_parsed(
    wl_proxy* proxy, uint32_t opcode, const WlInterface* interface, uint32_t version, ...) {
  WlArgument args[dolphin_hud::wl_hook::kWlClosureMaxArgs]{};
  va_list ap;
  va_start(ap, version);
  const bool parsed = parse_method_args(proxy, opcode, ap, args, nullptr);
  va_end(ap);
  if (parsed) {
    return wl_proxy_marshal_array_constructor_versioned(proxy, opcode, args, interface, version);
  }
  return nullptr;
}
}  // extern "C"

__attribute__((constructor)) static void dolphin_hud_wayland_hooks_init() {
  dolphin_hud_bootstrap_real_dlsym();
  dolphin_hud::init_real_dlsym();
}

#if defined(__x86_64__)
// Decision 1a + Critical #3:
// - dlsym: preserve exact caller return address on [rsp] for handle == RTLD_NEXT (including
//   pre-constructor bootstrap from libclang_rt.asan / sibling LD_PRELOAD overlays).
// - wl_proxy_marshal*: preserve all SysV argument registers (%rdi..%r9, %rax) and stack varargs
//   untouched when forwarding non-intercepted or unknown opcodes to real libwayland-client.
__asm__(
    ".text\n"
    ".p2align 4\n"
    ".globl dlsym\n"
    ".type dlsym, @function\n"
    "dlsym:\n"
    "  .cfi_startproc\n"
    "  endbr64\n"
    "  cmpq $-1, %rdi\n"
    "  jne .Ldhud_dlsym_slow\n"
    "  movq g_dhud_real_dlsym_raw(%rip), %rax\n"
    "  testq %rax, %rax\n"
    "  jnz .Ldhud_dlsym_tail_jmp\n"
    "  pushq %rdi\n"
    "  .cfi_adjust_cfa_offset 8\n"
    "  pushq %rsi\n"
    "  .cfi_adjust_cfa_offset 8\n"
    "  subq $8, %rsp\n"
    "  .cfi_adjust_cfa_offset 8\n"
    "  call dolphin_hud_bootstrap_real_dlsym\n"
    "  addq $8, %rsp\n"
    "  .cfi_adjust_cfa_offset -8\n"
    "  popq %rsi\n"
    "  .cfi_adjust_cfa_offset -8\n"
    "  popq %rdi\n"
    "  .cfi_adjust_cfa_offset -8\n"
    "  testq %rax, %rax\n"
    "  jz .Ldhud_dlsym_ret_null\n"
    ".Ldhud_dlsym_tail_jmp:\n"
    "  jmpq *%rax\n"
    ".Ldhud_dlsym_ret_null:\n"
    "  ret\n"
    ".Ldhud_dlsym_slow:\n"
    "  jmp dolphin_hud_dlsym_slow\n"
    "  .cfi_endproc\n"
    ".size dlsym, .-dlsym\n"
    "\n"
    ".p2align 4\n"
    ".globl wl_proxy_marshal_flags\n"
    ".type wl_proxy_marshal_flags, @function\n"
    "wl_proxy_marshal_flags:\n"
    "  .cfi_startproc\n"
    "  endbr64\n"
    "  pushq %rax\n"
    "  .cfi_adjust_cfa_offset 8\n"
    "  pushq %rdi\n"
    "  .cfi_adjust_cfa_offset 8\n"
    "  pushq %rsi\n"
    "  .cfi_adjust_cfa_offset 8\n"
    "  pushq %rdx\n"
    "  .cfi_adjust_cfa_offset 8\n"
    "  pushq %rcx\n"
    "  .cfi_adjust_cfa_offset 8\n"
    "  pushq %r8\n"
    "  .cfi_adjust_cfa_offset 8\n"
    "  pushq %r9\n"
    "  .cfi_adjust_cfa_offset 8\n"
    "  call dhud_route_marshal_flags\n"
    "  movq %rax, %r11\n"
    "  popq %r9\n"
    "  .cfi_adjust_cfa_offset -8\n"
    "  popq %r8\n"
    "  .cfi_adjust_cfa_offset -8\n"
    "  popq %rcx\n"
    "  .cfi_adjust_cfa_offset -8\n"
    "  popq %rdx\n"
    "  .cfi_adjust_cfa_offset -8\n"
    "  popq %rsi\n"
    "  .cfi_adjust_cfa_offset -8\n"
    "  popq %rdi\n"
    "  .cfi_adjust_cfa_offset -8\n"
    "  popq %rax\n"
    "  .cfi_adjust_cfa_offset -8\n"
    "  testq %r11, %r11\n"
    "  jz dhud_marshal_flags_parsed\n"
    "  jmpq *%r11\n"
    "  .cfi_endproc\n"
    ".size wl_proxy_marshal_flags, .-wl_proxy_marshal_flags\n"
    "\n"
    ".p2align 4\n"
    ".globl wl_proxy_marshal\n"
    ".type wl_proxy_marshal, @function\n"
    "wl_proxy_marshal:\n"
    "  .cfi_startproc\n"
    "  endbr64\n"
    "  pushq %rax\n"
    "  .cfi_adjust_cfa_offset 8\n"
    "  pushq %rdi\n"
    "  .cfi_adjust_cfa_offset 8\n"
    "  pushq %rsi\n"
    "  .cfi_adjust_cfa_offset 8\n"
    "  pushq %rdx\n"
    "  .cfi_adjust_cfa_offset 8\n"
    "  pushq %rcx\n"
    "  .cfi_adjust_cfa_offset 8\n"
    "  pushq %r8\n"
    "  .cfi_adjust_cfa_offset 8\n"
    "  pushq %r9\n"
    "  .cfi_adjust_cfa_offset 8\n"
    "  call dhud_route_marshal\n"
    "  movq %rax, %r11\n"
    "  popq %r9\n"
    "  .cfi_adjust_cfa_offset -8\n"
    "  popq %r8\n"
    "  .cfi_adjust_cfa_offset -8\n"
    "  popq %rcx\n"
    "  .cfi_adjust_cfa_offset -8\n"
    "  popq %rdx\n"
    "  .cfi_adjust_cfa_offset -8\n"
    "  popq %rsi\n"
    "  .cfi_adjust_cfa_offset -8\n"
    "  popq %rdi\n"
    "  .cfi_adjust_cfa_offset -8\n"
    "  popq %rax\n"
    "  .cfi_adjust_cfa_offset -8\n"
    "  testq %r11, %r11\n"
    "  jz dhud_marshal_parsed\n"
    "  jmpq *%r11\n"
    "  .cfi_endproc\n"
    ".size wl_proxy_marshal, .-wl_proxy_marshal\n"
    "\n"
    ".p2align 4\n"
    ".globl wl_proxy_marshal_constructor\n"
    ".type wl_proxy_marshal_constructor, @function\n"
    "wl_proxy_marshal_constructor:\n"
    "  .cfi_startproc\n"
    "  endbr64\n"
    "  pushq %rax\n"
    "  .cfi_adjust_cfa_offset 8\n"
    "  pushq %rdi\n"
    "  .cfi_adjust_cfa_offset 8\n"
    "  pushq %rsi\n"
    "  .cfi_adjust_cfa_offset 8\n"
    "  pushq %rdx\n"
    "  .cfi_adjust_cfa_offset 8\n"
    "  pushq %rcx\n"
    "  .cfi_adjust_cfa_offset 8\n"
    "  pushq %r8\n"
    "  .cfi_adjust_cfa_offset 8\n"
    "  pushq %r9\n"
    "  .cfi_adjust_cfa_offset 8\n"
    "  call dhud_route_marshal_ctor\n"
    "  movq %rax, %r11\n"
    "  popq %r9\n"
    "  .cfi_adjust_cfa_offset -8\n"
    "  popq %r8\n"
    "  .cfi_adjust_cfa_offset -8\n"
    "  popq %rcx\n"
    "  .cfi_adjust_cfa_offset -8\n"
    "  popq %rdx\n"
    "  .cfi_adjust_cfa_offset -8\n"
    "  popq %rsi\n"
    "  .cfi_adjust_cfa_offset -8\n"
    "  popq %rdi\n"
    "  .cfi_adjust_cfa_offset -8\n"
    "  popq %rax\n"
    "  .cfi_adjust_cfa_offset -8\n"
    "  testq %r11, %r11\n"
    "  jz dhud_marshal_ctor_parsed\n"
    "  jmpq *%r11\n"
    "  .cfi_endproc\n"
    ".size wl_proxy_marshal_constructor, .-wl_proxy_marshal_constructor\n"
    "\n"
    ".p2align 4\n"
    ".globl wl_proxy_marshal_constructor_versioned\n"
    ".type wl_proxy_marshal_constructor_versioned, @function\n"
    "wl_proxy_marshal_constructor_versioned:\n"
    "  .cfi_startproc\n"
    "  endbr64\n"
    "  pushq %rax\n"
    "  .cfi_adjust_cfa_offset 8\n"
    "  pushq %rdi\n"
    "  .cfi_adjust_cfa_offset 8\n"
    "  pushq %rsi\n"
    "  .cfi_adjust_cfa_offset 8\n"
    "  pushq %rdx\n"
    "  .cfi_adjust_cfa_offset 8\n"
    "  pushq %rcx\n"
    "  .cfi_adjust_cfa_offset 8\n"
    "  pushq %r8\n"
    "  .cfi_adjust_cfa_offset 8\n"
    "  pushq %r9\n"
    "  .cfi_adjust_cfa_offset 8\n"
    "  call dhud_route_marshal_ctor_ver\n"
    "  movq %rax, %r11\n"
    "  popq %r9\n"
    "  .cfi_adjust_cfa_offset -8\n"
    "  popq %r8\n"
    "  .cfi_adjust_cfa_offset -8\n"
    "  popq %rcx\n"
    "  .cfi_adjust_cfa_offset -8\n"
    "  popq %rdx\n"
    "  .cfi_adjust_cfa_offset -8\n"
    "  popq %rsi\n"
    "  .cfi_adjust_cfa_offset -8\n"
    "  popq %rdi\n"
    "  .cfi_adjust_cfa_offset -8\n"
    "  popq %rax\n"
    "  .cfi_adjust_cfa_offset -8\n"
    "  testq %r11, %r11\n"
    "  jz dhud_marshal_ctor_ver_parsed\n"
    "  jmpq *%r11\n"
    "  .cfi_endproc\n"
    ".size wl_proxy_marshal_constructor_versioned, .-wl_proxy_marshal_constructor_versioned\n");
#else
extern "C" {
__attribute__((visibility("default"))) void* dlsym(void* handle, const char* symbol) {
  return dolphin_hud_dlsym_slow(handle, symbol);
}

__attribute__((visibility("default"))) wl_proxy* wl_proxy_marshal_flags(
    wl_proxy* proxy, uint32_t opcode, const WlInterface* interface, uint32_t version,
    uint32_t flags, ...) {
  WlArgument args[dolphin_hud::wl_hook::kWlClosureMaxArgs]{};
  va_list ap;
  va_start(ap, flags);
  const bool parsed = parse_method_args(proxy, opcode, ap, args, nullptr);
  va_end(ap);
  if (parsed) {
    return wl_proxy_marshal_array_flags(proxy, opcode, interface, version, flags, args);
  }
  if ((flags & kWlMarshalFlagDestroy) != 0u) {
    cleanup_destroyed_proxy(proxy);
  }
  return nullptr;
}

__attribute__((visibility("default"))) void wl_proxy_marshal(wl_proxy* proxy, uint32_t opcode,
                                                             ...) {
  WlArgument args[dolphin_hud::wl_hook::kWlClosureMaxArgs]{};
  va_list ap;
  va_start(ap, opcode);
  const bool parsed = parse_method_args(proxy, opcode, ap, args, nullptr);
  va_end(ap);
  if (parsed) wl_proxy_marshal_array(proxy, opcode, args);
}

__attribute__((visibility("default"))) wl_proxy* wl_proxy_marshal_constructor(
    wl_proxy* proxy, uint32_t opcode, const WlInterface* interface, ...) {
  WlArgument args[dolphin_hud::wl_hook::kWlClosureMaxArgs]{};
  va_list ap;
  va_start(ap, interface);
  const bool parsed = parse_method_args(proxy, opcode, ap, args, nullptr);
  va_end(ap);
  if (parsed) return wl_proxy_marshal_array_constructor(proxy, opcode, args, interface);
  return nullptr;
}

__attribute__((visibility("default"))) wl_proxy* wl_proxy_marshal_constructor_versioned(
    wl_proxy* proxy, uint32_t opcode, const WlInterface* interface, uint32_t version, ...) {
  WlArgument args[dolphin_hud::wl_hook::kWlClosureMaxArgs]{};
  va_list ap;
  va_start(ap, version);
  const bool parsed = parse_method_args(proxy, opcode, ap, args, nullptr);
  va_end(ap);
  if (parsed) {
    return wl_proxy_marshal_array_constructor_versioned(proxy, opcode, args, interface, version);
  }
  return nullptr;
}
}  // extern "C"
#endif

extern "C" {

__attribute__((visibility("default"))) int wl_proxy_add_listener(wl_proxy* proxy,
                                                                 void (**implementation)(void),
                                                                 void* data) {
  auto real_fn = resolve_wl_fn<PFN_add_listener>("wl_proxy_add_listener", g_real_add_listener);
  if (!real_fn) return -1;
  if (!proxy || !implementation) {
    return real_fn(proxy, implementation, data);
  }

  const WlInterface* iface = safe_get_interface(proxy);
  if (!iface || !iface->name) {
    return real_fn(proxy, implementation, data);
  }
  const uint32_t ver = std::max(1u, safe_get_version(proxy));

  // Important #7: pre-insert tracking entry BEFORE calling real_fn so concurrent dispatch on
  // another thread never drops initial enter/keymap/key/locked events; roll back only if rc != 0
  // and this call inserted the entry.
  if (std::strcmp(iface->name, "wl_pointer") == 0) {
    const size_t slots = dolphin_hud::wl_hook::wl_pointer_slot_count(ver, iface->event_count);
    bool inserted = false;
    {
      std::lock_guard<std::mutex> lock(g_state_mutex);
      auto [it, is_new] = g_pointers.try_emplace(proxy_key(proxy));
      PointerState& ps = it->second;
      if (ps.slot_count == 0) {
        inserted = is_new;
        ps.orig_listener.fill(nullptr);
        for (size_t i = 0; i < slots && i < ps.orig_listener.size(); ++i) {
          ps.orig_listener[i] = implementation[i];
        }
        ps.slot_count = slots;
        ps.orig_data = data;
        ps.version = ver;
      }
    }
    const int rc =
        real_fn(proxy, reinterpret_cast<void (**)(void)>(&g_wrapped_pointer_listener), proxy);
    if (rc == 0) {
      dolphin_hud::set_wayland_hook_active(true);
    } else if (inserted) {
      std::lock_guard<std::mutex> lock(g_state_mutex);
      g_pointers.erase(proxy_key(proxy));
    }
    return rc;
  }

  if (std::strcmp(iface->name, "wl_keyboard") == 0) {
    const size_t slots = dolphin_hud::wl_hook::wl_keyboard_slot_count(ver, iface->event_count);
    bool inserted = false;
    {
      std::lock_guard<std::mutex> lock(g_state_mutex);
      auto [it, is_new] = g_keyboards.try_emplace(proxy_key(proxy));
      KeyboardState& ks = it->second;
      if (ks.slot_count == 0) {
        inserted = is_new;
        ks.orig_listener.fill(nullptr);
        for (size_t i = 0; i < slots && i < ks.orig_listener.size(); ++i) {
          ks.orig_listener[i] = implementation[i];
        }
        ks.slot_count = slots;
        ks.orig_data = data;
        ks.version = ver;
      }
    }
    const int rc =
        real_fn(proxy, reinterpret_cast<void (**)(void)>(&g_wrapped_keyboard_listener), proxy);
    if (rc == 0) {
      dolphin_hud::set_wayland_hook_active(true);
    } else if (inserted) {
      std::lock_guard<std::mutex> lock(g_state_mutex);
      g_keyboards.erase(proxy_key(proxy));
    }
    return rc;
  }

  if (std::strcmp(iface->name, "zwp_relative_pointer_v1") == 0) {
    bool inserted = false;
    {
      std::lock_guard<std::mutex> lock(g_state_mutex);
      auto [it, is_new] = g_rel_pointers.try_emplace(proxy_key(proxy));
      if (is_new) {
        inserted = true;
        it->second.orig_listener[0] = (iface->event_count > 0) ? implementation[0] : nullptr;
        it->second.orig_data = data;
        auto hint_it = g_rel_to_pointer_hint.find(proxy_key(proxy));
        it->second.pointer_proxy =
            (hint_it != g_rel_to_pointer_hint.end()) ? hint_it->second : nullptr;
      }
    }
    const int rc =
        real_fn(proxy, reinterpret_cast<void (**)(void)>(&g_wrapped_rel_pointer_listener), proxy);
    if (rc != 0 && inserted) {
      std::lock_guard<std::mutex> lock(g_state_mutex);
      g_rel_pointers.erase(proxy_key(proxy));
    }
    return rc;
  }

  if (std::strcmp(iface->name, "zwp_locked_pointer_v1") == 0) {
    bool inserted = false;
    {
      std::lock_guard<std::mutex> lock(g_state_mutex);
      auto [it, is_new] = g_constraints.try_emplace(proxy_key(proxy));
      ConstraintState& cs = it->second;
      if (!cs.has_listener) {
        inserted = is_new;
        cs.is_lock = true;
        cs.has_listener = true;
        cs.orig_listener[0] = (iface->event_count > 0) ? implementation[0] : nullptr;
        cs.orig_listener[1] = (iface->event_count > 1) ? implementation[1] : nullptr;
        cs.orig_data = data;
        update_constrained_flag_locked();
      }
    }
    const int rc =
        real_fn(proxy, reinterpret_cast<void (**)(void)>(&g_wrapped_locked_listener), proxy);
    if (rc != 0 && inserted) {
      std::lock_guard<std::mutex> lock(g_state_mutex);
      g_constraints.erase(proxy_key(proxy));
      update_constrained_flag_locked();
    }
    return rc;
  }

  if (std::strcmp(iface->name, "zwp_confined_pointer_v1") == 0) {
    bool inserted = false;
    {
      std::lock_guard<std::mutex> lock(g_state_mutex);
      auto [it, is_new] = g_constraints.try_emplace(proxy_key(proxy));
      ConstraintState& cs = it->second;
      if (!cs.has_listener) {
        inserted = is_new;
        cs.is_lock = false;
        cs.has_listener = true;
        cs.orig_listener[0] = (iface->event_count > 0) ? implementation[0] : nullptr;
        cs.orig_listener[1] = (iface->event_count > 1) ? implementation[1] : nullptr;
        cs.orig_data = data;
        update_constrained_flag_locked();
      }
    }
    const int rc =
        real_fn(proxy, reinterpret_cast<void (**)(void)>(&g_wrapped_confined_listener), proxy);
    if (rc != 0 && inserted) {
      std::lock_guard<std::mutex> lock(g_state_mutex);
      g_constraints.erase(proxy_key(proxy));
      update_constrained_flag_locked();
    }
    return rc;
  }

  return real_fn(proxy, implementation, data);
}

__attribute__((visibility("default"))) wl_proxy* wl_proxy_marshal_array_flags(
    wl_proxy* proxy, uint32_t opcode, const WlInterface* interface, uint32_t version,
    uint32_t flags, WlArgument* args) {
  auto real_fn = resolve_wl_fn<PFN_marshal_array_flags>("wl_proxy_marshal_array_flags",
                                                        g_real_marshal_array_flags);
  if (!real_fn) return nullptr;

  const WlInterface* iface = nullptr;
  const bool blocked = should_suppress_request(proxy, opcode, args, &iface);
  if (blocked) {
    if ((flags & kWlMarshalFlagDestroy) != 0u) {
      cleanup_destroyed_proxy(proxy);
    }
    return nullptr;
  }

  wl_proxy* res = nullptr;
  if ((flags & kWlMarshalFlagDestroy) != 0u) {
    std::lock_guard<std::mutex> rpc_lock(g_cursor_rpc_mutex);
    res = real_fn(proxy, opcode, interface, version, flags, args);
    if (res) {
      record_constructed_proxy(iface, opcode, args, res);
    }
    cleanup_destroyed_proxy(proxy);
    return res;
  }
  res = real_fn(proxy, opcode, interface, version, flags, args);
  if (res) {
    record_constructed_proxy(iface, opcode, args, res);
  }
  return res;
}

__attribute__((visibility("default"))) void wl_proxy_marshal_array(wl_proxy* proxy, uint32_t opcode,
                                                                   WlArgument* args) {
  auto real_fn = resolve_wl_fn<PFN_marshal_array>("wl_proxy_marshal_array", g_real_marshal_array);
  if (!real_fn) return;
  if (should_suppress_request(proxy, opcode, args, nullptr)) {
    return;
  }
  real_fn(proxy, opcode, args);
}

__attribute__((visibility("default"))) wl_proxy* wl_proxy_marshal_array_constructor(
    wl_proxy* proxy, uint32_t opcode, WlArgument* args, const WlInterface* interface) {
  auto real_fn = resolve_wl_fn<PFN_marshal_array_ctor>("wl_proxy_marshal_array_constructor",
                                                       g_real_marshal_array_ctor);
  if (!real_fn) return nullptr;
  const WlInterface* iface = safe_get_interface(proxy);
  wl_proxy* res = real_fn(proxy, opcode, args, interface);
  if (res) {
    record_constructed_proxy(iface, opcode, args, res);
  }
  return res;
}

__attribute__((visibility("default"))) wl_proxy* wl_proxy_marshal_array_constructor_versioned(
    wl_proxy* proxy, uint32_t opcode, WlArgument* args, const WlInterface* interface,
    uint32_t version) {
  auto real_fn = resolve_wl_fn<PFN_marshal_array_ctor_ver>(
      "wl_proxy_marshal_array_constructor_versioned", g_real_marshal_array_ctor_ver);
  if (!real_fn) return nullptr;
  const WlInterface* iface = safe_get_interface(proxy);
  wl_proxy* res = real_fn(proxy, opcode, args, interface, version);
  if (res) {
    record_constructed_proxy(iface, opcode, args, res);
  }
  return res;
}

__attribute__((visibility("default"))) void wl_proxy_destroy(wl_proxy* proxy) {
  auto real_fn = resolve_wl_fn<PFN_destroy>("wl_proxy_destroy", g_real_destroy);
  std::lock_guard<std::mutex> rpc_lock(g_cursor_rpc_mutex);
  cleanup_destroyed_proxy(proxy);
  if (real_fn) {
    real_fn(proxy);
  }
}

}  // extern "C"
