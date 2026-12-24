#pragma once

#include <cstddef>
#include <cstdint>

namespace dolphin_hud::log {

inline constexpr size_t kMaxLogFileBytes = 3zu * 1024zu * 1024zu;
inline constexpr size_t kLogTrimBytes = 512zu * 1024zu;

enum class Level : uint8_t {
  Trace = 0,
  Debug = 1,
  Info = 2,
  Warn = 3,
  Error = 4,
  None = 5,
};

enum class Subsystem : uint8_t {
  Core,
  Telemetry,
  Vulkan,
  OpenGL,
  Input,
  Recorder,
  UI,
};

void init() noexcept;

void write(Level level, Subsystem subsys, const char* file, int line, const char* fmt, ...) noexcept
    __attribute__((format(printf, 5, 6)));

[[nodiscard]] bool is_enabled(Level level) noexcept;

}  // namespace dolphin_hud::log

#if defined(DOLPHIN_HUD_ENABLE_DEBUG_LOGGING)
#define DOLPHIN_HUD_LOG_TRACE(subsys, ...)                                                  \
  ::dolphin_hud::log::write(::dolphin_hud::log::Level::Trace, (subsys), __FILE__, __LINE__, \
                            __VA_ARGS__)
#define DOLPHIN_HUD_LOG_DEBUG(subsys, ...)                                                  \
  ::dolphin_hud::log::write(::dolphin_hud::log::Level::Debug, (subsys), __FILE__, __LINE__, \
                            __VA_ARGS__)
#define DOLPHIN_HUD_LOG_INFO(subsys, ...)                                                  \
  ::dolphin_hud::log::write(::dolphin_hud::log::Level::Info, (subsys), __FILE__, __LINE__, \
                            __VA_ARGS__)
#else
#define DOLPHIN_HUD_LOG_TRACE(subsys, ...) ((void)0)
#define DOLPHIN_HUD_LOG_DEBUG(subsys, ...) ((void)0)
#define DOLPHIN_HUD_LOG_INFO(subsys, ...) ((void)0)
#endif

#define DOLPHIN_HUD_LOG_WARN(subsys, ...)                                                  \
  ::dolphin_hud::log::write(::dolphin_hud::log::Level::Warn, (subsys), __FILE__, __LINE__, \
                            __VA_ARGS__)
#define DOLPHIN_HUD_LOG_ERROR(subsys, ...)                                                  \
  ::dolphin_hud::log::write(::dolphin_hud::log::Level::Error, (subsys), __FILE__, __LINE__, \
                            __VA_ARGS__)

namespace dolphin_hud::log {
inline void log_hook_exception([[maybe_unused]] const char* hook_name,
                               [[maybe_unused]] const char* what_msg) noexcept {
  DOLPHIN_HUD_LOG_DEBUG(Subsystem::Core, "Exception suppressed in %s: %s",
                        hook_name ? hook_name : "unknown", what_msg ? what_msg : "unknown");
}
}  // namespace dolphin_hud::log
