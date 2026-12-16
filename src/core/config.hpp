#pragma once

#include <cstddef>
#include <cstdint>
#include <inplace_vector>
#include <mutex>
#include <string>

namespace dolphin_hud {

enum class MetricType {
  FPS = 0,
  FpsAvg,
  Fps1Low,
  Fps01Low,
  FrameTimes,
  GpuLoad,
  GpuClock,
  GpuVramClock,
  GpuVram,
  GpuBandwidth,
  GpuTemp,
  GpuFan,
  GpuWatt,
  CpuLoad,
  CpuAllCoreLoad,
  CpuClock,
  CpuAllCoreClock,
  CpuWatt,
  CpuTemp,
  Ram,
  GameRam,      // Resident memory used by the game process itself
  SwapRam,      // Swap / ZRAM usage
  MemPressure,  // Linux PSI memory pressure (stutter indicator)
  EngineApi,
  GpuModel,
  CpuModel,
  SystemClock,
  Battery,   // Laptop / Handheld battery % & discharge power (W)
  DiskIo,    // Physical disk Read/Write throughput (MB/s)
  DiskTemp,  // NVMe / SSD temperature (°C)
  NetSpeed   // Active network interface RX/TX throughput (MB/s or KB/s)
};

enum class LayoutPosition {
  TopLeft = 0,
  TopCenter = 1,
  TopRight = 2,
  BottomLeft = 3,
  BottomCenter = 4,
  BottomRight = 5,
  Custom = 6
};

struct Keybind {
  uint32_t mod_key = 0;   // 0 if single key, or Linux KEY_* modifier/first key
  uint32_t main_key = 0;  // Linux KEY_* primary key (e.g. KEY_F7=65, KEY_F12=88)

  constexpr bool operator==(const Keybind& o) const noexcept {
    return mod_key == o.mod_key && main_key == o.main_key;
  }
  constexpr bool operator!=(const Keybind& o) const noexcept { return !(*this == o); }
};

enum class ArrangementMode {
  Stack = 0,  // Vertical grouped rows
  Double,     // 2-column grouped grid
  Linear      // Single horizontal grouped line
};

enum class BackgroundStyle {
  None = 0,     // Transparent no background
  Translucent,  // Semi-transparent dark rounded box
  Solid         // Solid dark box
};

enum class FontFamily {
  OpenSansBold = 0,       // OpenSans-Bold (Embedded TTF, clean default)
  SansBold = 0,           // Alias for backwards compatibility
  JetBrainsMonoBold = 1,  // JetBrainsMono-Bold (Embedded TTF)
  FiraCodeBold = 2,       // FiraCode-Bold (Embedded TTF)
  PoppinsBold = 3,        // Poppins-Bold (Embedded TTF)
  QuicksandBold = 4       // Quicksand-Bold (Embedded TTF)
};

constexpr float kAtlasBaseFontSizePx = 20.0f;

// Total number of selectable HUD sensors (MetricType entries)
constexpr std::size_t kTotalMetricCount = 31;
constexpr std::size_t kMaxMetricsCapacity = 32;
static_assert(kTotalMetricCount <= kMaxMetricsCapacity,
              "kMaxMetricsCapacity must accommodate all MetricType sensors");

struct ColorRGBA {
  uint8_t r = 255;
  uint8_t g = 255;
  uint8_t b = 255;
  uint8_t a = 255;
};

struct HudConfig {
  bool enabled = false;
  bool gui_open = false;
  bool hud_visible = true;

  std::string active_preset = "standard";
  std::inplace_vector<MetricType, kMaxMetricsCapacity> metrics;
  LayoutPosition layout = LayoutPosition::TopLeft;
  ArrangementMode arrangement = ArrangementMode::Stack;
  BackgroundStyle background = BackgroundStyle::Translucent;
  FontFamily font_family = FontFamily::SansBold;
  ColorRGBA text_color = {255, 255, 255, 255};

  // Dynamic Color Coding & HUD Graph
  bool category_colors_enabled = true;
  bool thermal_warnings_enabled = true;
  bool dim_labels_enabled = true;
  bool hud_graph_enabled = false;

  // Customizable Keybindings (Legacy index + interactive 1-or-2-key bindings)
  int key_toggle_gui = 0;
  int key_toggle_hud = 0;

  // Linux evdev keycodes: KEY_INSERT=110, KEY_LEFTALT=56
  Keybind bind_toggle_gui{0, 110};
  Keybind bind_toggle_hud{56, 110};

  // GUI Menu & Render Scaling (0.50f .. 2.00f, default 1.0f = 100%)
  float gui_scale = 1.0f;

  // Font sizing (atlas rasterized at 32.0px for crisp vector quality)
  float font_size_px = 20.0f;
  float font_scale = 20.0f / kAtlasBaseFontSizePx;

  // Opacity & HUD Box Styling controls
  float text_opacity = 1.0f;
  float bg_alpha = 0.38f;
  float bg_rounding_pct = 15.0f;  // 0% (sharp) .. 100% (full pill/capsule)
  ColorRGBA bg_color = {13, 13, 15, 255};
  float border_thickness = 0.0f;  // 0.0px (off) .. 6.0px
  ColorRGBA border_color = {217, 38, 200, 255};

  // Outline controls
  bool outline_enabled = true;
  float outline_thickness = 1.4f;

  // Drop shadow controls
  bool shadow_enabled = true;
  float shadow_offset = 2.0f;
  float shadow_opacity = 0.85f;

  // Screen edge margins & custom normalized HUD position (0.0f .. 1.0f)
  float margin_x = 16.0f;
  float margin_y = 14.0f;
  float custom_pos_x = 0.01f;
  float custom_pos_y = 0.02f;

  bool has_metric(MetricType m) const noexcept;
  void set_metric(MetricType m, bool active) noexcept;
};

// Preset applicators (Minimal, Standard, Advance, Custom) & Layout Reset
void apply_preset_minimal(HudConfig& cfg);
void apply_preset_standard(HudConfig& cfg);
void apply_preset_advance(HudConfig& cfg);
void apply_preset_custom(HudConfig& cfg);
void reset_layout_to_default(HudConfig& cfg) noexcept;

// Initialize config purely from DOLPHIN_HUD=1 (enabled) or DOLPHIN_HUD=0 (disabled)
HudConfig init_config_from_env(const char* env_value);

// Save / Load main config file (~/.config/dolphin-hud/config.ini)
bool save_config_to_disk();
bool load_config_from_disk();
bool save_config_to_disk(const HudConfig& cfg, std::string* out_path = nullptr);
bool load_config_from_disk(HudConfig& cfg, std::string* out_path = nullptr);

// Generic INI file serializer / parser
bool save_ini_file(const std::string& path, const HudConfig& cfg,
                   const char* header_comment = nullptr);
bool load_ini_file(const std::string& path, HudConfig& cfg);

// Global mutable config & mutex for live GUI editing
HudConfig& get_mutable_config();
const HudConfig& get_global_config();
std::mutex& get_config_mutex();

// Helper names for GUI & CLI diagnostics
float safe_strtof(std::string_view str, float fallback = 0.0f) noexcept;
const char* layout_name(LayoutPosition p);
const char* linux_keycode_name(uint32_t code) noexcept;
std::string format_keybind(const Keybind& kb);
std::string sanitize_ini_value(const std::string& val);

}  // namespace dolphin_hud
