#pragma once

#include <cstddef>
#include <cstdint>

namespace dolphin_hud {

enum class WaylandHookEventType : uint8_t {
  Key = 0,
  PointerMotion = 1,
  RelativeMotion = 2,
  PointerButton = 3,
  PointerAxis = 4,
  PointerEnter = 5,
  PointerLeave = 6,
  PointerLockedChanged = 7,
  PointerConfinedChanged = 8,
  KeyboardLeave = 9,
  KeyboardModifiers = 10,
};

struct WaylandHookEvent {
  WaylandHookEventType type = WaylandHookEventType::Key;
  uint32_t code = 0;
  uint32_t state = 0;
  float x = 0.0f;
  float y = 0.0f;
};

// Shared in-process + cross-process (/dev/shm) suppression flag used by both X11 and Wayland hooks.
void set_game_input_suppressed(bool suppressed) noexcept;
bool is_game_input_suppressed() noexcept;

// Internal dlsym bypass so dolphin-hud resolves symbols without looping through its LD_PRELOAD
// hook.
void init_real_dlsym() noexcept;
void* real_dlsym(void* handle, const char* symbol) noexcept;

// Wayland LD_PRELOAD hook coordination flags (hidden visibility).
void set_wayland_hook_active(bool active) noexcept;
bool is_wayland_hook_active() noexcept;

void set_wayland_pointer_constrained(bool constrained) noexcept;
bool is_wayland_pointer_constrained() noexcept;

void set_wayland_cursor_hidden_by_hook(bool hidden) noexcept;
bool is_wayland_cursor_hidden_by_hook() noexcept;

// Bounded fixed-capacity ring buffer (256 slots, drop-oldest on overflow, zero heap allocation).
bool push_wayland_hook_event(const WaylandHookEvent& ev) noexcept;
size_t drain_wayland_hook_events(WaylandHookEvent* out, size_t max_count) noexcept;
void clear_wayland_hook_events() noexcept;

}  // namespace dolphin_hud
