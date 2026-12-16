#include "gui_menu.hpp"
#include "input_manager.hpp"
#include "overlay_ui.hpp"

#include "imgui.h"

#include <algorithm>
#include <chrono>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <string>

namespace dolphin_hud {

namespace {

constexpr ImU32 make_col32(uint32_t r, uint32_t g, uint32_t b, uint32_t a) noexcept {
  return (a << 24u) | (b << 16u) | (g << 8u) | r;
}

std::string g_status_msg;
int64_t g_status_time_ns = 0;
int64_t g_startup_time_ns = 0;
bool g_startup_initialized = false;

void set_status_message(const std::string& msg) {
  g_status_msg = msg;
  g_status_time_ns = std::chrono::steady_clock::now().time_since_epoch().count();
}

void draw_section_header(const char* title,
                         const ImVec4& color = ImVec4(0.91f, 0.47f, 0.98f, 1.0f)) {
  ImGui::Spacing();
  ImGui::TextColored(color, "%s", title);
  ImGui::Separator();
}

// Helper to draw a metric checkbox with right-aligned live value inside the right panel
void draw_metric_checkbox_row(HudConfig& cfg, MetricType type, const char* label,
                              const char* live_val, bool is_available = true,
                              const char* unavailable_hint = nullptr) {
  if (!is_available) {
    ImGui::BeginDisabled();
  }
  bool active = cfg.has_metric(type);
  ImGui::PushID(static_cast<int>(type));
  if (ImGui::Checkbox(label, &active)) {
    if (is_available) {
      cfg.set_metric(type, active);
      cfg.active_preset = "custom";
    }
  }
  if (live_val && *live_val) {
    ImGui::SameLine();
    float avail = ImGui::GetContentRegionAvail().x;
    float txt_w = ImGui::CalcTextSize(live_val).x;
    if (avail > txt_w + 4.0f) {
      ImGui::SetCursorPosX(ImGui::GetCursorPosX() + avail - txt_w - 4.0f);
    }
    ImGui::TextColored(
        active ? ImVec4(0.50f, 0.95f, 0.62f, 1.0f) : ImVec4(0.50f, 0.55f, 0.62f, 1.0f), "%s",
        live_val);
  }
  ImGui::PopID();
  if (!is_available) {
    ImGui::EndDisabled();
    if (unavailable_hint && ImGui::IsItemHovered(ImGuiHoveredFlags_AllowWhenDisabled)) {
      ImGui::SetTooltip("%s", unavailable_hint);
    }
  }
}

void draw_keybind_row(const char* label, KeybindTarget target, const Keybind& kb,
                      const char* default_hint, float scale) {
  ImGui::TableNextRow();
  ImGui::TableSetColumnIndex(0);
  ImGui::AlignTextToFramePadding();
  ImGui::Text("%s", label);
  ImGui::TableSetColumnIndex(1);

  auto& im = get_input_manager();
  bool is_cap = im.is_capturing_keybind() && (im.capturing_target() == target);
  ImGui::PushID(static_cast<int>(target));

  float btn_w = 58.0f * scale;
  float avail_w = ImGui::GetContentRegionAvail().x;
  float box_w = std::max(40.0f, avail_w - btn_w - (6.0f * scale));

  if (is_cap) {
    ImGui::PushStyleColor(ImGuiCol_Button, ImVec4(0.65f, 0.42f, 0.08f, 1.0f));
    ImGui::PushStyleColor(ImGuiCol_ButtonHovered, ImVec4(0.75f, 0.50f, 0.12f, 1.0f));
    ImGui::Button("Press 1/2 Keys...", ImVec2(box_w, 0.0f));
    ImGui::PopStyleColor(2);
    ImGui::SameLine(0.0f, 6.0f * scale);
    if (ImGui::Button("Cancel", ImVec2(btn_w, 0.0f))) {
      im.cancel_keybind_capture();
    }
  } else {
    std::string kb_str =
        (default_hint && *default_hint) ? std::string(default_hint) : format_keybind(kb);
    ImGui::PushStyleColor(ImGuiCol_Button, ImVec4(0.12f, 0.15f, 0.20f, 0.95f));
    ImGui::PushStyleColor(ImGuiCol_ButtonHovered, ImVec4(0.16f, 0.20f, 0.28f, 1.0f));
    if (ImGui::Button(kb_str.c_str(), ImVec2(box_w, 0.0f))) {
      im.start_keybind_capture(target);
    }
    ImGui::PopStyleColor(2);
    ImGui::SameLine(0.0f, 6.0f * scale);
    if (ImGui::Button("Change", ImVec2(btn_w, 0.0f))) {
      im.start_keybind_capture(target);
    }
  }
  ImGui::PopID();
}

}  // namespace

void render_gui_menu(HudConfig& cfg, const TelemetryData& data, float display_width,
                     float display_height) {
  if (!cfg.enabled) return;

  float scale = std::clamp(cfg.gui_scale, 0.50f, 2.00f);
  float base_gui_font_px = 16.0f;
  ImFont* gui_font = get_gui_font(scale, base_gui_font_px);

  auto now = std::chrono::steady_clock::now();
  int64_t now_ns = now.time_since_epoch().count();
  if (!g_startup_initialized) {
    g_startup_initialized = true;
    g_startup_time_ns = now_ns;
  }

  // Show a brief 5-second toast hint on launch so user knows how to toggle the GUI
  double elapsed_since_start = static_cast<double>(now_ns - g_startup_time_ns) / 1e9;
  if (!cfg.gui_open && elapsed_since_start < 5.5) {
    ImGui::SetNextWindowPos(ImVec2(display_width * 0.5f, display_height - 28.0f), ImGuiCond_Always,
                            ImVec2(0.5f, 1.0f));
    ImGui::SetNextWindowBgAlpha(0.82f);
    ImGuiWindowFlags toast_flags =
        static_cast<ImGuiWindowFlags>(static_cast<uint32_t>(ImGuiWindowFlags_NoDecoration) |
                                      static_cast<uint32_t>(ImGuiWindowFlags_AlwaysAutoResize) |
                                      static_cast<uint32_t>(ImGuiWindowFlags_NoSavedSettings) |
                                      static_cast<uint32_t>(ImGuiWindowFlags_NoFocusOnAppearing) |
                                      static_cast<uint32_t>(ImGuiWindowFlags_NoNav) |
                                      static_cast<uint32_t>(ImGuiWindowFlags_NoMove) |
                                      static_cast<uint32_t>(ImGuiWindowFlags_NoInputs));
    if (gui_font) ImGui::PushFont(gui_font);
    if (ImGui::Begin("##DolphinHUD_ToastHint", nullptr, toast_flags)) {
      ImGui::SetWindowFontScale(16.0f / base_gui_font_px);
      static Keybind s_last_gui_kb{0xFFFFFFFF, 0xFFFFFFFF};
      static Keybind s_last_hud_kb{0xFFFFFFFF, 0xFFFFFFFF};
      static std::string s_gui_kb;
      static std::string s_hud_kb;

      if (!(s_last_gui_kb == cfg.bind_toggle_gui)) {
        s_last_gui_kb = cfg.bind_toggle_gui;
        s_gui_kb = format_keybind(cfg.bind_toggle_gui);
      }
      if (!(s_last_hud_kb == cfg.bind_toggle_hud)) {
        s_last_hud_kb = cfg.bind_toggle_hud;
        s_hud_kb = format_keybind(cfg.bind_toggle_hud);
      }
      ImGui::TextColored(ImVec4(0.91f, 0.47f, 0.98f, 1.0f),
                         "Dolphin HUD Active  |  GUI: %s  |  Hide HUD: %s", s_gui_kb.c_str(),
                         s_hud_kb.c_str());
    }
    ImGui::End();
    if (gui_font) ImGui::PopFont();
  }

  if (!cfg.gui_open) {
    return;
  }

  constexpr float kBaseGuiWidth = 1120.0f;
  constexpr float kBaseGuiHeight = 660.0f;

  float max_w = std::max(display_width - 24.0f, 320.0f);
  float max_h = std::max(display_height - 24.0f, 240.0f);
  float win_w = std::min(kBaseGuiWidth * scale, max_w);
  float win_h = std::min(kBaseGuiHeight * scale, max_h);

  static float s_applied_scale = -1.0f;
  bool scale_changed = (s_applied_scale > 0.0f && std::fabs(s_applied_scale - scale) > 0.005f);
  s_applied_scale = scale;

  // Wide side-by-side dashboard window (1280x720 base landscape, scalable live)
  ImGui::SetNextWindowPos(ImVec2(display_width * 0.5f, display_height * 0.5f),
                          ImGuiCond_FirstUseEver, ImVec2(0.5f, 0.5f));
  if (scale_changed) {
    ImGui::SetNextWindowSize(ImVec2(win_w, win_h), ImGuiCond_Always);
  } else {
    ImGui::SetNextWindowSize(ImVec2(win_w, win_h), ImGuiCond_FirstUseEver);
  }

  ImGui::PushStyleVar(ImGuiStyleVar_WindowRounding, 10.0f * scale);
  ImGui::PushStyleVar(ImGuiStyleVar_ChildRounding, 8.0f * scale);
  ImGui::PushStyleVar(ImGuiStyleVar_FrameRounding, 6.0f * scale);
  ImGui::PushStyleVar(ImGuiStyleVar_GrabRounding, 6.0f * scale);
  ImGui::PushStyleVar(ImGuiStyleVar_WindowPadding, ImVec2(12.0f * scale, 10.0f * scale));
  ImGui::PushStyleVar(ImGuiStyleVar_FramePadding, ImVec2(7.0f * scale, 4.0f * scale));
  ImGui::PushStyleVar(ImGuiStyleVar_ItemSpacing, ImVec2(8.0f * scale, 5.0f * scale));

  // Dolphin Dark Obsidian-Violet + Magenta-Orchid Theme (matching Dolphin Launcher)
  ImGui::PushStyleColor(ImGuiCol_WindowBg, ImVec4(0.055f, 0.051f, 0.082f, 0.97f));
  ImGui::PushStyleColor(ImGuiCol_ChildBg, ImVec4(0.082f, 0.078f, 0.125f, 0.94f));
  ImGui::PushStyleColor(ImGuiCol_PopupBg, ImVec4(0.095f, 0.088f, 0.145f, 0.98f));
  ImGui::PushStyleColor(ImGuiCol_Border, ImVec4(0.22f, 0.19f, 0.33f, 0.85f));
  ImGui::PushStyleColor(ImGuiCol_Separator, ImVec4(0.24f, 0.20f, 0.36f, 0.75f));
  ImGui::PushStyleColor(ImGuiCol_TitleBg, ImVec4(0.09f, 0.075f, 0.145f, 1.00f));
  ImGui::PushStyleColor(ImGuiCol_TitleBgActive, ImVec4(0.145f, 0.095f, 0.225f, 1.00f));
  ImGui::PushStyleColor(ImGuiCol_MenuBarBg, ImVec4(0.075f, 0.068f, 0.115f, 1.00f));
  ImGui::PushStyleColor(ImGuiCol_FrameBg, ImVec4(0.125f, 0.118f, 0.188f, 0.95f));
  ImGui::PushStyleColor(ImGuiCol_FrameBgHovered, ImVec4(0.185f, 0.165f, 0.275f, 1.00f));
  ImGui::PushStyleColor(ImGuiCol_FrameBgActive, ImVec4(0.245f, 0.185f, 0.345f, 1.00f));
  ImGui::PushStyleColor(ImGuiCol_CheckMark, ImVec4(0.91f, 0.35f, 0.95f, 1.00f));
  ImGui::PushStyleColor(ImGuiCol_SliderGrab, ImVec4(0.84f, 0.22f, 0.82f, 1.00f));
  ImGui::PushStyleColor(ImGuiCol_SliderGrabActive, ImVec4(0.95f, 0.38f, 0.96f, 1.00f));
  ImGui::PushStyleColor(ImGuiCol_Button, ImVec4(0.165f, 0.145f, 0.245f, 0.96f));
  ImGui::PushStyleColor(ImGuiCol_ButtonHovered, ImVec4(0.255f, 0.205f, 0.375f, 1.00f));
  ImGui::PushStyleColor(ImGuiCol_ButtonActive, ImVec4(0.80f, 0.20f, 0.78f, 1.00f));
  ImGui::PushStyleColor(ImGuiCol_Header, ImVec4(0.24f, 0.16f, 0.34f, 0.90f));
  ImGui::PushStyleColor(ImGuiCol_HeaderHovered, ImVec4(0.36f, 0.20f, 0.46f, 1.00f));
  ImGui::PushStyleColor(ImGuiCol_HeaderActive, ImVec4(0.80f, 0.20f, 0.78f, 1.00f));

  if (gui_font) ImGui::PushFont(gui_font);

  if (ImGui::Begin("Dolphin HUD Configuration", &cfg.gui_open, ImGuiWindowFlags_MenuBar)) {
    ImGui::SetWindowFontScale((15.5f * scale) / base_gui_font_px);

    // ====================================================================
    // 1. Top Menu Bar
    // ====================================================================
    if (ImGui::BeginMenuBar()) {
      if (ImGui::BeginMenu("File")) {
        if (ImGui::MenuItem("Save Configuration (config.ini)")) {
          if (save_config_to_disk(cfg)) {
            set_status_message("Saved to config.ini");
          }
        }
        if (ImGui::MenuItem("Reload Config from Disk")) {
          if (load_config_from_disk(cfg)) {
            set_status_message("Configuration reloaded from disk.");
          }
        }
        ImGui::Separator();
        if (ImGui::MenuItem("Reset to Standard Default")) {
          apply_preset_standard(cfg);
          reset_layout_to_default(cfg);
          cfg.gui_scale = 1.0f;
          cfg.text_color = {255, 255, 255, 255};
          cfg.text_opacity = 1.0f;
          cfg.bg_alpha = 0.38f;
          cfg.bg_rounding_pct = 15.0f;
          cfg.bg_color = {13, 13, 15, 255};
          cfg.border_thickness = 0.0f;
          cfg.border_color = {217, 38, 200, 255};
          cfg.font_size_px = 20.0f;
          cfg.font_scale = 20.0f / kAtlasBaseFontSizePx;
          cfg.outline_enabled = true;
          cfg.outline_thickness = 1.4f;
          cfg.shadow_enabled = true;
          cfg.shadow_offset = 2.0f;
          cfg.category_colors_enabled = true;
          cfg.thermal_warnings_enabled = true;
          cfg.dim_labels_enabled = true;
          set_status_message("Reset to Standard Preset.");
        }
        if (ImGui::MenuItem("Close GUI (ESC)")) {
          cfg.gui_open = false;
        }
        ImGui::EndMenu();
      }
      ImGui::EndMenuBar();
    }

    // ====================================================================
    // 2. Top Header Bar: Presets on Left + Live FPS Waveform on Right
    // ====================================================================
    float presets_col_w = 395.0f * scale;
    if (ImGui::BeginTable("##TopHeaderBar", 2, ImGuiTableFlags_SizingStretchProp)) {
      ImGui::TableSetupColumn("PresetsCol", ImGuiTableColumnFlags_WidthFixed, presets_col_w);
      ImGui::TableSetupColumn("GraphCol", ImGuiTableColumnFlags_WidthStretch, 1.0f);
      ImGui::TableNextRow();

      ImGui::TableSetColumnIndex(0);
      ImGui::AlignTextToFramePadding();
      ImGui::TextColored(ImVec4(0.75f, 0.84f, 0.95f, 1.0f), "Presets:");
      ImGui::SameLine();

      auto draw_preset_btn = [&](const char* label, const char* preset_id, auto apply_fn) {
        bool is_active = (cfg.active_preset == preset_id);
        if (is_active) {
          ImGui::PushStyleColor(ImGuiCol_Button, ImVec4(0.76f, 0.18f, 0.74f, 1.0f));
          ImGui::PushStyleColor(ImGuiCol_ButtonHovered, ImVec4(0.88f, 0.26f, 0.86f, 1.0f));
        }
        if (ImGui::Button(label, ImVec2(74.0f * scale, 28.0f * scale))) {
          apply_fn(cfg);
          set_status_message(std::string("Preset ") + label + " applied.");
        }
        if (is_active) {
          ImGui::PopStyleColor(2);
        }
      };

      draw_preset_btn("Minimal", "minimal", apply_preset_minimal);
      ImGui::SameLine(0.0f, 5.0f * scale);
      draw_preset_btn("Standard", "standard", apply_preset_standard);
      ImGui::SameLine(0.0f, 5.0f * scale);
      draw_preset_btn("Advance", "advance", apply_preset_advance);
      ImGui::SameLine(0.0f, 5.0f * scale);
      draw_preset_btn("Custom", "custom", apply_preset_custom);

      ImGui::TableSetColumnIndex(1);
      const auto& telemetry = get_telemetry();
      char graph_overlay[96];
      std::snprintf(graph_overlay, sizeof(graph_overlay),
                    "%.0f FPS  |  AVG %.0f  |  1%% %.0f  |  0.1%% %.0f (%.1fms)", data.fps,
                    data.fps_avg, data.fps_1pct_low, data.fps_01pct_low, data.frametime_ms);
      ImGui::PushStyleColor(ImGuiCol_PlotLines, ImVec4(0.91f, 0.47f, 0.98f, 1.0f));
      ImGui::PlotLines("##HeaderFPSWave", telemetry.get_fps_history(),
                       TelemetryCollector::kGraphHistorySize, telemetry.get_graph_offset(),
                       graph_overlay, 0.0f, 240.0f, ImVec2(-1.0f, 28.0f * scale));
      ImGui::PopStyleColor();

      ImGui::EndTable();
    }

    // ====================================================================
    // 3. Two-Column Balanced Dashboard
    //    Col 1 (Left ~36%):  HUD Style, Typography, Colors & Hotkeys
    //    Col 2 (Right ~64%): Sticky Header + 2-Column Grid of 31 Sensors
    // ====================================================================
    float footer_height = 42.0f * scale;
    float panel_height = ImGui::GetContentRegionAvail().y - footer_height;
    float total_avail_w = ImGui::GetContentRegionAvail().x;
    float col_gap = 10.0f * scale;
    float col1_w = std::floor((total_avail_w - col_gap) * 0.36f);
    float col2_w = total_avail_w - col1_w - col_gap;

    // --------------------------------------------------------------------
    // COLUMN 1: HUD Style, Appearance, Typography & All 6 Hotkeys
    // --------------------------------------------------------------------
    ImGui::BeginChild("##Col1_HudStyle", ImVec2(col1_w, panel_height), true);

    if (ImGui::BeginTable("##Col1FormTable", 2, ImGuiTableFlags_SizingStretchProp)) {
      ImGui::TableSetupColumn("Label", ImGuiTableColumnFlags_WidthFixed, 120.0f * scale);
      ImGui::TableSetupColumn("Control", ImGuiTableColumnFlags_WidthStretch, 1.0f);

      // Section 1: Layout & Grouping
      ImGui::TableNextRow();
      ImGui::TableSetColumnIndex(0);
      draw_section_header("Layout & Grouping");
      ImGui::TableSetColumnIndex(1);
      draw_section_header("");

      ImGui::TableNextRow();
      ImGui::TableSetColumnIndex(0);
      ImGui::AlignTextToFramePadding();
      ImGui::Text("Screen Position");
      ImGui::TableSetColumnIndex(1);
      ImGui::SetNextItemWidth(-1.0f);
      const char* layout_items[] = {"Top-Left",
                                    "Top-Center",
                                    "Top-Right",
                                    "Bottom-Left",
                                    "Bottom-Center",
                                    "Bottom-Right",
                                    "Custom (Free Position)"};
      int current_layout = std::clamp(static_cast<int>(cfg.layout), 0, 6);
      if (ImGui::Combo("##Position", &current_layout, layout_items, IM_ARRAYSIZE(layout_items))) {
        cfg.layout = static_cast<LayoutPosition>(current_layout);
        switch (cfg.layout) {
          case LayoutPosition::TopLeft:
            cfg.custom_pos_x = 0.01f;
            cfg.custom_pos_y = 0.02f;
            break;
          case LayoutPosition::TopCenter:
            cfg.custom_pos_x = 0.50f;
            cfg.custom_pos_y = 0.02f;
            break;
          case LayoutPosition::TopRight:
            cfg.custom_pos_x = 0.99f;
            cfg.custom_pos_y = 0.02f;
            break;
          case LayoutPosition::BottomLeft:
            cfg.custom_pos_x = 0.01f;
            cfg.custom_pos_y = 0.98f;
            break;
          case LayoutPosition::BottomCenter:
            cfg.custom_pos_x = 0.50f;
            cfg.custom_pos_y = 0.98f;
            break;
          case LayoutPosition::BottomRight:
            cfg.custom_pos_x = 0.99f;
            cfg.custom_pos_y = 0.98f;
            break;
          case LayoutPosition::Custom:
            break;
        }
      }

      float eff_nx = std::clamp(cfg.custom_pos_x, 0.0f, 1.0f);
      float eff_ny = std::clamp(cfg.custom_pos_y, 0.0f, 1.0f);
      if (cfg.layout != LayoutPosition::Custom) {
        switch (cfg.layout) {
          case LayoutPosition::TopLeft:
            eff_nx = 0.01f;
            eff_ny = 0.02f;
            break;
          case LayoutPosition::TopCenter:
            eff_nx = 0.50f;
            eff_ny = 0.02f;
            break;
          case LayoutPosition::TopRight:
            eff_nx = 0.99f;
            eff_ny = 0.02f;
            break;
          case LayoutPosition::BottomLeft:
            eff_nx = 0.01f;
            eff_ny = 0.98f;
            break;
          case LayoutPosition::BottomCenter:
            eff_nx = 0.50f;
            eff_ny = 0.98f;
            break;
          case LayoutPosition::BottomRight:
            eff_nx = 0.99f;
            eff_ny = 0.98f;
            break;
          case LayoutPosition::Custom:
            break;
        }
      }

      // Interactive Mini Monitor Preview Box (16:9 aspect ratio, single live FPS badge)
      ImGui::TableNextRow();
      ImGui::TableSetColumnIndex(0);
      ImGui::AlignTextToFramePadding();
      ImGui::Text("Monitor Preview");
      ImGui::TableSetColumnIndex(1);
      {
        float avail_mon_w = std::max(120.0f * scale, ImGui::GetContentRegionAvail().x);
        float mon_h = std::round(avail_mon_w * (9.0f / 16.0f));
        ImVec2 canvas_p0 = ImGui::GetCursorScreenPos();
        ImVec2 canvas_p1(canvas_p0.x + avail_mon_w, canvas_p0.y + mon_h);

        ImGui::InvisibleButton("##MonitorPreviewDrag", ImVec2(avail_mon_w, mon_h));
        bool is_hovered = ImGui::IsItemHovered();
        bool is_dragging = ImGui::IsItemActive();

        float pad = 4.0f * scale;
        ImVec2 inner_min(canvas_p0.x + pad, canvas_p0.y + pad);
        ImVec2 inner_max(canvas_p1.x - pad, canvas_p1.y - pad);

        char fps_badge[32];
        std::snprintf(fps_badge, sizeof(fps_badge), "%.0f FPS", data.fps);
        ImVec2 txt_sz = ImGui::CalcTextSize(fps_badge);
        ImVec2 badge_sz(txt_sz.x + 10.0f * scale, txt_sz.y + 4.0f * scale);

        float usable_w = std::max(1.0f, (inner_max.x - inner_min.x) - badge_sz.x);
        float usable_h = std::max(1.0f, (inner_max.y - inner_min.y) - badge_sz.y);

        if (is_dragging) {
          ImVec2 mouse_pos = ImGui::GetIO().MousePos;
          float new_nx = (mouse_pos.x - inner_min.x - badge_sz.x * 0.5f) / usable_w;
          float new_ny = (mouse_pos.y - inner_min.y - badge_sz.y * 0.5f) / usable_h;
          cfg.custom_pos_x = std::clamp(new_nx, 0.0f, 1.0f);
          cfg.custom_pos_y = std::clamp(new_ny, 0.0f, 1.0f);
          cfg.layout = LayoutPosition::Custom;
          cfg.active_preset = "custom";
          eff_nx = cfg.custom_pos_x;
          eff_ny = cfg.custom_pos_y;
        }

        if (is_hovered) {
          ImGui::SetTooltip(
              "Drag anywhere inside the monitor preview to position the HUD overlay.\n"
              "Clamped automatically so the overlay never leaves your screen.");
        }

        ImDrawList* dl = ImGui::GetWindowDrawList();
        // Monitor outer bezel & dark screen background
        dl->AddRectFilled(canvas_p0, canvas_p1, make_col32(14u, 18u, 26u, 245u), 5.0f * scale);
        dl->AddRect(canvas_p0, canvas_p1,
                    is_dragging ? make_col32(95u, 215u, 255u, 255u)
                                : (is_hovered ? make_col32(80u, 165u, 220u, 230u)
                                              : make_col32(55u, 72u, 96u, 210u)),
                    5.0f * scale, 0, 1.5f * scale);

        // Subtle center guide lines
        float mid_x = (inner_min.x + inner_max.x) * 0.5f;
        float mid_y = (inner_min.y + inner_max.y) * 0.5f;
        dl->AddLine(ImVec2(mid_x, inner_min.y), ImVec2(mid_x, inner_max.y),
                    make_col32(45u, 60u, 82u, 110u), 1.0f);
        dl->AddLine(ImVec2(inner_min.x, mid_y), ImVec2(inner_max.x, mid_y),
                    make_col32(45u, 60u, 82u, 110u), 1.0f);

        // Clamped mini FPS badge inside the monitor preview
        float bx = std::clamp(inner_min.x + eff_nx * usable_w, inner_min.x,
                              std::max(inner_min.x, inner_max.x - badge_sz.x));
        float by = std::clamp(inner_min.y + eff_ny * usable_h, inner_min.y,
                              std::max(inner_min.y, inner_max.y - badge_sz.y));
        ImVec2 b_min(bx, by);
        ImVec2 b_max(bx + badge_sz.x, by + badge_sz.y);

        dl->AddRectFilled(b_min, b_max, make_col32(28u, 115u, 70u, 235u), 3.0f * scale);
        dl->AddRect(b_min, b_max, make_col32(90u, 245u, 150u, 255u), 3.0f * scale, 0, 1.2f * scale);
        dl->AddText(ImVec2(bx + 5.0f * scale, by + 2.0f * scale),
                    make_col32(255u, 255u, 255u, 255u), fps_badge);
      }

      // Manual Position (X / Y) Inputs + Reset Layout Button
      ImGui::TableNextRow();
      ImGui::TableSetColumnIndex(0);
      ImGui::AlignTextToFramePadding();
      ImGui::Text("Position (X / Y)");
      ImGui::TableSetColumnIndex(1);
      {
        float half_xy_w = (ImGui::GetContentRegionAvail().x - (6.0f * scale)) * 0.5f;
        float pos_x_pct = std::clamp(eff_nx * 100.0f, 0.0f, 100.0f);
        float pos_y_pct = std::clamp(eff_ny * 100.0f, 0.0f, 100.0f);

        ImGui::SetNextItemWidth(half_xy_w);
        if (ImGui::DragFloat("##CustomPosX", &pos_x_pct, 0.25f, 0.0f, 100.0f, "X: %.1f%%",
                             ImGuiSliderFlags_AlwaysClamp)) {
          cfg.custom_pos_x = std::clamp(pos_x_pct / 100.0f, 0.0f, 1.0f);
          cfg.custom_pos_y = eff_ny;
          cfg.layout = LayoutPosition::Custom;
          cfg.active_preset = "custom";
        }
        if (ImGui::IsItemHovered()) {
          ImGui::SetTooltip(
              "Drag or Ctrl+Click / Double-Click to enter exact X position (0-100%%).");
        }

        ImGui::SameLine(0.0f, 6.0f * scale);
        ImGui::SetNextItemWidth(half_xy_w);
        if (ImGui::DragFloat("##CustomPosY", &pos_y_pct, 0.25f, 0.0f, 100.0f, "Y: %.1f%%",
                             ImGuiSliderFlags_AlwaysClamp)) {
          cfg.custom_pos_x = eff_nx;
          cfg.custom_pos_y = std::clamp(pos_y_pct / 100.0f, 0.0f, 1.0f);
          cfg.layout = LayoutPosition::Custom;
          cfg.active_preset = "custom";
        }
        if (ImGui::IsItemHovered()) {
          ImGui::SetTooltip(
              "Drag or Ctrl+Click / Double-Click to enter exact Y position (0-100%%).");
        }
      }

      ImGui::TableNextRow();
      ImGui::TableSetColumnIndex(0);
      ImGui::AlignTextToFramePadding();
      ImGui::Text("Layout Reset");
      ImGui::TableSetColumnIndex(1);
      if (ImGui::Button("Reset Layout", ImVec2(-1.0f, 0.0f))) {
        reset_layout_to_default(cfg);
        set_status_message("Layout reset to default (Top-Left).");
      }

      ImGui::TableNextRow();
      ImGui::TableSetColumnIndex(0);
      ImGui::AlignTextToFramePadding();
      ImGui::Text("Arrangement");
      ImGui::TableSetColumnIndex(1);
      ImGui::SetNextItemWidth(-1.0f);
      const char* arr_items[] = {"Stack (Vertical Groups)", "Double (2-Column Grid)",
                                 "Linear (Horizontal Bar)"};
      int current_arr = static_cast<int>(cfg.arrangement);
      if (ImGui::Combo("##Arrangement", &current_arr, arr_items, IM_ARRAYSIZE(arr_items))) {
        cfg.arrangement = static_cast<ArrangementMode>(current_arr);
      }

      ImGui::TableNextRow();
      ImGui::TableSetColumnIndex(0);
      ImGui::AlignTextToFramePadding();
      ImGui::Text("HUD Display");
      ImGui::TableSetColumnIndex(1);
      ImGui::Checkbox("Show HUD", &cfg.hud_visible);
      ImGui::SameLine(0.0f, 12.0f * scale);
      ImGui::Checkbox("Mini FT Graph", &cfg.hud_graph_enabled);

      // Section 2: Typography & Scaling
      ImGui::TableNextRow();
      ImGui::TableSetColumnIndex(0);
      draw_section_header("Typography & Scaling");
      ImGui::TableSetColumnIndex(1);
      draw_section_header("");

      // 1. Render Scale Dropdown (0.50x to 2.00x)
      ImGui::TableNextRow();
      ImGui::TableSetColumnIndex(0);
      ImGui::AlignTextToFramePadding();
      ImGui::Text("Render Scale");
      ImGui::TableSetColumnIndex(1);

      const char* scale_options[] = {"0.50x (50% - Compact)",    "0.75x (75% - Small)",
                                     "1.00x (100% - Default)",   "1.25x (125% - Medium)",
                                     "1.50x (150% - Large)",     "1.75x (175% - Extra Large)",
                                     "2.00x (200% - Ultra / 4K)"};
      const float scale_values[] = {0.50f, 0.75f, 1.00f, 1.25f, 1.50f, 1.75f, 2.00f};

      int current_scale_idx = -1;
      for (int i = 0; i < 7; ++i) {
        if (std::fabs(cfg.gui_scale - scale_values[i]) < 0.015f) {
          current_scale_idx = i;
          break;
        }
      }

      char combo_preview[64];
      if (current_scale_idx >= 0) {
        std::snprintf(combo_preview, sizeof(combo_preview), "%s", scale_options[current_scale_idx]);
      } else {
        std::snprintf(combo_preview, sizeof(combo_preview), "Custom (%.0f%%)",
                      cfg.gui_scale * 100.0f);
      }

      ImGui::SetNextItemWidth(-1.0f);
      if (ImGui::BeginCombo("##RenderScaleCombo", combo_preview)) {
        for (int i = 0; i < 7; ++i) {
          bool is_selected = (current_scale_idx == i);
          if (ImGui::Selectable(scale_options[i], is_selected)) {
            cfg.gui_scale = scale_values[i];
          }
          if (is_selected) {
            ImGui::SetItemDefaultFocus();
          }
        }
        ImGui::EndCombo();
      }

      // 2. Scale Fine-Tune Slider (50% - 200%, commits only on release to avoid mid-drag UI jump)
      ImGui::TableNextRow();
      ImGui::TableSetColumnIndex(0);
      ImGui::AlignTextToFramePadding();
      ImGui::Text("Scale Fine-Tune");
      ImGui::TableSetColumnIndex(1);
      float reset_btn_w = 54.0f * scale;
      ImGui::SetNextItemWidth(ImGui::GetContentRegionAvail().x - reset_btn_w - (6.0f * scale));
      static int s_draft_scale_pct = 100;
      static bool s_scale_slider_editing = false;
      if (!s_scale_slider_editing) {
        s_draft_scale_pct = static_cast<int>(std::round(cfg.gui_scale * 100.0f));
      }
      ImGui::SliderInt("##MenuScaleSlider", &s_draft_scale_pct, 50, 200, "%d%%");
      if (ImGui::IsItemActive()) {
        s_scale_slider_editing = true;
      }
      if (ImGui::IsItemDeactivatedAfterEdit()) {
        cfg.gui_scale = std::clamp(static_cast<float>(s_draft_scale_pct) / 100.0f, 0.50f, 2.00f);
        s_scale_slider_editing = false;
      } else if (ImGui::IsItemDeactivated()) {
        s_scale_slider_editing = false;
      }
      ImGui::SameLine(0.0f, 6.0f * scale);
      if (ImGui::Button("100%", ImVec2(reset_btn_w, 0.0f))) {
        cfg.gui_scale = 1.0f;
        s_draft_scale_pct = 100;
        s_scale_slider_editing = false;
      }

      ImGui::TableNextRow();
      ImGui::TableSetColumnIndex(0);
      ImGui::AlignTextToFramePadding();
      ImGui::Text("Font Family");
      ImGui::TableSetColumnIndex(1);
      ImGui::SetNextItemWidth(-1.0f);
      const char* font_items[] = {"Open Sans Bold", "JetBrains Mono Bold", "Fira Code Bold",
                                  "Poppins Bold", "Quicksand Bold"};
      int current_font = std::clamp(static_cast<int>(cfg.font_family), 0, 4);
      if (ImGui::Combo("##FontStyle", &current_font, font_items, IM_ARRAYSIZE(font_items))) {
        cfg.font_family = static_cast<FontFamily>(current_font);
      }

      ImGui::TableNextRow();
      ImGui::TableSetColumnIndex(0);
      ImGui::AlignTextToFramePadding();
      ImGui::Text("HUD Font Size");
      ImGui::TableSetColumnIndex(1);
      ImGui::SetNextItemWidth(-1.0f);
      if (ImGui::SliderFloat("##FontSize", &cfg.font_size_px, 12.0f, 42.0f, "%.0f px")) {
        cfg.font_scale = cfg.font_size_px / kAtlasBaseFontSizePx;
      }

      ImGui::TableNextRow();
      ImGui::TableSetColumnIndex(0);
      ImGui::AlignTextToFramePadding();
      ImGui::Text("Text Outline");
      ImGui::TableSetColumnIndex(1);
      ImGui::Checkbox("##OutlineToggle", &cfg.outline_enabled);
      ImGui::SameLine();
      ImGui::SetNextItemWidth(-1.0f);
      ImGui::BeginDisabled(!cfg.outline_enabled);
      ImGui::SliderFloat("##OutlineThickness", &cfg.outline_thickness, 0.5f, 3.5f,
                         "Thickness: %.1f px");
      ImGui::EndDisabled();

      ImGui::TableNextRow();
      ImGui::TableSetColumnIndex(0);
      ImGui::AlignTextToFramePadding();
      ImGui::Text("Drop Shadow");
      ImGui::TableSetColumnIndex(1);
      ImGui::Checkbox("##ShadowToggle", &cfg.shadow_enabled);
      ImGui::SameLine();
      ImGui::SetNextItemWidth(-1.0f);
      ImGui::BeginDisabled(!cfg.shadow_enabled);
      ImGui::SliderFloat("##ShadowOffset", &cfg.shadow_offset, 0.5f, 5.0f, "Offset: %.1f px");
      ImGui::EndDisabled();

      // Section 3: Colors & Opacity
      ImGui::TableNextRow();
      ImGui::TableSetColumnIndex(0);
      draw_section_header("Colors & Opacity");
      ImGui::TableSetColumnIndex(1);
      draw_section_header("");

      ImGui::TableNextRow();
      ImGui::TableSetColumnIndex(0);
      ImGui::AlignTextToFramePadding();
      ImGui::Text("Base Text Color");
      ImGui::TableSetColumnIndex(1);
      float col3[3] = {static_cast<float>(cfg.text_color.r) / 255.0f,
                       static_cast<float>(cfg.text_color.g) / 255.0f,
                       static_cast<float>(cfg.text_color.b) / 255.0f};
      ImGui::SetNextItemWidth(-1.0f);
      if (ImGui::ColorEdit3("##BaseTextColor", col3, ImGuiColorEditFlags_Uint8)) {
        cfg.text_color.r = static_cast<uint8_t>(std::clamp(col3[0] * 255.0f, 0.0f, 255.0f));
        cfg.text_color.g = static_cast<uint8_t>(std::clamp(col3[1] * 255.0f, 0.0f, 255.0f));
        cfg.text_color.b = static_cast<uint8_t>(std::clamp(col3[2] * 255.0f, 0.0f, 255.0f));
      }

      ImGui::TableNextRow();
      ImGui::TableSetColumnIndex(0);
      ImGui::AlignTextToFramePadding();
      ImGui::Text("Text Opacity");
      ImGui::TableSetColumnIndex(1);
      float txt_pct = cfg.text_opacity * 100.0f;
      ImGui::SetNextItemWidth(-1.0f);
      if (ImGui::SliderFloat("##TextOpacity", &txt_pct, 5.0f, 100.0f, "%.0f%%")) {
        cfg.text_opacity = std::clamp(txt_pct / 100.0f, 0.05f, 1.0f);
      }

      ImGui::TableNextRow();
      ImGui::TableSetColumnIndex(0);
      ImGui::AlignTextToFramePadding();
      ImGui::Text("BG Opacity");
      ImGui::TableSetColumnIndex(1);
      float bg_pct = cfg.bg_alpha * 100.0f;
      ImGui::SetNextItemWidth(-1.0f);
      if (ImGui::SliderFloat("##BGOpacity", &bg_pct, 0.0f, 95.0f, "%.0f%%")) {
        cfg.bg_alpha = bg_pct / 100.0f;
        cfg.background =
            (cfg.bg_alpha <= 0.005f) ? BackgroundStyle::None : BackgroundStyle::Translucent;
      }

      ImGui::TableNextRow();
      ImGui::TableSetColumnIndex(0);
      ImGui::AlignTextToFramePadding();
      ImGui::Text("Background Color");
      ImGui::TableSetColumnIndex(1);
      float bg_col3[3] = {static_cast<float>(cfg.bg_color.r) / 255.0f,
                          static_cast<float>(cfg.bg_color.g) / 255.0f,
                          static_cast<float>(cfg.bg_color.b) / 255.0f};
      ImGui::SetNextItemWidth(-1.0f);
      if (ImGui::ColorEdit3("##HudBgColor", bg_col3, ImGuiColorEditFlags_Uint8)) {
        cfg.bg_color.r = static_cast<uint8_t>(std::clamp(bg_col3[0] * 255.0f, 0.0f, 255.0f));
        cfg.bg_color.g = static_cast<uint8_t>(std::clamp(bg_col3[1] * 255.0f, 0.0f, 255.0f));
        cfg.bg_color.b = static_cast<uint8_t>(std::clamp(bg_col3[2] * 255.0f, 0.0f, 255.0f));
      }

      ImGui::TableNextRow();
      ImGui::TableSetColumnIndex(0);
      ImGui::AlignTextToFramePadding();
      ImGui::Text("BG Rounding");
      ImGui::TableSetColumnIndex(1);
      ImGui::SetNextItemWidth(-1.0f);
      ImGui::SliderFloat("##HudBgRounding", &cfg.bg_rounding_pct, 0.0f, 100.0f, "%.0f%%");

      ImGui::TableNextRow();
      ImGui::TableSetColumnIndex(0);
      ImGui::AlignTextToFramePadding();
      ImGui::Text("Border Thickness");
      ImGui::TableSetColumnIndex(1);
      ImGui::SetNextItemWidth(-1.0f);
      ImGui::SliderFloat("##HudBorderThickness", &cfg.border_thickness, 0.0f, 6.0f,
                         cfg.border_thickness <= 0.05f ? "Off (0.0 px)" : "%.1f px");

      ImGui::TableNextRow();
      ImGui::TableSetColumnIndex(0);
      ImGui::AlignTextToFramePadding();
      ImGui::Text("Border Color");
      ImGui::TableSetColumnIndex(1);
      float border_col3[3] = {static_cast<float>(cfg.border_color.r) / 255.0f,
                              static_cast<float>(cfg.border_color.g) / 255.0f,
                              static_cast<float>(cfg.border_color.b) / 255.0f};
      ImGui::SetNextItemWidth(-1.0f);
      ImGui::BeginDisabled(cfg.border_thickness <= 0.05f);
      if (ImGui::ColorEdit3("##HudBorderColor", border_col3, ImGuiColorEditFlags_Uint8)) {
        cfg.border_color.r =
            static_cast<uint8_t>(std::clamp(border_col3[0] * 255.0f, 0.0f, 255.0f));
        cfg.border_color.g =
            static_cast<uint8_t>(std::clamp(border_col3[1] * 255.0f, 0.0f, 255.0f));
        cfg.border_color.b =
            static_cast<uint8_t>(std::clamp(border_col3[2] * 255.0f, 0.0f, 255.0f));
      }
      ImGui::EndDisabled();

      ImGui::TableNextRow();
      ImGui::TableSetColumnIndex(0);
      ImGui::AlignTextToFramePadding();
      ImGui::Text("Color Coding");
      ImGui::TableSetColumnIndex(1);
      ImGui::Checkbox("Category Colors", &cfg.category_colors_enabled);
      ImGui::Checkbox("Smart Color Alerts (Yellow/Red)", &cfg.thermal_warnings_enabled);

      ImGui::TableNextRow();
      ImGui::TableSetColumnIndex(0);
      ImGui::AlignTextToFramePadding();
      ImGui::Text("Label Brightness");
      ImGui::TableSetColumnIndex(1);
      ImGui::Checkbox("Dim Unit & Sub-Labels", &cfg.dim_labels_enabled);

      // Section 4: Unified Hotkeys (All 6 Shortcuts)
      ImGui::TableNextRow();
      ImGui::TableSetColumnIndex(0);
      draw_section_header("Hotkeys");
      ImGui::TableSetColumnIndex(1);
      draw_section_header("");

      draw_keybind_row("GUI Menu Key", KeybindTarget::ToggleGui, cfg.bind_toggle_gui, nullptr,
                       scale);
      draw_keybind_row("HUD Toggle Key", KeybindTarget::ToggleHud, cfg.bind_toggle_hud, nullptr,
                       scale);

      ImGui::EndTable();
    }

    ImGui::EndChild();

    ImGui::SameLine(0.0f, col_gap);

    // --------------------------------------------------------------------
    // COLUMN 2: 31 Hardware Telemetry Sensors (Sticky Header + 1-Col Scroll)
    // --------------------------------------------------------------------
    ImGui::BeginChild("##Col2_HardwareSensors", ImVec2(col2_w, panel_height), true);

    ImGui::AlignTextToFramePadding();
    ImGui::TextColored(ImVec4(0.91f, 0.47f, 0.98f, 1.0f), "Hardware Sensors (%zu/%zu Active)",
                       cfg.metrics.size(), kTotalMetricCount);
    ImGui::Separator();

    char b_fps[24], b_avg[24], b_1l[24], b_01l[24], b_ft[24];
    char b_gload[24], b_gclk[24], b_gvclk[24], b_gvram[24], b_gbw[24], b_gtmp[24], b_gfan[24],
        b_gpwr[24];
    char b_cload[24], b_cclk[24], b_cpwr[24], b_ctmp[24], b_ram[32], b_api[32];
    char b_gram[24], b_swap[32], b_psi[24];
    char b_all_cload[32], b_all_cclk[32];

    std::snprintf(b_fps, sizeof(b_fps), "%.0f", data.fps);
    std::snprintf(b_avg, sizeof(b_avg), "%.0f", data.fps_avg);
    std::snprintf(b_1l, sizeof(b_1l), "%.0f", data.fps_1pct_low);
    std::snprintf(b_01l, sizeof(b_01l), "%.0f", data.fps_01pct_low);
    std::snprintf(b_ft, sizeof(b_ft), "%.1f ms", data.frametime_ms);
    std::snprintf(b_gload, sizeof(b_gload), "%.0f%%", data.gpu_load_pct);
    std::snprintf(b_gclk, sizeof(b_gclk), "%d MHz", data.gpu_clock_mhz);
    std::snprintf(b_gvclk, sizeof(b_gvclk), "%d MHz", data.gpu_vram_clock_mhz);
    std::snprintf(b_gvram, sizeof(b_gvram), "%.2f GB", data.gpu_vram_used_gb);
    std::snprintf(b_gbw, sizeof(b_gbw), "%.1f GB/s", data.gpu_bandwidth_gbs);
    std::snprintf(b_gtmp, sizeof(b_gtmp), "%d °C", data.gpu_temp_c);
    std::snprintf(b_gfan, sizeof(b_gfan), "%d%%", data.gpu_fan_pct);
    std::snprintf(b_gpwr, sizeof(b_gpwr), "%.1f W", data.gpu_power_w);
    std::snprintf(b_cload, sizeof(b_cload), "%.1f%%", data.cpu_load_pct);
    std::snprintf(b_cclk, sizeof(b_cclk), "%d MHz", data.cpu_clock_mhz);
    std::snprintf(b_cpwr, sizeof(b_cpwr), "%.1f W", data.cpu_power_w);
    std::snprintf(b_ctmp, sizeof(b_ctmp), "%d °C", data.cpu_temp_c);
    std::snprintf(b_ram, sizeof(b_ram), "%.2f GB (%.0f%%)", data.ram_used_gb, data.ram_used_pct);
    std::snprintf(b_api, sizeof(b_api), "%s", data.render_api);
    std::snprintf(b_gram, sizeof(b_gram), "%.2f GB", data.game_ram_gb);
    std::snprintf(b_all_cload, sizeof(b_all_cload), "%d Cores (%.0f%%)",
                  std::max(1, data.cpu_core_count), data.cpu_load_pct);
    std::snprintf(b_all_cclk, sizeof(b_all_cclk), "%d Cores (%d MHz)",
                  std::max(1, data.cpu_core_count), data.cpu_clock_mhz);
    if (data.swap_total_gb > 0.0f) {
      std::snprintf(b_swap, sizeof(b_swap), "%.2f/%.1f GB", data.swap_used_gb, data.swap_total_gb);
    } else {
      std::snprintf(b_swap, sizeof(b_swap), "OFF");
    }
    if (data.mem_psi_some_pct >= 0.0f) {
      std::snprintf(b_psi, sizeof(b_psi), "%.1f%%", data.mem_psi_some_pct);
    } else {
      std::snprintf(b_psi, sizeof(b_psi), "N/A (kernel)");
    }

    char b_bat[48] = {0};
    if (data.battery_available) {
      if (data.battery_power_w > 0.05f) {
        std::snprintf(b_bat, sizeof(b_bat), "%.0f%% (%.1fW%s)", data.battery_pct,
                      data.battery_power_w, data.battery_charging ? "+" : "");
      } else {
        std::snprintf(b_bat, sizeof(b_bat), "%.0f%%%s", data.battery_pct,
                      data.battery_charging ? " (+)" : "");
      }
    } else {
      std::snprintf(b_bat, sizeof(b_bat), "N/A (Desktop)");
    }

    char b_dsk_io[40] = {0};
    std::snprintf(b_dsk_io, sizeof(b_dsk_io), "%.1fR / %.1fW MB/s", data.disk_read_mbs,
                  data.disk_write_mbs);

    char b_dsk_tmp[32] = {0};
    if (data.disk_temp_available) {
      std::snprintf(b_dsk_tmp, sizeof(b_dsk_tmp), "%d °C", data.disk_temp_c);
    } else {
      std::snprintf(b_dsk_tmp, sizeof(b_dsk_tmp), "N/A (hwmon)");
    }

    char b_net[40] = {0};
    if (std::max(data.net_rx_mbs, data.net_tx_mbs) < 1.0f) {
      std::snprintf(b_net, sizeof(b_net), "%.0fD / %.0fU KB/s", data.net_rx_mbs * 1024.0f,
                    data.net_tx_mbs * 1024.0f);
    } else {
      std::snprintf(b_net, sizeof(b_net), "%.1fD / %.1fU MB/s", data.net_rx_mbs, data.net_tx_mbs);
    }

    // 2-column balanced sensor grid (fits all 31 sensors with minimal scrolling)
    ImGui::BeginChild("##SensorsScrollList", ImVec2(0.0f, 0.0f), false);

    ImGui::PushStyleVar(ImGuiStyleVar_CellPadding, ImVec2(10.0f * scale, 2.0f * scale));
    if (ImGui::BeginTable("##SensorsTwoColGrid", 2,
                          ImGuiTableFlags_BordersInnerV | ImGuiTableFlags_SizingStretchSame)) {
      ImGui::TableNextRow();

      // Sensor Sub-Column 1: FPS & Frame Timing + GPU + Memory (RAM)
      ImGui::TableSetColumnIndex(0);
      ImGui::TextColored(ImVec4(1.0f, 0.84f, 0.0f, 1.0f), "FPS & Frame Timing");
      draw_metric_checkbox_row(cfg, MetricType::FPS, "FPS Counter", b_fps);
      draw_metric_checkbox_row(cfg, MetricType::FpsAvg, "FPS Average", b_avg);
      draw_metric_checkbox_row(cfg, MetricType::Fps1Low, "FPS 1% Low", b_1l);
      draw_metric_checkbox_row(cfg, MetricType::Fps01Low, "FPS 0.1% Low", b_01l);
      draw_metric_checkbox_row(cfg, MetricType::FrameTimes, "Frame Time", b_ft);

      ImGui::Spacing();
      ImGui::Separator();
      ImGui::TextColored(ImVec4(0.46f, 0.88f, 0.0f, 1.0f), "GPU (%s)", data.gpu_name);
      draw_metric_checkbox_row(cfg, MetricType::GpuLoad, "GPU Load", b_gload);
      draw_metric_checkbox_row(cfg, MetricType::GpuClock, "GPU Clock", b_gclk);
      draw_metric_checkbox_row(cfg, MetricType::GpuVramClock, "GPU VRAM Clock", b_gvclk);
      draw_metric_checkbox_row(cfg, MetricType::GpuVram, "GPU VRAM", b_gvram);
      draw_metric_checkbox_row(cfg, MetricType::GpuBandwidth, "GPU Bandwidth", b_gbw);
      draw_metric_checkbox_row(cfg, MetricType::GpuTemp, "GPU Temp", b_gtmp);
      draw_metric_checkbox_row(cfg, MetricType::GpuFan, "GPU Fan", b_gfan);
      draw_metric_checkbox_row(cfg, MetricType::GpuWatt, "GPU Power", b_gpwr);

      ImGui::Spacing();
      ImGui::Separator();
      ImGui::TextColored(ImVec4(0.86f, 0.53f, 1.0f, 1.0f), "Memory (RAM)");
      draw_metric_checkbox_row(cfg, MetricType::Ram, "System RAM", b_ram);
      draw_metric_checkbox_row(cfg, MetricType::GameRam, "Game RAM", b_gram);
      draw_metric_checkbox_row(cfg, MetricType::SwapRam, "Swap / ZRAM", b_swap);
      draw_metric_checkbox_row(cfg, MetricType::MemPressure, "Mem Pressure", b_psi);

      // Sensor Sub-Column 2: CPU + System, Storage & Network
      ImGui::TableSetColumnIndex(1);
      ImGui::TextColored(ImVec4(0.0f, 0.90f, 1.0f, 1.0f), "CPU (%s)", data.cpu_name);
      draw_metric_checkbox_row(cfg, MetricType::CpuLoad, "CPU Load", b_cload);
      draw_metric_checkbox_row(cfg, MetricType::CpuAllCoreLoad, "All Core Load", b_all_cload);
      draw_metric_checkbox_row(cfg, MetricType::CpuClock, "CPU Clock", b_cclk);
      draw_metric_checkbox_row(cfg, MetricType::CpuAllCoreClock, "All Core Clock", b_all_cclk);
      draw_metric_checkbox_row(cfg, MetricType::CpuTemp, "CPU Temp", b_ctmp);
      draw_metric_checkbox_row(cfg, MetricType::CpuWatt, "CPU Power", b_cpwr);

      ImGui::Spacing();
      ImGui::Separator();
      ImGui::TextColored(ImVec4(0.75f, 0.82f, 0.90f, 1.0f), "System, Storage & Network");
      draw_metric_checkbox_row(cfg, MetricType::EngineApi, "Render API", b_api);
      draw_metric_checkbox_row(cfg, MetricType::GpuModel, "GPU Model", data.gpu_name);
      draw_metric_checkbox_row(cfg, MetricType::CpuModel, "CPU Model", data.cpu_name);
      draw_metric_checkbox_row(cfg, MetricType::SystemClock, "Local Clock", data.local_time_str);
      draw_metric_checkbox_row(cfg, MetricType::DiskIo, "Disk Read/Write", b_dsk_io);
      draw_metric_checkbox_row(cfg, MetricType::DiskTemp, "Disk Temp (NVMe)", b_dsk_tmp);
      draw_metric_checkbox_row(cfg, MetricType::NetSpeed, "Network Speed", b_net);
      draw_metric_checkbox_row(cfg, MetricType::Battery, "Battery & Power", b_bat,
                               data.battery_available,
                               "(Disabled - No Battery Detected / Desktop PC)");

      ImGui::EndTable();
    }
    ImGui::PopStyleVar();

    ImGui::EndChild();
    ImGui::EndChild();

    // ====================================================================
    // 4. Bottom Action Bar (Save Configuration to config.ini)
    // ====================================================================
    ImGui::Separator();
    ImGui::PushStyleColor(ImGuiCol_Button, ImVec4(0.76f, 0.18f, 0.74f, 1.0f));
    ImGui::PushStyleColor(ImGuiCol_ButtonHovered, ImVec4(0.88f, 0.26f, 0.86f, 1.0f));
    if (ImGui::Button("Save Configuration", ImVec2(195.0f * scale, 28.0f * scale))) {
      if (save_config_to_disk(cfg)) {
        set_status_message("Saved to config.ini");
      }
    }
    ImGui::PopStyleColor(2);
    ImGui::SameLine();
    if (ImGui::Button("Close & Return to Game", ImVec2(210.0f * scale, 28.0f * scale))) {
      cfg.gui_open = false;
    }

    if (!g_status_msg.empty()) {
      double since_msg = static_cast<double>(now_ns - g_status_time_ns) / 1e9;
      if (since_msg < 4.0) {
        ImGui::SameLine(0.0f, 14.0f * scale);
        ImGui::TextColored(ImVec4(0.35f, 1.0f, 0.50f, 1.0f), "%s", g_status_msg.c_str());
      }
    }
  }
  ImGui::End();

  ImGui::PopStyleColor(20);
  ImGui::PopStyleVar(7);
  if (gui_font) {
    ImGui::PopFont();
  }
}

}  // namespace dolphin_hud
