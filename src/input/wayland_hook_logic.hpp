#pragma once

#include <bitset>
#include <cstdarg>
#include <cstddef>
#include <cstdint>
#include <cstring>

namespace dolphin_hud::wl_hook {

inline constexpr size_t kWlClosureMaxArgs = 20;

// Layout-identical to Wayland's union wl_argument (avoids DT_NEEDED / header dependency).
union WlArgument {
  int32_t i;
  uint32_t u;
  int32_t f;
  const char* s;
  void* o;
  uint32_t n;
  void* a;
  int32_t h;
};

inline bool parse_wl_signature_args(const char* signature, va_list ap, WlArgument* out_args,
                                    size_t max_args, size_t* out_count) noexcept {
  if (!signature || !out_args) {
    return false;
  }
  size_t count = 0;
  for (const char* p = signature; *p != '\0'; ++p) {
    const char ch = *p;
    if ((ch >= '0' && ch <= '9') || ch == '?') {
      continue;
    }
    if (count >= max_args || count >= kWlClosureMaxArgs) {
      return false;
    }
    WlArgument arg{};
    switch (ch) {
      case 'i':
        arg.i = va_arg(ap, int32_t);
        break;
      case 'u':
        arg.u = va_arg(ap, uint32_t);
        break;
      case 'f':
        arg.f = va_arg(ap, int32_t);
        break;
      case 's':
        arg.s = va_arg(ap, const char*);
        break;
      case 'o':
        arg.o = va_arg(ap, void*);
        break;
      case 'n': {
        // On LP64 x86-64, reading uintptr_t safely consumes both NULL pointers
        // (wl_proxy_marshal_flags) and uint32_t new_id values without desynchronizing subsequent
        // varargs.
        const uintptr_t raw = va_arg(ap, uintptr_t);
        arg.n = static_cast<uint32_t>(raw);
        break;
      }
      case 'a':
        arg.a = va_arg(ap, void*);
        break;
      case 'h':
        arg.h = va_arg(ap, int32_t);
        break;
      default:
        return false;
    }
    out_args[count++] = arg;
  }
  if (out_count) {
    *out_count = count;
  }
  return true;
}

inline size_t wl_pointer_slot_count(uint32_t version, int iface_event_count) noexcept {
  if (iface_event_count <= 0) {
    return 0;
  }
  size_t ver_slots = 5;
  if (version >= 11) {
    ver_slots = 12;
  } else if (version >= 9) {
    ver_slots = 11;
  } else if (version >= 8) {
    ver_slots = 10;
  } else if (version >= 5) {
    ver_slots = 9;
  }
  const size_t iface_slots = static_cast<size_t>(iface_event_count);
  return (ver_slots < iface_slots) ? ver_slots : iface_slots;
}

inline size_t wl_keyboard_slot_count(uint32_t version, int iface_event_count) noexcept {
  if (iface_event_count <= 0) {
    return 0;
  }
  const size_t ver_slots = (version >= 4) ? 6u : 5u;
  const size_t iface_slots = static_cast<size_t>(iface_event_count);
  return (ver_slots < iface_slots) ? ver_slots : iface_slots;
}

inline bool is_wayland_intercepted_symbol(const char* symbol) noexcept {
  if (!symbol || std::strncmp(symbol, "wl_proxy_", 9) != 0) {
    return false;
  }
  const char* suffix = symbol + 9;
  return std::strcmp(suffix, "add_listener") == 0 || std::strcmp(suffix, "marshal_flags") == 0 ||
         std::strcmp(suffix, "marshal_array_flags") == 0 || std::strcmp(suffix, "marshal") == 0 ||
         std::strcmp(suffix, "marshal_array") == 0 ||
         std::strcmp(suffix, "marshal_constructor") == 0 ||
         std::strcmp(suffix, "marshal_constructor_versioned") == 0 ||
         std::strcmp(suffix, "marshal_array_constructor") == 0 ||
         std::strcmp(suffix, "marshal_array_constructor_versioned") == 0 ||
         std::strcmp(suffix, "destroy") == 0;
}

// Tracks keys and mouse buttons pressed while unsuppressed so releasing them after the HUD menu
// opens still reaches the game, while new presses/repeats and their matching releases are dropped.
struct SuppressStateTracker {
  std::bitset<512> game_keys_down{};
  uint32_t game_buttons_mask = 0;

  bool should_forward_key(uint32_t key, uint32_t state, bool suppressed) noexcept {
    if (state == 1u) {
      if (suppressed) {
        return false;
      }
      if (key < game_keys_down.size()) {
        game_keys_down.set(key, true);
      }
      return true;
    }
    if (state == 2u) {
      return !suppressed;
    }
    if (state == 0u) {
      if (!suppressed) {
        if (key < game_keys_down.size()) {
          game_keys_down.set(key, false);
        }
        return true;
      }
      if (key < game_keys_down.size() && game_keys_down.test(key)) {
        game_keys_down.set(key, false);
        return true;
      }
      return false;
    }
    return !suppressed;
  }

  bool should_forward_button(uint32_t button, uint32_t state, bool suppressed) noexcept {
    constexpr uint32_t kBtnBase = 0x110u;  // BTN_MISC / BTN_LEFT
    const bool trackable = (button >= kBtnBase && button < kBtnBase + 16u);
    const uint32_t bit = trackable ? (1u << (button - kBtnBase)) : 0u;
    if (state == 1u) {
      if (suppressed) {
        return false;
      }
      if (trackable) {
        game_buttons_mask |= bit;
      }
      return true;
    }
    if (state == 0u) {
      if (!suppressed) {
        if (trackable) {
          game_buttons_mask &= ~bit;
        }
        return true;
      }
      if (trackable && (game_buttons_mask & bit) != 0u) {
        game_buttons_mask &= ~bit;
        return true;
      }
      return false;
    }
    return !suppressed;
  }

  void reset() noexcept {
    game_keys_down.reset();
    game_buttons_mask = 0;
  }
};

struct WheelDedup {
  uint32_t last_time_ms = 0;
  int last_axis = -1;
  int last_dir = 0;
  bool has_prev = false;

  bool should_emit(uint32_t time_ms, int axis, int dir) noexcept {
    if (dir == 0) {
      return false;
    }
    if (has_prev && time_ms != 0 && time_ms == last_time_ms && axis == last_axis &&
        dir == last_dir) {
      return false;
    }
    last_time_ms = time_ms;
    last_axis = axis;
    last_dir = dir;
    has_prev = true;
    return true;
  }
};

}  // namespace dolphin_hud::wl_hook
