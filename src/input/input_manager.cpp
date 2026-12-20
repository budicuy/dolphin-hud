#include "input_manager.hpp"
#include "game_input_state.hpp"
#include "gui_menu.hpp"
#include "x11_input_hooks.hpp"

#include "imgui.h"

#include <linux/input.h>

#include <algorithm>
#include <atomic>
#include <cfloat>
#include <cstdio>
#include <cstdlib>
#include <cstring>

namespace dolphin_hud {

namespace {

std::atomic<int> g_x11_pending_wheel_y{0};

void release_imgui_inputs(ImGuiIO& io) {
  io.MouseDrawCursor = false;
  io.AddMouseButtonEvent(0, false);
  io.AddMouseButtonEvent(1, false);
  io.AddMouseButtonEvent(2, false);
  io.AddMousePosEvent(-FLT_MAX, -FLT_MAX);
  io.ClearInputKeys();
  io.ConfigFlags =
      static_cast<ImGuiConfigFlags>(static_cast<uint32_t>(io.ConfigFlags) &
                                    ~static_cast<uint32_t>(ImGuiConfigFlags_NavEnableKeyboard));
}

ImGuiKey evdev_to_imgui_key(uint32_t code) noexcept {
  switch (code) {
    case KEY_TAB:
      return ImGuiKey_Tab;
    case KEY_LEFT:
      return ImGuiKey_LeftArrow;
    case KEY_RIGHT:
      return ImGuiKey_RightArrow;
    case KEY_UP:
      return ImGuiKey_UpArrow;
    case KEY_DOWN:
      return ImGuiKey_DownArrow;
    case KEY_PAGEUP:
      return ImGuiKey_PageUp;
    case KEY_PAGEDOWN:
      return ImGuiKey_PageDown;
    case KEY_HOME:
      return ImGuiKey_Home;
    case KEY_END:
      return ImGuiKey_End;
    case KEY_INSERT:
      return ImGuiKey_Insert;
    case KEY_DELETE:
      return ImGuiKey_Delete;
    case KEY_BACKSPACE:
      return ImGuiKey_Backspace;
    case KEY_SPACE:
      return ImGuiKey_Space;
    case KEY_ENTER:
      return ImGuiKey_Enter;
    case KEY_KPENTER:
      return ImGuiKey_KeypadEnter;
    case KEY_ESC:
      return ImGuiKey_Escape;
    case KEY_LEFTCTRL:
      return ImGuiKey_LeftCtrl;
    case KEY_RIGHTCTRL:
      return ImGuiKey_RightCtrl;
    case KEY_LEFTSHIFT:
      return ImGuiKey_LeftShift;
    case KEY_RIGHTSHIFT:
      return ImGuiKey_RightShift;
    case KEY_LEFTALT:
      return ImGuiKey_LeftAlt;
    case KEY_RIGHTALT:
      return ImGuiKey_RightAlt;
    case KEY_LEFTMETA:
      return ImGuiKey_LeftSuper;
    case KEY_RIGHTMETA:
      return ImGuiKey_RightSuper;
    case KEY_0:
      return ImGuiKey_0;
    case KEY_1:
      return ImGuiKey_1;
    case KEY_2:
      return ImGuiKey_2;
    case KEY_3:
      return ImGuiKey_3;
    case KEY_4:
      return ImGuiKey_4;
    case KEY_5:
      return ImGuiKey_5;
    case KEY_6:
      return ImGuiKey_6;
    case KEY_7:
      return ImGuiKey_7;
    case KEY_8:
      return ImGuiKey_8;
    case KEY_9:
      return ImGuiKey_9;
    case KEY_KP0:
      return ImGuiKey_Keypad0;
    case KEY_KP1:
      return ImGuiKey_Keypad1;
    case KEY_KP2:
      return ImGuiKey_Keypad2;
    case KEY_KP3:
      return ImGuiKey_Keypad3;
    case KEY_KP4:
      return ImGuiKey_Keypad4;
    case KEY_KP5:
      return ImGuiKey_Keypad5;
    case KEY_KP6:
      return ImGuiKey_Keypad6;
    case KEY_KP7:
      return ImGuiKey_Keypad7;
    case KEY_KP8:
      return ImGuiKey_Keypad8;
    case KEY_KP9:
      return ImGuiKey_Keypad9;
    case KEY_A:
      return ImGuiKey_A;
    case KEY_B:
      return ImGuiKey_B;
    case KEY_C:
      return ImGuiKey_C;
    case KEY_D:
      return ImGuiKey_D;
    case KEY_E:
      return ImGuiKey_E;
    case KEY_F:
      return ImGuiKey_F;
    case KEY_G:
      return ImGuiKey_G;
    case KEY_H:
      return ImGuiKey_H;
    case KEY_I:
      return ImGuiKey_I;
    case KEY_J:
      return ImGuiKey_J;
    case KEY_K:
      return ImGuiKey_K;
    case KEY_L:
      return ImGuiKey_L;
    case KEY_M:
      return ImGuiKey_M;
    case KEY_N:
      return ImGuiKey_N;
    case KEY_O:
      return ImGuiKey_O;
    case KEY_P:
      return ImGuiKey_P;
    case KEY_Q:
      return ImGuiKey_Q;
    case KEY_R:
      return ImGuiKey_R;
    case KEY_S:
      return ImGuiKey_S;
    case KEY_T:
      return ImGuiKey_T;
    case KEY_U:
      return ImGuiKey_U;
    case KEY_V:
      return ImGuiKey_V;
    case KEY_W:
      return ImGuiKey_W;
    case KEY_X:
      return ImGuiKey_X;
    case KEY_Y:
      return ImGuiKey_Y;
    case KEY_Z:
      return ImGuiKey_Z;
    case KEY_MINUS:
      return ImGuiKey_Minus;
    case KEY_EQUAL:
      return ImGuiKey_Equal;
    case KEY_COMMA:
      return ImGuiKey_Comma;
    case KEY_DOT:
      return ImGuiKey_Period;
    case KEY_SLASH:
      return ImGuiKey_Slash;
    case KEY_SEMICOLON:
      return ImGuiKey_Semicolon;
    default:
      return ImGuiKey_None;
  }
}

char evdev_to_ascii(uint32_t code, bool shift) noexcept {
  switch (code) {
    case KEY_1:
      return shift ? '!' : '1';
    case KEY_2:
      return shift ? '@' : '2';
    case KEY_3:
      return shift ? '#' : '3';
    case KEY_4:
      return shift ? '$' : '4';
    case KEY_5:
      return shift ? '%' : '5';
    case KEY_6:
      return shift ? '^' : '6';
    case KEY_7:
      return shift ? '&' : '7';
    case KEY_8:
      return shift ? '*' : '8';
    case KEY_9:
      return shift ? '(' : '9';
    case KEY_0:
      return shift ? ')' : '0';
    case KEY_MINUS:
      return shift ? '_' : '-';
    case KEY_EQUAL:
      return shift ? '+' : '=';
    case KEY_Q:
      return shift ? 'Q' : 'q';
    case KEY_W:
      return shift ? 'W' : 'w';
    case KEY_E:
      return shift ? 'E' : 'e';
    case KEY_R:
      return shift ? 'R' : 'r';
    case KEY_T:
      return shift ? 'T' : 't';
    case KEY_Y:
      return shift ? 'Y' : 'y';
    case KEY_U:
      return shift ? 'U' : 'u';
    case KEY_I:
      return shift ? 'I' : 'i';
    case KEY_O:
      return shift ? 'O' : 'o';
    case KEY_P:
      return shift ? 'P' : 'p';
    case KEY_A:
      return shift ? 'A' : 'a';
    case KEY_S:
      return shift ? 'S' : 's';
    case KEY_D:
      return shift ? 'D' : 'd';
    case KEY_F:
      return shift ? 'F' : 'f';
    case KEY_G:
      return shift ? 'G' : 'g';
    case KEY_H:
      return shift ? 'H' : 'h';
    case KEY_J:
      return shift ? 'J' : 'j';
    case KEY_K:
      return shift ? 'K' : 'k';
    case KEY_L:
      return shift ? 'L' : 'l';
    case KEY_SEMICOLON:
      return shift ? ':' : ';';
    case KEY_Z:
      return shift ? 'Z' : 'z';
    case KEY_X:
      return shift ? 'X' : 'x';
    case KEY_C:
      return shift ? 'C' : 'c';
    case KEY_V:
      return shift ? 'V' : 'v';
    case KEY_B:
      return shift ? 'B' : 'b';
    case KEY_N:
      return shift ? 'N' : 'n';
    case KEY_M:
      return shift ? 'M' : 'm';
    case KEY_COMMA:
      return shift ? '<' : ',';
    case KEY_DOT:
      return shift ? '>' : '.';
    case KEY_SLASH:
      return shift ? '?' : '/';
    case KEY_SPACE:
      return ' ';
    case KEY_KP0:
      return '0';
    case KEY_KP1:
      return '1';
    case KEY_KP2:
      return '2';
    case KEY_KP3:
      return '3';
    case KEY_KP4:
      return '4';
    case KEY_KP5:
      return '5';
    case KEY_KP6:
      return '6';
    case KEY_KP7:
      return '7';
    case KEY_KP8:
      return '8';
    case KEY_KP9:
      return '9';
    case KEY_KPDOT:
      return '.';
    case KEY_KPMINUS:
      return '-';
    case KEY_KPPLUS:
      return '+';
    default:
      return '\0';
  }
}

bool is_modifier_key(uint32_t code) noexcept {
  return code == KEY_LEFTALT || code == KEY_RIGHTALT || code == KEY_LEFTCTRL ||
         code == KEY_RIGHTCTRL || code == KEY_LEFTSHIFT || code == KEY_RIGHTSHIFT ||
         code == KEY_LEFTMETA || code == KEY_RIGHTMETA;
}

bool is_mod_held(uint32_t mod_key, const std::bitset<512>& keys_down) noexcept {
  if (mod_key == 0) return true;
  if (mod_key == KEY_LEFTALT || mod_key == KEY_RIGHTALT) {
    return keys_down.test(KEY_LEFTALT) || keys_down.test(KEY_RIGHTALT);
  }
  if (mod_key == KEY_LEFTCTRL || mod_key == KEY_RIGHTCTRL) {
    return keys_down.test(KEY_LEFTCTRL) || keys_down.test(KEY_RIGHTCTRL);
  }
  if (mod_key == KEY_LEFTSHIFT || mod_key == KEY_RIGHTSHIFT) {
    return keys_down.test(KEY_LEFTSHIFT) || keys_down.test(KEY_RIGHTSHIFT);
  }
  if (mod_key == KEY_LEFTMETA || mod_key == KEY_RIGHTMETA) {
    return keys_down.test(KEY_LEFTMETA) || keys_down.test(KEY_RIGHTMETA);
  }
  return (mod_key < 512) ? keys_down.test(mod_key) : false;
}

}  // namespace

void set_x11_game_input_suppressed(bool suppressed) noexcept {
  set_game_input_suppressed(suppressed);
}

bool is_x11_game_input_suppressed() noexcept { return is_game_input_suppressed(); }

void add_x11_pending_wheel_y(int delta_notches) noexcept {
  g_x11_pending_wheel_y.fetch_add(delta_notches, std::memory_order_relaxed);
}

float consume_x11_pending_wheel_y() noexcept {
  return static_cast<float>(g_x11_pending_wheel_y.exchange(0, std::memory_order_acq_rel));
}

bool matches_keybind(uint32_t code, const Keybind& kb, const std::bitset<512>& keys_down) noexcept {
  if (kb.main_key == 0 || code != kb.main_key) return false;
  if (kb.mod_key != 0) {
    return is_mod_held(kb.mod_key, keys_down);
  }
  // When mod_key is 0 (bare key), ensure no standard modifiers are held
  // so modifier combos (e.g. Shift+F12, Ctrl+F7) are not masked by single-key binds.
  return !(keys_down.test(KEY_LEFTSHIFT) || keys_down.test(KEY_RIGHTSHIFT) ||
           keys_down.test(KEY_LEFTCTRL) || keys_down.test(KEY_RIGHTCTRL) ||
           keys_down.test(KEY_LEFTALT) || keys_down.test(KEY_RIGHTALT) ||
           keys_down.test(KEY_LEFTMETA) || keys_down.test(KEY_RIGHTMETA));
}

InputManager::InputManager()
    : evdev_backend_(std::make_unique<EvdevBackend>()),
      wayland_backend_(std::make_unique<WaylandBackend>()),
      x11_backend_(std::make_unique<X11Backend>()) {
  wayland_backend_->set_input_manager(this);
}

InputManager::~InputManager() {
  set_game_input_suppressed(false);
  set_mouse_grab(false);
  set_x11_grab(false);
  if (evdev_backend_) evdev_backend_->shutdown();
  if (wayland_backend_) wayland_backend_->shutdown();
  if (x11_backend_) x11_backend_->shutdown();
}

bool InputManager::has_wayland_display() const noexcept {
  return wayland_backend_ ? wayland_backend_->has_display() : false;
}

void InputManager::attach_wayland_display(void* display) noexcept {
  if (wayland_backend_) {
    wayland_backend_->attach_display(display, this);
  }
}

void InputManager::detach_wayland_display(void* display) noexcept {
  if (wayland_backend_) {
    wayland_backend_->detach_display(display);
  }
}

void InputManager::start_keybind_capture(KeybindTarget target) noexcept {
  capture_target_ = target;
  capture_mod_key_ = 0;
}

void InputManager::cancel_keybind_capture() noexcept {
  capture_target_ = KeybindTarget::None;
  capture_mod_key_ = 0;
}

void InputManager::clear_keys_down() noexcept {
  keys_down_.reset();
  alt_pressed_ = false;
}

void InputManager::clear_modifier_keys() noexcept {
  keys_down_.set(KEY_LEFTALT, false);
  keys_down_.set(KEY_RIGHTALT, false);
  keys_down_.set(KEY_LEFTCTRL, false);
  keys_down_.set(KEY_RIGHTCTRL, false);
  keys_down_.set(KEY_LEFTSHIFT, false);
  keys_down_.set(KEY_RIGHTSHIFT, false);
  keys_down_.set(KEY_LEFTMETA, false);
  keys_down_.set(KEY_RIGHTMETA, false);
  alt_pressed_ = false;
}

void InputManager::handle_key_event(uint32_t code, bool down, HudConfig& cfg,
                                    float /*display_width*/, float /*display_height*/,
                                    ImGuiIO* io) noexcept {
  if (code < 512) {
    if (keys_down_.test(code) == down) {
      return;
    }
    keys_down_.set(code, down);
  }
  if (code == KEY_LEFTALT || code == KEY_RIGHTALT) {
    alt_pressed_ = keys_down_.test(KEY_LEFTALT) || keys_down_.test(KEY_RIGHTALT);
  }

  // Interactive 1-or-2-key shortcut capture mode
  if (capture_target_ != KeybindTarget::None) {
    if (code >= BTN_MISC) return;  // Ignore mouse/gamepad buttons during keyboard capture
    if (down && code == KEY_ESC) {
      cancel_keybind_capture();
      return;
    }

    auto commit_capture = [&](Keybind kb) noexcept {
      switch (capture_target_) {
        case KeybindTarget::ToggleGui:
          cfg.bind_toggle_gui = kb;
          cfg.key_toggle_gui = -1;
          break;
        case KeybindTarget::ToggleHud:
          cfg.bind_toggle_hud = kb;
          cfg.key_toggle_hud = -1;
          break;
        case KeybindTarget::None:
          break;
      }
      capture_target_ = KeybindTarget::None;
      capture_mod_key_ = 0;
    };

    if (down) {
      if (capture_mod_key_ == 0 && is_modifier_key(code)) {
        capture_mod_key_ = code;
      } else if (capture_mod_key_ != 0 && code != capture_mod_key_) {
        commit_capture(Keybind{capture_mod_key_, code});
      } else if (capture_mod_key_ == 0 && !is_modifier_key(code)) {
        commit_capture(Keybind{0, code});
      }
    } else if (capture_mod_key_ != 0 && code == capture_mod_key_) {
      // User pressed and released a modifier key by itself -> bind as single key
      commit_capture(Keybind{0, capture_mod_key_});
    }
    return;
  }

  // Hotkey toggle shortcuts trigger on key press (down == true)
  if (down) {
    if (matches_keybind(code, cfg.bind_toggle_gui, keys_down_)) {
      cfg.gui_open = !cfg.gui_open;
    } else if (matches_keybind(code, cfg.bind_toggle_hud, keys_down_)) {
      cfg.hud_visible = !cfg.hud_visible;
    } else if (code == KEY_ESC && cfg.gui_open) {
      if (!(io && io->WantTextInput)) {
        cfg.gui_open = false;
      }
    }
  }

  // Keyboard navigation & text input when GUI menu is active
  if (io && cfg.gui_open) {
    const bool shift = keys_down_.test(KEY_LEFTSHIFT) || keys_down_.test(KEY_RIGHTSHIFT);
    const bool ctrl = keys_down_.test(KEY_LEFTCTRL) || keys_down_.test(KEY_RIGHTCTRL);
    const bool alt = keys_down_.test(KEY_LEFTALT) || keys_down_.test(KEY_RIGHTALT);
    const bool super_key = keys_down_.test(KEY_LEFTMETA) || keys_down_.test(KEY_RIGHTMETA);
    io->AddKeyEvent(ImGuiMod_Shift, shift);
    io->AddKeyEvent(ImGuiMod_Ctrl, ctrl);
    io->AddKeyEvent(ImGuiMod_Alt, alt);
    io->AddKeyEvent(ImGuiMod_Super, super_key);

    ImGuiKey ik = evdev_to_imgui_key(code);
    if (ik != ImGuiKey_None) {
      io->AddKeyEvent(ik, down);
    }
    if (down && !ctrl && !alt && !super_key) {
      char ch = evdev_to_ascii(code, shift);
      if (ch != '\0') {
        io->AddInputCharacter(static_cast<unsigned int>(static_cast<unsigned char>(ch)));
      }
    }
  }
}

void InputManager::handle_pointer_motion(float x, float y, const HudConfig& cfg,
                                         ImGuiIO* io) noexcept {
  cursor_x_ = x;
  cursor_y_ = y;
  if (io && cfg.gui_open) {
    io->AddMousePosEvent(x, y);
  }
}

void InputManager::handle_pointer_button(uint32_t button, bool down, const HudConfig& cfg,
                                         ImGuiIO* io) noexcept {
  int btn_idx = -1;
  // Linux evdev BTN_LEFT=0x110 (272), BTN_RIGHT=0x111 (273), BTN_MIDDLE=0x112 (274)
  if (button == BTN_LEFT)
    btn_idx = 0;
  else if (button == BTN_RIGHT)
    btn_idx = 1;
  else if (button == BTN_MIDDLE)
    btn_idx = 2;

  if (btn_idx >= 0) {
    if (mouse_buttons_[btn_idx] == down) {
      return;
    }
    mouse_buttons_[btn_idx] = down;
    if (io && (cfg.gui_open || !down)) {
      io->AddMouseButtonEvent(btn_idx, down);
    }
    if (pending_ungrab_ && !mouse_buttons_[0] && !mouse_buttons_[1] && !mouse_buttons_[2]) {
      set_mouse_grab(false);
      set_x11_grab(false);
      pending_ungrab_ = false;
    }
  }
}

void InputManager::handle_pointer_wheel(float x, float y, const HudConfig& cfg,
                                        ImGuiIO* io) noexcept {
  if (io && cfg.gui_open) {
    io->AddMouseWheelEvent(x, y);
  }
}

void InputManager::notify_x11_swapchain(uint64_t x11_window) noexcept {
  x11_swapchain_active_.store(true, std::memory_order_relaxed);
  if (x11_backend_) {
    x11_backend_->set_target_window(x11_window);
  }
}

void InputManager::notify_wayland_swapchain() noexcept {
  x11_swapchain_active_.store(false, std::memory_order_relaxed);
}

void InputManager::clear_x11_target_window_if_matches(uint64_t x11_window) noexcept {
  if (x11_window != 0 && x11_backend_) {
    x11_backend_->clear_target_window_if_matches(x11_window);
  }
}

void InputManager::reset_surface_hints() noexcept {
  x11_swapchain_active_.store(false, std::memory_order_relaxed);
  if (x11_backend_) {
    x11_backend_->set_target_window(0);
  }
}

void InputManager::handle_x11_mouse_button(size_t btn_index, bool down, const HudConfig& cfg,
                                           ImGuiIO* io) noexcept {
  uint32_t code = 0;
  switch (btn_index) {
    case 0:
      code = BTN_LEFT;
      break;
    case 1:
      code = BTN_RIGHT;
      break;
    case 2:
      code = BTN_MIDDLE;
      break;
    default:
      return;
  }
  handle_pointer_button(code, down, cfg, io);
}

bool InputManager::is_mouse_grabbed() const noexcept {
  return (evdev_backend_ && evdev_backend_->is_mouse_grabbed()) ||
         (x11_backend_ && x11_backend_->is_grabbed());
}

void InputManager::set_mouse_grab(bool grab) {
  if (evdev_backend_) {
    evdev_backend_->set_grab(grab);
  }
}

void InputManager::set_x11_grab(bool grab) {
  if (x11_backend_) {
    x11_backend_->set_grab(grab);
  }
}

void InputManager::drain_wayland_hook_events_for_frame(ImGuiIO& io, HudConfig& cfg,
                                                       float display_width, float display_height) {
  WaylandHookEvent batch[64];
  while (const size_t n = drain_wayland_hook_events(batch, 64)) {
    const auto now = std::chrono::steady_clock::now();
    for (size_t i = 0; i < n; ++i) {
      const auto& ev = batch[i];
      switch (ev.type) {
        case WaylandHookEventType::Key:
          handle_key_event(ev.code, ev.state != 0u, cfg, display_width, display_height, &io);
          break;
        case WaylandHookEventType::PointerMotion: {
          const bool constrained =
              wayland_hook_locked_ || wayland_hook_confined_ || is_wayland_pointer_constrained();
          if (!constrained) {
            last_wayland_abs_motion_ = now;
            handle_pointer_motion(ev.x, ev.y, cfg, &io);
          }
          break;
        }
        case WaylandHookEventType::RelativeMotion: {
          if (!cfg.gui_open) {
            break;
          }
          const bool constrained =
              wayland_hook_locked_ || wayland_hook_confined_ || is_wayland_pointer_constrained();
          const bool abs_stale =
              (last_wayland_abs_motion_ == std::chrono::steady_clock::time_point{}) ||
              (now - last_wayland_abs_motion_ > std::chrono::milliseconds(50));
          if (constrained || abs_stale) {
            const float nx = std::clamp(cursor_x_ + ev.x, 0.0f, display_width);
            const float ny = std::clamp(cursor_y_ + ev.y, 0.0f, display_height);
            handle_pointer_motion(nx, ny, cfg, &io);
          }
          break;
        }
        case WaylandHookEventType::PointerButton:
          handle_pointer_button(ev.code, ev.state != 0u, cfg, &io);
          break;
        case WaylandHookEventType::PointerAxis:
          handle_pointer_wheel(ev.x, ev.y, cfg, &io);
          break;
        case WaylandHookEventType::PointerLockedChanged:
          wayland_hook_locked_ = (ev.state != 0u);
          break;
        case WaylandHookEventType::PointerConfinedChanged:
          wayland_hook_confined_ = (ev.state != 0u);
          break;
        case WaylandHookEventType::KeyboardLeave:
          clear_keys_down();
          break;
        case WaylandHookEventType::KeyboardModifiers:
          if (ev.code == 0u) {
            clear_modifier_keys();
          }
          break;
        case WaylandHookEventType::PointerEnter:
        case WaylandHookEventType::PointerLeave:
          break;
      }
    }
  }
}

void InputManager::sync_grab_state(ImGuiIO& io, const HudConfig& cfg) {
  const bool wayland_has_display = (wayland_backend_ && wayland_backend_->has_display());
  const bool x11_override = x11_swapchain_active_.load(std::memory_order_relaxed);
  const bool use_x11_grab = (!wayland_has_display || x11_override);
  auto should_draw_sw_cursor = [&]() noexcept {
    const bool evdev_grabbed = (evdev_backend_ && evdev_backend_->is_mouse_grabbed());
    const bool x11_cursor_hidden = (x11_backend_ && x11_backend_->is_pointer_cursor_hidden());
    const bool wl_sw_cursor = is_wayland_hook_active() && (is_wayland_cursor_hidden_by_hook() ||
                                                           is_wayland_pointer_constrained());
    return evdev_grabbed || x11_cursor_hidden || wl_sw_cursor;
  };

  if (cfg.gui_open && !prev_gui_open_) {
    set_game_input_suppressed(true);
    // GUI just opened: center ImGui cursor and grab mouse device so clicks don't leak into game
    if (cursor_x_ < 0.0f || cursor_y_ < 0.0f) {
      cursor_x_ = io.DisplaySize.x * 0.5f;
      cursor_y_ = io.DisplaySize.y * 0.5f;
    }
    io.AddMousePosEvent(cursor_x_, cursor_y_);
    io.ConfigFlags =
        static_cast<ImGuiConfigFlags>(static_cast<uint32_t>(io.ConfigFlags) |
                                      static_cast<uint32_t>(ImGuiConfigFlags_NavEnableKeyboard));
    pending_ungrab_ = false;
    set_mouse_grab(true);
    if ((!evdev_backend_ || !evdev_backend_->is_mouse_grabbed()) && use_x11_grab) {
      set_x11_grab(true);
      last_x11_grab_retry_ = std::chrono::steady_clock::now();
    }
    // Draw ImGui software cursor when evdev holds grab, X11 hid native cursor, or Wayland hook
    // hides/constrains the OS pointer.
    io.MouseDrawCursor = should_draw_sw_cursor();
  } else if (!cfg.gui_open && prev_gui_open_) {
    // GUI just closed: auto-save current config, release ImGui cursor/inputs, and ungrab mouse back
    // to game
    set_game_input_suppressed(false);
    save_config_to_disk(cfg);
    release_imgui_inputs(io);
    io.MouseDrawCursor = false;
    if (!mouse_buttons_[0] && !mouse_buttons_[1] && !mouse_buttons_[2]) {
      set_mouse_grab(false);
      set_x11_grab(false);
      pending_ungrab_ = false;
    } else {
      // Wait for physical mouse button release before ungrabbing so game doesn't receive stray
      // release
      pending_ungrab_ = true;
    }
  } else if (pending_ungrab_ && !mouse_buttons_[0] && !mouse_buttons_[1] && !mouse_buttons_[2]) {
    set_mouse_grab(false);
    set_x11_grab(false);
    pending_ungrab_ = false;
    io.MouseDrawCursor = false;
  } else if (cfg.gui_open) {
    io.MouseDrawCursor = should_draw_sw_cursor();
  }
  prev_gui_open_ = cfg.gui_open;
}

void InputManager::update_for_frame(ImGuiIO& io, HudConfig& cfg, float display_width,
                                    float display_height) {
  if (!cfg.enabled) {
    set_game_input_suppressed(false);
    if (prev_gui_open_) {
      release_imgui_inputs(io);
      set_mouse_grab(false);
      set_x11_grab(false);
      prev_gui_open_ = false;
      pending_ungrab_ = false;
    }
    return;
  }

  if (cursor_x_ < 0.0f || cursor_y_ < 0.0f) {
    cursor_x_ = display_width * 0.5f;
    cursor_y_ = display_height * 0.5f;
  }

  active_io_ = &io;
  active_cfg_ = &cfg;
  display_width_ = display_width;
  display_height_ = display_height;

  // 1. Evdev device polling (preferred when /dev/input permissions are available;
  //    supports hardware EVIOCGRAB mouse isolation across Wayland, Xwayland, and X11)
  bool polled_evdev = false;
  if (evdev_backend_) {
    if (evdev_backend_->devices().empty()) {
      evdev_backend_->init();
    }
    if (!evdev_backend_->devices().empty()) {
      evdev_backend_->poll(*this);
      polled_evdev = evdev_backend_->has_keyboard();
    }
  }

  // 2. Wayland in-process LD_PRELOAD hook queue / fallback WaylandBackend / X11 fallback
  //    (zero-sudo when /dev/input is unavailable). An active X11/Xwayland swapchain overrides
  //    stale Wayland probes.
  if (!polled_evdev) {
    const bool wayland_has_display = (wayland_backend_ && wayland_backend_->has_display());
    const bool x11_override = x11_swapchain_active_.load(std::memory_order_relaxed);
    const bool wl_hook_active = is_wayland_hook_active();
    if (x11_backend_ && (x11_override || (!wl_hook_active && !wayland_has_display))) {
      x11_backend_->poll(*this);
    } else if (wl_hook_active) {
      drain_wayland_hook_events_for_frame(io, cfg, display_width, display_height);
    } else if (wayland_has_display) {
      wayland_backend_->poll(*this);
    }
  }

  const float x11_wheel_y = consume_x11_pending_wheel_y();
  if (cfg.gui_open && x11_wheel_y != 0.0f) {
    io.AddMouseWheelEvent(0.0f, x11_wheel_y);
  }

  sync_grab_state(io, cfg);

  active_io_ = nullptr;
  active_cfg_ = nullptr;
}

InputManager& get_input_manager() {
  static InputManager instance;
  return instance;
}

}  // namespace dolphin_hud
