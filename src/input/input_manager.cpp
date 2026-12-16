#include "input_manager.hpp"
#include "gui_menu.hpp"
#include "x11_input_hooks.hpp"

#include "imgui.h"

#include <fcntl.h>
#include <linux/input.h>
#include <signal.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <unistd.h>

#include <algorithm>
#include <atomic>
#include <cerrno>
#include <cfloat>
#include <cstdio>
#include <cstdlib>
#include <cstring>

namespace dolphin_hud {

namespace {

std::atomic<bool> g_x11_game_input_suppressed{false};
std::atomic<int> g_x11_pending_wheel_y{0};

// Cross-process suppression state shared between a Wine/Proton game process (Vulkan swapchain
// owner) and Wine's explorer.exe /desktop process (which reads XI_RawMotion for 3D camera raw
// input). Scoped per UID + WINEPREFIX hash so unrelated games/prefixes never interfere.
struct alignas(64) SharedX11Suppression {
  std::atomic<uint32_t> suppressed;
  std::atomic<uint32_t> owner_pid;
};

uint64_t fnv1a_64(const char* s) noexcept {
  uint64_t h = 14695981039346656037ULL;
  while (*s) {
    h ^= static_cast<unsigned char>(*s++);
    h *= 1099511628211ULL;
  }
  return h;
}

SharedX11Suppression* get_shared_x11_suppression() noexcept {
  static SharedX11Suppression* const s_shm = []() -> SharedX11Suppression* {
    const char* scope = std::getenv("WINEPREFIX");
    if (!scope || !*scope) {
      scope = std::getenv("STEAM_COMPAT_DATA_PATH");
    }
    if (!scope || !*scope) {
      return nullptr;  // Native single-process game; process-local atomic is sufficient.
    }
    char path[128];
    std::snprintf(path, sizeof(path), "/dev/shm/dolphin_hud_inp_%u_%016llx",
                  static_cast<unsigned>(getuid()),
                  static_cast<unsigned long long>(fnv1a_64(scope)));
    int fd = open(path, O_RDWR | O_CREAT | O_CLOEXEC, 0600);
    if (fd < 0) return nullptr;
    if (ftruncate(fd, sizeof(SharedX11Suppression)) != 0) {
      close(fd);
      return nullptr;
    }
    void* ptr =
        mmap(nullptr, sizeof(SharedX11Suppression), PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    close(fd);
    if (ptr == MAP_FAILED) return nullptr;
    return static_cast<SharedX11Suppression*>(ptr);
  }();
  return s_shm;
}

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

bool is_gui_toggle_key(unsigned int code, int mode) {
  switch (mode) {
    case 0:
      return code == KEY_INSERT || code == KEY_F12;
    case 1:
      return code == KEY_INSERT;
    case 2:
      return code == KEY_F10;
    case 3:
      return code == KEY_HOME;
    case 4:
      return code == KEY_F12;
    default:
      return code == KEY_INSERT || code == KEY_F12;
  }
}

bool is_hud_toggle_key(unsigned int code, int mode) {
  switch (mode) {
    case 0:
      return code == KEY_F11;
    case 1:
      return code == KEY_END;
    default:
      return code == KEY_F11;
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
  g_x11_game_input_suppressed.store(suppressed, std::memory_order_release);
  if (auto* shm = get_shared_x11_suppression()) {
    const uint32_t self_pid = static_cast<uint32_t>(getpid());
    if (suppressed) {
      shm->owner_pid.store(self_pid, std::memory_order_relaxed);
      shm->suppressed.store(1u, std::memory_order_release);
    } else {
      const uint32_t owner = shm->owner_pid.load(std::memory_order_relaxed);
      if (owner == self_pid || owner == 0) {
        shm->suppressed.store(0u, std::memory_order_release);
      }
    }
  }
}

bool is_x11_game_input_suppressed() noexcept {
  if (g_x11_game_input_suppressed.load(std::memory_order_acquire)) {
    return true;
  }
  auto* shm = get_shared_x11_suppression();
  if (!shm) return false;
  if (shm->suppressed.load(std::memory_order_acquire) == 0u) {
    return false;
  }
  // Guard against a stale flag if the owning game process was SIGKILL'd while menu was open.
  thread_local uint32_t tl_stale_check_ctr = 0;
  if ((++tl_stale_check_ctr & 0xFFu) == 0u) {
    const uint32_t owner = shm->owner_pid.load(std::memory_order_relaxed);
    const uint32_t self_pid = static_cast<uint32_t>(getpid());
    if (owner != 0 && owner != self_pid && kill(static_cast<pid_t>(owner), 0) != 0 &&
        errno == ESRCH) {
      shm->suppressed.store(0u, std::memory_order_release);
      return false;
    }
  }
  return true;
}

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
  set_x11_game_input_suppressed(false);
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
    const bool has_mod = (keys_down_.test(KEY_LEFTSHIFT) || keys_down_.test(KEY_RIGHTSHIFT) ||
                          keys_down_.test(KEY_LEFTCTRL) || keys_down_.test(KEY_RIGHTCTRL) ||
                          keys_down_.test(KEY_LEFTALT) || keys_down_.test(KEY_RIGHTALT) ||
                          keys_down_.test(KEY_LEFTMETA) || keys_down_.test(KEY_RIGHTMETA));

    if (matches_keybind(code, cfg.bind_toggle_gui, keys_down_) ||
        (!has_mod && cfg.bind_toggle_gui.mod_key == 0 && cfg.bind_toggle_gui.main_key == KEY_F12 &&
         cfg.key_toggle_gui >= 0 && is_gui_toggle_key(code, cfg.key_toggle_gui))) {
      cfg.gui_open = !cfg.gui_open;
    } else if (matches_keybind(code, cfg.bind_toggle_hud, keys_down_) ||
               (!has_mod && cfg.bind_toggle_hud.mod_key == 0 &&
                cfg.bind_toggle_hud.main_key == KEY_F11 && cfg.key_toggle_hud >= 0 &&
                is_hud_toggle_key(code, cfg.key_toggle_hud))) {
      cfg.hud_visible = !cfg.hud_visible;
    } else if (code == KEY_ESC && cfg.gui_open) {
      cfg.gui_open = false;
    }
  }

  // Keyboard navigation when GUI menu is active
  if (io && cfg.gui_open) {
    switch (code) {
      case KEY_UP:
        io->AddKeyEvent(ImGuiKey_UpArrow, down);
        break;
      case KEY_DOWN:
        io->AddKeyEvent(ImGuiKey_DownArrow, down);
        break;
      case KEY_LEFT:
        io->AddKeyEvent(ImGuiKey_LeftArrow, down);
        break;
      case KEY_RIGHT:
        io->AddKeyEvent(ImGuiKey_RightArrow, down);
        break;
      case KEY_TAB:
        io->AddKeyEvent(ImGuiKey_Tab, down);
        break;
      case KEY_ENTER:
      case KEY_KPENTER:
        io->AddKeyEvent(ImGuiKey_Enter, down);
        break;
      case KEY_SPACE:
        io->AddKeyEvent(ImGuiKey_Space, down);
        break;
      case KEY_BACKSPACE:
        io->AddKeyEvent(ImGuiKey_Backspace, down);
        break;
      case KEY_ESC:
        io->AddKeyEvent(ImGuiKey_Escape, down);
        break;
      default:
        break;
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

void InputManager::sync_grab_state(ImGuiIO& io, const HudConfig& cfg) {
  const bool wayland_has_display = (wayland_backend_ && wayland_backend_->has_display());
  const bool x11_override = x11_swapchain_active_.load(std::memory_order_relaxed);
  const bool use_x11_grab = (!wayland_has_display || x11_override);
  auto should_draw_sw_cursor = [&]() noexcept {
    const bool evdev_grabbed = (evdev_backend_ && evdev_backend_->is_mouse_grabbed());
    const bool x11_cursor_hidden = (x11_backend_ && x11_backend_->is_pointer_cursor_hidden());
    return evdev_grabbed || x11_cursor_hidden;
  };

  if (cfg.gui_open && !prev_gui_open_) {
    set_x11_game_input_suppressed(true);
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
    // Draw ImGui software cursor when evdev holds hardware grab OR X11 hid the native cursor.
    io.MouseDrawCursor = should_draw_sw_cursor();
  } else if (!cfg.gui_open && prev_gui_open_) {
    // GUI just closed: auto-save current config, release ImGui cursor/inputs, and ungrab mouse back
    // to game
    set_x11_game_input_suppressed(false);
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
    set_x11_game_input_suppressed(false);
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

  // 2. Wayland in-process client fallback / X11 fallback (zero-sudo when /dev/input is
  //    unavailable). An active X11/Xwayland swapchain overrides stale Wayland probes.
  if (!polled_evdev) {
    const bool wayland_has_display = (wayland_backend_ && wayland_backend_->has_display());
    const bool x11_override = x11_swapchain_active_.load(std::memory_order_relaxed);
    if (x11_backend_ && (!wayland_has_display || x11_override)) {
      x11_backend_->poll(*this);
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
