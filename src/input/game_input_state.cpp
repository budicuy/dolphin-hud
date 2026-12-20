#include "game_input_state.hpp"

#include <dlfcn.h>
#include <fcntl.h>
#include <signal.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <unistd.h>

#include <array>
#include <atomic>
#include <cerrno>
#include <cstdio>
#include <cstdlib>
#include <mutex>

namespace dolphin_hud {

namespace {

using PFN_dlsym = void* (*)(void*, const char*);

std::atomic<bool> g_game_input_suppressed{false};
std::atomic<bool> g_wayland_hook_active{false};
std::atomic<bool> g_wayland_pointer_constrained{false};
std::atomic<bool> g_wayland_cursor_hidden_by_hook{false};
thread_local bool tl_in_dlsym = false;

// Single shared raw pointer used by both real_dlsym() and the x86-64 naked dlsym fast-path stub.
extern "C" __attribute__((visibility("hidden"), used)) void* g_dhud_real_dlsym_raw = nullptr;

// Cross-process suppression state shared between a Wine/Proton game process (Vulkan swapchain
// owner) and helper processes in the same WINEPREFIX / STEAM_COMPAT_DATA_PATH.
struct alignas(64) SharedInputSuppression {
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

SharedInputSuppression* get_shared_input_suppression() noexcept {
  static SharedInputSuppression* const s_shm = []() -> SharedInputSuppression* {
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
    if (ftruncate(fd, sizeof(SharedInputSuppression)) != 0) {
      close(fd);
      return nullptr;
    }
    void* ptr =
        mmap(nullptr, sizeof(SharedInputSuppression), PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    close(fd);
    if (ptr == MAP_FAILED) return nullptr;
    return static_cast<SharedInputSuppression*>(ptr);
  }();
  return s_shm;
}

constexpr size_t kEventQueueCap = 256;
std::mutex g_wl_event_mutex;
std::array<WaylandHookEvent, kEventQueueCap> g_wl_event_ring{};
size_t g_wl_event_head = 0;
size_t g_wl_event_count = 0;

}  // namespace

void set_game_input_suppressed(bool suppressed) noexcept {
  g_game_input_suppressed.store(suppressed, std::memory_order_release);
  if (auto* shm = get_shared_input_suppression()) {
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

bool is_game_input_suppressed() noexcept {
  if (g_game_input_suppressed.load(std::memory_order_acquire)) {
    return true;
  }
  auto* shm = get_shared_input_suppression();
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

void init_real_dlsym() noexcept {
  if (__atomic_load_n(&g_dhud_real_dlsym_raw, __ATOMIC_ACQUIRE) != nullptr) {
    return;
  }
  if (tl_in_dlsym) {
    return;
  }
  tl_in_dlsym = true;
  void* fn = dlvsym(RTLD_NEXT, "dlsym", "GLIBC_2.2.5");
  if (!fn) {
    fn = dlvsym(RTLD_NEXT, "dlsym", "GLIBC_2.34");
  }
  if (fn) {
    __atomic_store_n(&g_dhud_real_dlsym_raw, fn, __ATOMIC_RELEASE);
  }
  tl_in_dlsym = false;
}

void* real_dlsym(void* handle, const char* symbol) noexcept {
  if (!symbol) return nullptr;
  void* fn = __atomic_load_n(&g_dhud_real_dlsym_raw, __ATOMIC_ACQUIRE);
  if (!fn) {
    init_real_dlsym();
    fn = __atomic_load_n(&g_dhud_real_dlsym_raw, __ATOMIC_ACQUIRE);
    if (!fn) return nullptr;
  }
  if (tl_in_dlsym) {
    return reinterpret_cast<PFN_dlsym>(fn)(handle, symbol);
  }
  tl_in_dlsym = true;
  void* res = reinterpret_cast<PFN_dlsym>(fn)(handle, symbol);
  tl_in_dlsym = false;
  return res;
}

void set_wayland_hook_active(bool active) noexcept {
  g_wayland_hook_active.store(active, std::memory_order_release);
}

bool is_wayland_hook_active() noexcept {
  return g_wayland_hook_active.load(std::memory_order_acquire);
}

void set_wayland_pointer_constrained(bool constrained) noexcept {
  g_wayland_pointer_constrained.store(constrained, std::memory_order_release);
}

bool is_wayland_pointer_constrained() noexcept {
  return g_wayland_pointer_constrained.load(std::memory_order_acquire);
}

void set_wayland_cursor_hidden_by_hook(bool hidden) noexcept {
  g_wayland_cursor_hidden_by_hook.store(hidden, std::memory_order_release);
}

bool is_wayland_cursor_hidden_by_hook() noexcept {
  return g_wayland_cursor_hidden_by_hook.load(std::memory_order_acquire);
}

bool push_wayland_hook_event(const WaylandHookEvent& ev) noexcept {
  std::lock_guard<std::mutex> lock(g_wl_event_mutex);
  if (g_wl_event_count < kEventQueueCap) {
    const size_t tail = (g_wl_event_head + g_wl_event_count) % kEventQueueCap;
    g_wl_event_ring[tail] = ev;
    ++g_wl_event_count;
  } else {
    // Drop oldest event so recent releases and hotkey edges are preserved.
    g_wl_event_ring[g_wl_event_head] = ev;
    g_wl_event_head = (g_wl_event_head + 1) % kEventQueueCap;
  }
  return true;
}

size_t drain_wayland_hook_events(WaylandHookEvent* out, size_t max_count) noexcept {
  if (!out || max_count == 0) return 0;
  std::lock_guard<std::mutex> lock(g_wl_event_mutex);
  const size_t to_copy = (g_wl_event_count < max_count) ? g_wl_event_count : max_count;
  for (size_t i = 0; i < to_copy; ++i) {
    out[i] = g_wl_event_ring[(g_wl_event_head + i) % kEventQueueCap];
  }
  g_wl_event_head = (g_wl_event_head + to_copy) % kEventQueueCap;
  g_wl_event_count -= to_copy;
  return to_copy;
}

void clear_wayland_hook_events() noexcept {
  std::lock_guard<std::mutex> lock(g_wl_event_mutex);
  g_wl_event_head = 0;
  g_wl_event_count = 0;
}

}  // namespace dolphin_hud
