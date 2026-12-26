#include "doctest.h"
#include "test_common.hpp"

#include "analytics/frametime_analyzer.hpp"
#include "config.hpp"
#include "imgui.h"
#include "input_manager.hpp"
#include "logger.hpp"
#include "overlay_ui.hpp"
#include "pack_indexing.hpp"
#include "parse_util.hpp"
#include "telemetry.hpp"

#include <chrono>
#include <cmath>
#include <cstdlib>
#include <cstring>
#include <filesystem>
#include <inplace_vector>
#include <memory>
#include <string>
#include <type_traits>
#include <vector>

using namespace dolphin_hud;

TEST_CASE("Core: ISO C++26 Modernization Suite") {
  SUBCASE("C++26 standard and compiler feature macros") {
    bool cpp26_standard_ok = (__cplusplus >= 202400L);
    CHECK_MESSAGE(cpp26_standard_ok, "ISO C++26 dialect requirement (__cplusplus >= 202400L)");

#if defined(__cpp_lib_inplace_vector)
    bool inplace_vec_macro_ok = (__cpp_lib_inplace_vector >= 202406L);
#else
    bool inplace_vec_macro_ok = false;
#endif
    CHECK_MESSAGE(inplace_vec_macro_ok,
                  "std::inplace_vector feature test macro (__cpp_lib_inplace_vector >= 202406L)");

#if defined(__cpp_pack_indexing)
    bool pack_indexing_ok = (__cpp_pack_indexing >= 202311L);
#else
    bool pack_indexing_ok = false;
#endif
    CHECK_MESSAGE(pack_indexing_ok,
                  "C++26 pack indexing feature test macro (__cpp_pack_indexing >= 202311L)");

    CHECK_MESSAGE(dolphin_hud::has_simd_frametime_backend(),
                  "Hardware SIMD frametime acceleration backend must be active");
  }

  SUBCASE("std::inplace_vector container semantics and noexcept guarantees") {
    std::inplace_vector<int, 4> test_iv;
    CHECK(static_cast<bool>(test_iv.try_push_back(100)));
    CHECK(static_cast<bool>(test_iv.try_push_back(200)));
    CHECK(test_iv.size() == 2);
    CHECK(test_iv.capacity() == 4);
    CHECK(test_iv[0] == 100);
    CHECK(test_iv[1] == 200);

    std::inplace_vector<int, 2> bounded_iv;
    CHECK(static_cast<bool>(bounded_iv.try_push_back(1)));
    CHECK(static_cast<bool>(bounded_iv.try_push_back(2)));
    CHECK(!static_cast<bool>(bounded_iv.try_push_back(3)));
    CHECK(bounded_iv.size() == 2);

    static_assert(noexcept(std::declval<const HudConfig&>().has_metric(MetricType::FPS)));
    static_assert(noexcept(std::declval<HudConfig&>().set_metric(MetricType::FPS, true)));
  }

  SUBCASE("Pack indexing utility, type traits, and rvalue lifetime safety") {
    [&]<typename T = TelemetryData>() {
      static_assert(
          !requires(T td) { td.ram_speed_mts; },
          "ram_speed_mts must be removed from TelemetryData");
      static_assert(
          !requires(T td) { td.ram_type; }, "ram_type must be removed from TelemetryData");
    }();

    static_assert(
        std::is_same_v<decltype(dolphin_hud::pack_element<2>("first", 123, 45.67f, true)), float>);
    int lv = 10;
    const int clv = 20;
    static_assert(std::is_same_v<decltype(dolphin_hud::pack_element<0>(lv, clv)), int&>);
    static_assert(std::is_same_v<decltype(dolphin_hud::pack_element<1>(lv, clv)), const int&>);
    dolphin_hud::pack_element<0>(lv, clv) = 77;
    CHECK(lv == 77);

    const auto& safe_ref = dolphin_hud::pack_element<1>(lv, std::string("safe_lifetime"));
    CHECK(safe_ref == "safe_lifetime");

    auto move_ptr = dolphin_hud::pack_element<0>(std::make_unique<int>(99), 42);
    REQUIRE(move_ptr != nullptr);
    CHECK(*move_ptr == 99);

    auto val = dolphin_hud::pack_element<2>("first", 123, 45.67f, true);
    static_assert(std::is_same_v<dolphin_hud::PackType<2, const char*, int, float, bool>, float>);
    CHECK(val == 45.67f);
  }
}

TEST_CASE("Core Config") {
  ScopedTempDir tmp("dolphin_hud_keybind_neg1");
  const char* prev_xdg = std::getenv("XDG_CONFIG_HOME");
  std::string saved_xdg_env = prev_xdg ? prev_xdg : "";
  ::setenv("XDG_CONFIG_HOME", tmp.c_str(), 1);

  dolphin_hud::HudConfig cfg{};
  cfg.key_toggle_gui = -1;
  cfg.key_toggle_hud = -1;
  cfg.bind_toggle_gui = {29, 88};  // Ctrl (29) + F12 (88)
  dolphin_hud::get_mutable_config() = cfg;
  dolphin_hud::save_config_to_disk();

  dolphin_hud::get_mutable_config().key_toggle_gui = 0;
  dolphin_hud::load_config_from_disk();
  const auto& loaded = dolphin_hud::get_global_config();
  CHECK(loaded.key_toggle_gui == -1);
  CHECK(loaded.key_toggle_hud == -1);
  CHECK(loaded.bind_toggle_gui.main_key == 88);
  CHECK(loaded.bind_toggle_gui.mod_key == 29);

  if (prev_xdg) {
    ::setenv("XDG_CONFIG_HOME", saved_xdg_env.c_str(), 1);
  } else {
    ::unsetenv("XDG_CONFIG_HOME");
  }
}

TEST_CASE("Core: GUI Presets & INI Persistence") {
  SUBCASE("GUI Presets and Metrics Configuration") {
    HudConfig test_cfg;
    apply_preset_minimal(test_cfg);
    CHECK(test_cfg.metrics.size() == 2);
    CHECK(test_cfg.active_preset == "minimal");

    apply_preset_standard(test_cfg);
    CHECK(test_cfg.metrics.size() == 9);
    CHECK(test_cfg.active_preset == "standard");

    apply_preset_advance(test_cfg);
    CHECK(test_cfg.metrics.size() == kTotalMetricCount);
    CHECK(kTotalMetricCount == 31);
    CHECK(test_cfg.active_preset == "advance");
    CHECK(test_cfg.layout == LayoutPosition::TopLeft);
    CHECK(test_cfg.arrangement == ArrangementMode::Stack);

    fs::path rroot = find_repo_root();
    if (!rroot.empty()) {
      std::string cfg_hpp = read_text_file(rroot / "src" / "core" / "config.hpp");
      std::string cfg_cpp = read_text_file(rroot / "src" / "core" / "config.cpp");
      CHECK(cfg_hpp.find("gui_keybind_name") == std::string::npos);
      CHECK(cfg_hpp.find("hud_keybind_name") == std::string::npos);
      CHECK(cfg_hpp.find("bench_keybind_name") == std::string::npos);
      CHECK(cfg_hpp.find("record_keybind_name") == std::string::npos);
      CHECK(cfg_hpp.find("metric_name(") == std::string::npos);
      CHECK(cfg_hpp.find("background_name(") == std::string::npos);
      CHECK(cfg_hpp.find("font_family_name(") == std::string::npos);
      CHECK(cfg_hpp.find("arrangement_name") == std::string::npos);
      CHECK(cfg_hpp.find("CenterTop") == std::string::npos);
      CHECK(cfg_hpp.find("CenterBottom") == std::string::npos);
      CHECK(cfg_cpp.find("LayoutPosition::CenterTop") == std::string::npos);
      CHECK(cfg_cpp.find("arrangement_name") == std::string::npos);
    }

    test_cfg.set_metric(MetricType::Battery, true);
    test_cfg.set_metric(MetricType::GpuVramClock, true);
    test_cfg.set_metric(MetricType::CpuAllCoreLoad, true);
    test_cfg.set_metric(MetricType::CpuAllCoreClock, true);
    test_cfg.set_metric(MetricType::GpuModel, true);
    test_cfg.set_metric(MetricType::CpuModel, true);
    CHECK(test_cfg.has_metric(MetricType::Battery));
    CHECK(test_cfg.has_metric(MetricType::GpuVramClock));
    CHECK(test_cfg.has_metric(MetricType::CpuAllCoreLoad));
    CHECK(test_cfg.has_metric(MetricType::CpuAllCoreClock));
    CHECK(test_cfg.has_metric(MetricType::GpuModel));
    CHECK(test_cfg.has_metric(MetricType::CpuModel));
    CHECK(std::strcmp(layout_name(LayoutPosition::TopCenter), "Top-Center") == 0);
    CHECK(std::strcmp(layout_name(LayoutPosition::BottomCenter), "Bottom-Center") == 0);

    TelemetryData td_check;
    td_check.battery_available = true;
    td_check.battery_pct = 75.5f;
    td_check.battery_power_w = 12.3f;
    td_check.battery_charging = true;
    std::strncpy(td_check.battery_status, "Charging", sizeof(td_check.battery_status));
    td_check.cpu_core_count = 16;
    td_check.cpu_core_loads_pct[0] = 45;
    td_check.cpu_core_clocks_mhz[0] = 5050;
    CHECK(td_check.battery_available);
    CHECK(td_check.battery_pct == 75.5f);
    CHECK(td_check.cpu_core_count == 16);
    CHECK(td_check.cpu_core_loads_pct[0] == 45);
  }

  SUBCASE("GUI Scale and Keybind INI Persistence") {
    ScopedTempDir tmp("dolphin_hud_core_scale_");
    fs::path ini_path = tmp / "test_gui_scale.ini";

    HudConfig test_cfg;
    test_cfg.gui_scale = 1.35f;
    test_cfg.dim_labels_enabled = false;
    test_cfg.bind_toggle_hud = Keybind{56, 33};  // LeftAlt + F
    test_cfg.bg_rounding_pct = 100.0f;
    test_cfg.bg_color = {22, 18, 36, 255};
    test_cfg.border_thickness = 2.5f;
    test_cfg.border_color = {217, 38, 200, 255};
    CHECK(save_ini_file(ini_path, test_cfg, "Test Scale"));

    HudConfig loaded_cfg;
    CHECK(load_ini_file(ini_path, loaded_cfg));
    CHECK(std::fabs(loaded_cfg.gui_scale - 1.35f) < 0.01f);
    CHECK(loaded_cfg.dim_labels_enabled == false);
    CHECK(loaded_cfg.bind_toggle_hud.mod_key == 56);
    CHECK(loaded_cfg.bind_toggle_hud.main_key == 33);
    CHECK(format_keybind(loaded_cfg.bind_toggle_hud) == "Alt + F");
    CHECK(loaded_cfg.bg_rounding_pct == doctest::Approx(100.0f));
    CHECK(loaded_cfg.bg_color.r == 22);
    CHECK(loaded_cfg.bg_color.g == 18);
    CHECK(loaded_cfg.bg_color.b == 36);
    CHECK(loaded_cfg.border_thickness == doctest::Approx(2.5f));
    CHECK(loaded_cfg.border_color.r == 217);
    CHECK(loaded_cfg.border_color.g == 38);
    CHECK(loaded_cfg.border_color.b == 200);

    fs::path rroot = find_repo_root();
    if (!rroot.empty()) {
      std::string menu_src = read_text_file(rroot / "src" / "ui" / "gui_menu.cpp");
      CHECK(menu_src.find("IsItemDeactivatedAfterEdit") != std::string::npos);
      CHECK(menu_src.find("Col3_RecorderHub") == std::string::npos);
    }
  }

  SUBCASE("Custom Preset Persistence in Single Config File") {
    ScopedTempDir tmp_xdg("dolphin_hud_xdg_");
    const char* prev_xdg = std::getenv("XDG_CONFIG_HOME");
    std::string saved_xdg_env = prev_xdg ? prev_xdg : "";
    ::setenv("XDG_CONFIG_HOME", tmp_xdg.c_str(), 1);

    HudConfig custom_fresh;
    apply_preset_minimal(custom_fresh);
    apply_preset_custom(custom_fresh);
    CHECK(custom_fresh.active_preset == "custom");
    CHECK(custom_fresh.metrics.size() == 9);
    CHECK(std::fabs(custom_fresh.font_size_px - 21.0f) < 0.01f);

    HudConfig custom_saved;
    apply_preset_minimal(custom_saved);
    custom_saved.font_size_px = 26.0f;
    CHECK(save_config_to_disk(custom_saved));

    HudConfig custom_loaded;
    apply_preset_advance(custom_loaded);
    apply_preset_custom(custom_loaded);
    CHECK(custom_loaded.active_preset == "custom");
    CHECK(custom_loaded.metrics.size() == 2);
    CHECK(std::fabs(custom_loaded.font_size_px - 26.0f) < 0.01f);

    if (prev_xdg) {
      ::setenv("XDG_CONFIG_HOME", saved_xdg_env.c_str(), 1);
    } else {
      ::unsetenv("XDG_CONFIG_HOME");
    }
  }

  SUBCASE("Custom Position Layout and Clamping") {
    ScopedTempDir tmp("dolphin_hud_pos_");
    fs::path pos_ini = tmp / "test_custom_pos.ini";

    HudConfig custom_pos_cfg;
    custom_pos_cfg.layout = LayoutPosition::Custom;
    custom_pos_cfg.custom_pos_x = 0.75f;
    custom_pos_cfg.custom_pos_y = 0.40f;
    CHECK(save_ini_file(pos_ini, custom_pos_cfg, "Test Custom Pos"));

    HudConfig loaded_pos_cfg;
    CHECK(load_ini_file(pos_ini, loaded_pos_cfg));
    CHECK(loaded_pos_cfg.layout == LayoutPosition::Custom);
    CHECK(std::fabs(loaded_pos_cfg.custom_pos_x - 0.75f) < 0.005f);
    CHECK(std::fabs(loaded_pos_cfg.custom_pos_y - 0.40f) < 0.005f);
    CHECK(std::strcmp(layout_name(LayoutPosition::Custom), "Custom") == 0);

    float clamp_x1 = 0.0f, clamp_y1 = 0.0f;
    loaded_pos_cfg.custom_pos_x = 1.50f;
    loaded_pos_cfg.custom_pos_y = 1.50f;
    compute_clamped_hud_pos(loaded_pos_cfg, 1920.0f, 1080.0f, 300.0f, 200.0f, clamp_x1, clamp_y1);
    CHECK(std::fabs(clamp_x1 - 1620.0f) < 0.01f);
    CHECK(std::fabs(clamp_y1 - 880.0f) < 0.01f);

    float clamp_x2 = 0.0f, clamp_y2 = 0.0f;
    loaded_pos_cfg.custom_pos_x = -0.50f;
    loaded_pos_cfg.custom_pos_y = -0.50f;
    compute_clamped_hud_pos(loaded_pos_cfg, 1920.0f, 1080.0f, 300.0f, 200.0f, clamp_x2, clamp_y2);
    CHECK(std::fabs(clamp_x2 - 0.0f) < 0.01f);
    CHECK(std::fabs(clamp_y2 - 0.0f) < 0.01f);

    reset_layout_to_default(loaded_pos_cfg);
    CHECK(loaded_pos_cfg.layout == LayoutPosition::TopLeft);
    CHECK(loaded_pos_cfg.arrangement == ArrangementMode::Stack);
    CHECK(std::fabs(loaded_pos_cfg.custom_pos_x - 0.01f) < 0.005f);
    CHECK(std::fabs(loaded_pos_cfg.custom_pos_y - 0.02f) < 0.005f);
  }

  SUBCASE("INI Newline and Carriage Return Sanitization") {
    std::string tainted_val = "custom\ninjected_key=1\r\n[InjectedSection]\nmalicious=true";
    std::string sanitized_val = dolphin_hud::sanitize_ini_value(tainted_val);
    CHECK(sanitized_val.find('\r') == std::string::npos);
    CHECK(sanitized_val.find('\n') == std::string::npos);

    dolphin_hud::HudConfig test_inj_cfg;
    test_inj_cfg.active_preset = "custom\ninjected_key=1";
    ScopedTempDir tmp("dolphin_hud_inj_");
    fs::path test_ini_path = tmp / "test_inj.ini";
    CHECK(dolphin_hud::save_ini_file(test_ini_path, test_inj_cfg, "Test\nInjection"));

    std::string ini_content = read_text_file(test_ini_path);
    CHECK(ini_content.find("\ninjected_key=1\n") == std::string::npos);
  }

  SUBCASE("ImGui Multi-Context Font Lifecycle Safety") {
    ImGuiContext* ctx_a = ImGui::CreateContext();
    ImGui::SetCurrentContext(ctx_a);
    dolphin_hud::setup_overlay_font(ImGui::GetIO());
    unsigned char* pixels = nullptr;
    int w = 0, h = 0;
    ImGui::GetIO().Fonts->GetTexDataAsRGBA32(&pixels, &w, &h);

    ImGuiContext* ctx_b = ImGui::CreateContext();
    ImGui::SetCurrentContext(ctx_b);
    dolphin_hud::setup_overlay_font(ImGui::GetIO());
    ImGui::DestroyContext(ctx_b);

    ImGui::SetCurrentContext(ctx_a);
    ImGui::GetIO().DisplaySize = ImVec2(1280.0f, 720.0f);
    ImGui::NewFrame();
    dolphin_hud::TelemetryData td{};
    dolphin_hud::HudConfig cfg = dolphin_hud::get_global_config();
    cfg.enabled = true;
    cfg.hud_visible = true;
    dolphin_hud::render_overlay_ui(cfg, td, 1280.0f, 720.0f);
    ImGui::Render();
    CHECK(ImGui::GetDrawData() != nullptr);
    ImGui::DestroyContext(ctx_a);
  }

  SUBCASE("Overlay UI Long Hardware Names & Core Indices") {
    ImGuiContext* ctx = ImGui::CreateContext();
    ImGui::SetCurrentContext(ctx);
    dolphin_hud::setup_overlay_font(ImGui::GetIO());
    unsigned char* pixels = nullptr;
    int w = 0, h = 0;
    ImGui::GetIO().Fonts->GetTexDataAsRGBA32(&pixels, &w, &h);

    ImGui::GetIO().DisplaySize = ImVec2(1280.0f, 720.0f);
    ImGui::NewFrame();

    dolphin_hud::TelemetryData td{};
    std::memset(td.gpu_name, 'A', 47);
    td.gpu_name[47] = '\0';
    std::memset(td.cpu_name, 'B', 47);
    td.cpu_name[47] = '\0';
    td.cpu_core_count = 64;
    for (size_t i = 0; i < 64; ++i) {
      td.cpu_core_loads_pct[i] = static_cast<uint8_t>((i * 7) % 100);
      td.cpu_core_clocks_mhz[i] = static_cast<uint16_t>(2000 + i * 25);
    }

    dolphin_hud::HudConfig cfg = dolphin_hud::get_global_config();
    cfg.enabled = true;
    cfg.hud_visible = true;
    cfg.set_metric(MetricType::GpuModel, true);
    cfg.set_metric(MetricType::CpuModel, true);
    cfg.set_metric(MetricType::CpuAllCoreLoad, true);
    cfg.set_metric(MetricType::CpuAllCoreClock, true);

    dolphin_hud::render_overlay_ui(cfg, td, 1280.0f, 720.0f);
    ImGui::Render();
    CHECK(ImGui::GetDrawData() != nullptr);
    ImGui::DestroyContext(ctx);
  }
}

TEST_CASE("Core: Zero-Cost C++26 Logging Engine") {
  SUBCASE("Logger initialization and default stderr fallback") {
    ::unsetenv("DOLPHIN_HUD_LOG");
    dolphin_hud::log::init();
    CHECK(dolphin_hud::log::is_enabled(dolphin_hud::log::Level::Warn));
    CHECK(dolphin_hud::log::is_enabled(dolphin_hud::log::Level::Error));
    CHECK(!dolphin_hud::log::is_enabled(dolphin_hud::log::Level::Debug));

    // Verify info macro compiles and executes safely without crash
    DOLPHIN_HUD_LOG_INFO(dolphin_hud::log::Subsystem::Core, "Test info %d", 42);
  }

  SUBCASE("Log file destination, formatting, and timestamp precision") {
    ScopedTempDir tmp("dolphin_hud_log_");
    fs::path log_path = tmp / "logger_output.log";

    ::setenv("DOLPHIN_HUD_LOG", log_path.c_str(), 1);
    dolphin_hud::log::init();

    CHECK(dolphin_hud::log::is_enabled(dolphin_hud::log::Level::Debug));
    CHECK(dolphin_hud::log::is_enabled(dolphin_hud::log::Level::Info));

    DOLPHIN_HUD_LOG_WARN(dolphin_hud::log::Subsystem::Core, "Test warn %s", "captured");
    dolphin_hud::log::write(dolphin_hud::log::Level::Info, dolphin_hud::log::Subsystem::Core,
                            "test_core.cpp", 132, "Logger test payload %d", 999);

    // Reset logger back to stderr so the file descriptor is flushed and closed
    ::unsetenv("DOLPHIN_HUD_LOG");
    dolphin_hud::log::init();

    std::string logged_content = read_text_file(log_path);
    CHECK(logged_content.find("[CORE]") != std::string::npos);
    CHECK(logged_content.find("Logger test payload 999") != std::string::npos);
    CHECK(logged_content.find("[INFO]") != std::string::npos);
    CHECK(logged_content.find("test_core.cpp:132") != std::string::npos);
    CHECK(logged_content.find('[') != std::string::npos);
    CHECK(logged_content.find(':') != std::string::npos);
    CHECK(logged_content.find('.') != std::string::npos);
    CHECK(logged_content.find("[WARN]") != std::string::npos);
    CHECK(logged_content.find("Test warn captured") != std::string::npos);
  }

  SUBCASE("Log level string parsing and filtering") {
    ::setenv("DOLPHIN_HUD_LOG", "error", 1);
    dolphin_hud::log::init();
    CHECK(dolphin_hud::log::is_enabled(dolphin_hud::log::Level::Error));
    CHECK(!dolphin_hud::log::is_enabled(dolphin_hud::log::Level::Warn));
    CHECK(!dolphin_hud::log::is_enabled(dolphin_hud::log::Level::Info));

    ::setenv("DOLPHIN_HUD_LOG", "off", 1);
    dolphin_hud::log::init();
    CHECK(!dolphin_hud::log::is_enabled(dolphin_hud::log::Level::Error));
    CHECK(!dolphin_hud::log::is_enabled(dolphin_hud::log::Level::Warn));
    CHECK(!dolphin_hud::log::is_enabled(dolphin_hud::log::Level::None));

    ::unsetenv("DOLPHIN_HUD_LOG");
    dolphin_hud::log::init();
  }

  SUBCASE("Release mode macro evaporation verification") {
    int side_effect_counter = 0;
    DOLPHIN_HUD_LOG_TRACE(dolphin_hud::log::Subsystem::Core, "Trace counter: %d",
                          ++side_effect_counter);
    DOLPHIN_HUD_LOG_DEBUG(dolphin_hud::log::Subsystem::Core, "Debug counter: %d",
                          ++side_effect_counter);
#if !defined(DOLPHIN_HUD_ENABLE_DEBUG_LOGGING)
    CHECK(side_effect_counter == 0);
#endif
  }

  SUBCASE("Log file rolls in FIFO order at 3 MB and preserves newest lines") {
    ScopedTempDir tmp("dolphin_hud_log_cap_");
    fs::path log_path = tmp / "rolling.log";

    ::setenv("DOLPHIN_HUD_LOG", log_path.c_str(), 1);
    dolphin_hud::log::init();

    // Write enough ~1 KB uniquely tagged lines to cross 3 MB (3 * 1024 * 1024 bytes)
    std::string pad(960, 'A');
    constexpr int kTotalLines = 3600;
    for (int i = 0; i < kTotalLines; ++i) {
      dolphin_hud::log::write(dolphin_hud::log::Level::Info, dolphin_hud::log::Subsystem::Core,
                              "test_core.cpp", 460, "LINE_%04d %s", i, pad.c_str());
    }

    auto size_after_burst = fs::file_size(log_path);
    CHECK(size_after_burst > 0);
    CHECK(size_after_burst <= dolphin_hud::log::kMaxLogFileBytes);

    // Re-init on the rolled file and append one more distinct marker line
    ::unsetenv("DOLPHIN_HUD_LOG");
    dolphin_hud::log::init();
    ::setenv("DOLPHIN_HUD_LOG", log_path.c_str(), 1);
    dolphin_hud::log::init();
    dolphin_hud::log::write(dolphin_hud::log::Level::Error, dolphin_hud::log::Subsystem::Core,
                            "test_core.cpp", 470, "AFTER_REINIT_MARKER");

    ::unsetenv("DOLPHIN_HUD_LOG");
    dolphin_hud::log::init();

    auto size_after_reinit = fs::file_size(log_path);
    CHECK(size_after_reinit <= dolphin_hud::log::kMaxLogFileBytes);

    std::string content = read_text_file(log_path);
    CHECK(!content.empty());
    CHECK(content.front() == '[');  // Clean newline-aligned start (not cut mid-line)
    CHECK(content.find("LINE_0000") == std::string::npos);            // Oldest line evicted
    CHECK(content.find("LINE_3599") != std::string::npos);            // Newest line kept
    CHECK(content.find("AFTER_REINIT_MARKER") != std::string::npos);  // Continues after re-init
  }
}

TEST_CASE("Core: Safe Integer and Float Parsing Utilities (parse_util)") {
  SUBCASE("Valid positive, negative, and hex integer parsing") {
    int val = 0;
    CHECK(dolphin_hud::parse::parse_int("42", val));
    CHECK(val == 42);

    CHECK(dolphin_hud::parse::parse_int("  -15", val));
    CHECK(val == -15);

    int hex_val = 0;
    CHECK(dolphin_hud::parse::parse_int("0x1f", hex_val, 16));
    CHECK(hex_val == 0x1f);

    CHECK(dolphin_hud::parse::parse_int("0X2A", hex_val, 16));
    CHECK(hex_val == 0x2a);

    CHECK(dolphin_hud::parse::parse_int("3B", hex_val, 16));
    CHECK(hex_val == 0x3b);
  }

  SUBCASE("Empty string, whitespace only, and invalid letters") {
    int val = 123;
    CHECK(!dolphin_hud::parse::parse_int("", val));
    CHECK(!dolphin_hud::parse::parse_int("    ", val));
    CHECK(!dolphin_hud::parse::parse_int("\t \n", val));
    CHECK(!dolphin_hud::parse::parse_int("abc", val));
    CHECK(!dolphin_hud::parse::parse_int("  xyz123", val));
  }

  SUBCASE("Exact mode vs prefix mode with trailing junk") {
    int val = 0;
    // Exact mode must reject trailing characters
    CHECK(!dolphin_hud::parse::parse_int_exact("12xyz", val));

    // Prefix mode must parse the numeric prefix and return remaining view
    std::string_view remainder;
    CHECK(dolphin_hud::parse::parse_int_prefix("12xyz", val, &remainder));
    CHECK(val == 12);
    CHECK(remainder == "xyz");

    // Exact mode accepts trimmed trailing whitespace
    CHECK(dolphin_hud::parse::parse_int_exact("   123   ", val));
    CHECK(val == 123);
  }

  SUBCASE("Overflow detection without UB") {
    int val = 0;
    CHECK(!dolphin_hud::parse::parse_int("99999999999999999999999", val));
    CHECK(!dolphin_hud::parse::parse_int("-99999999999999999999999", val));

    uint32_t u32_val = 0;
    CHECK(!dolphin_hud::parse::parse_int("99999999999999999999999", u32_val));

    uint64_t u64_val = 0;
    CHECK(!dolphin_hud::parse::parse_int("99999999999999999999999", u64_val));
  }

  SUBCASE("Negative numbers on unsigned types fail cleanly") {
    uint32_t uval = 0;
    CHECK(!dolphin_hud::parse::parse_int("-15", uval));
    CHECK(!dolphin_hud::parse::parse_int_exact("-15", uval));

    uint64_t u64val = 0;
    CHECK(!dolphin_hud::parse::parse_int("-1", u64val));
    CHECK(!dolphin_hud::parse::parse_int_exact("-100", u64val));
  }

  SUBCASE("parse_int_or fallback behavior") {
    CHECK(dolphin_hud::parse::parse_int_or("123", 999) == 123);
    CHECK(dolphin_hud::parse::parse_int_or("invalid", 999) == 999);
    CHECK(dolphin_hud::parse::parse_int_or("", 42) == 42);
    CHECK(dolphin_hud::parse::parse_int_or("-50", 10) == -50);
    uint32_t fallback = 500;
    CHECK(dolphin_hud::parse::parse_int_or("-50", fallback) == fallback);
  }

  SUBCASE("Floating point parsing with parse_float") {
    float f = 0.0f;
    CHECK(dolphin_hud::parse::parse_float("3.14159", f));
    CHECK(std::abs(f - 3.14159f) < 0.0001f);

    CHECK(dolphin_hud::parse::parse_float("  -0.5", f));
    CHECK(f == -0.5f);

    CHECK(dolphin_hud::parse::parse_float("+10.25", f));
    CHECK(f == 10.25f);

    // Prefix mode for float
    std::string_view remainder;
    CHECK(dolphin_hud::parse::parse_float_prefix("1.25abc", f, &remainder));
    CHECK(f == 1.25f);
    CHECK(remainder == "abc");

    // Exact mode rejects trailing non-whitespace
    CHECK(!dolphin_hud::parse::parse_float_exact("1.25abc", f));
    CHECK(dolphin_hud::parse::parse_float_exact("  1.25  ", f));
    CHECK(f == 1.25f);

    // Fallback helper
    CHECK(dolphin_hud::parse::parse_float_or("invalid", 2.5f) == 2.5f);
    CHECK(dolphin_hud::parse::parse_float_or("7.5", 2.5f) == 7.5f);
    CHECK(dolphin_hud::parse::parse_float_or("", 1.0f) == 1.0f);
  }
}
