#include "doctest.h"
#include "test_common.hpp"

#include "backends/evdev_backend.hpp"
#include "backends/wayland_backend.hpp"
#include "backends/x11_backend.hpp"
#include "config.hpp"
#include "game_input_state.hpp"
#include "imgui.h"
#include "input_manager.hpp"
#include "telemetry.hpp"
#include "wayland_hook_logic.hpp"
#include "x11_input_hooks.hpp"

#include <chrono>
#include <cstdarg>
#include <cstdlib>
#include <cstring>
#include <dlfcn.h>
#include <filesystem>
#include <linux/input.h>
#include <string>
#include <vector>

namespace fs = std::filesystem;
using namespace dolphin_hud;

TEST_CASE("Input Manager") {
  SUBCASE("Wayland Hook_DestroySurfaceKHR Display Preservation") {
    fs::path rroot = find_repo_root();
    if (!rroot.empty()) {
      std::string hooks_src = read_text_file(rroot / "src" / "layer" / "vulkan_hooks.cpp");
      size_t destroy_surface_pos = hooks_src.find("Hook_DestroySurfaceKHR");
      REQUIRE(destroy_surface_pos != std::string::npos);
      size_t destroy_surface_end = hooks_src.find("}", destroy_surface_pos);
      REQUIRE(destroy_surface_end != std::string::npos);
      std::string destroy_surface_body =
          hooks_src.substr(destroy_surface_pos, destroy_surface_end - destroy_surface_pos);

      bool no_detach_in_surface =
          (destroy_surface_body.find("detach_wayland_display") == std::string::npos);
      CHECK_MESSAGE(no_detach_in_surface,
                    "Hook_DestroySurfaceKHR must not call detach_wayland_display");

      size_t destroy_inst_pos = hooks_src.find("Hook_DestroyInstance");
      REQUIRE(destroy_inst_pos != std::string::npos);
      size_t destroy_inst_end = hooks_src.find("Hook_EnumeratePhysicalDevices", destroy_inst_pos);
      REQUIRE(destroy_inst_end != std::string::npos);
      std::string destroy_inst_body =
          hooks_src.substr(destroy_inst_pos, destroy_inst_end - destroy_inst_pos);
      bool detach_in_inst = (destroy_inst_body.find("detach_wayland_display") != std::string::npos);
      CHECK_MESSAGE(detach_in_inst, "Hook_DestroyInstance must call detach_wayland_display");
    }
  }

  SUBCASE("Conditional Grab: X11 Grab Suppressed When Wayland or Evdev Active") {
    ImGuiContext* prev_ctx = ImGui::GetCurrentContext();
    ImGuiContext* test_ctx = ImGui::CreateContext();
    ImGui::SetCurrentContext(test_ctx);
    ImGuiIO& io = ImGui::GetIO();
    io.IniFilename = nullptr;
    io.DisplaySize = ImVec2(1920.0f, 1080.0f);

    InputManager im;
    HudConfig cfg{};
    cfg.enabled = true;
    cfg.gui_open = false;

    // When Wayland display is attached, sync_grab_state must not activate X11 grab
    void* mock_display = reinterpret_cast<void*>(0x5678);
    im.attach_wayland_display(mock_display);
    REQUIRE(im.has_wayland_display());

    cfg.gui_open = true;
    im.sync_grab_state(io, cfg);
    CHECK_MESSAGE(!im.is_mouse_grabbed(),
                  "X11 grab not initiated when Wayland display is attached");

    cfg.gui_open = false;
    im.sync_grab_state(io, cfg);
    im.detach_wayland_display(mock_display);

    if (test_ctx) {
      ImGui::DestroyContext(test_ctx);
    }
    ImGui::SetCurrentContext(prev_ctx);
  }

  SUBCASE("Evdev Backend Non-Blocking Grab & Device Inspection") {
    EvdevBackend evdev;
    bool init_res = evdev.init();
    (void)init_res;  // Dependent on /dev/input permissions
    bool not_grabbed_initially = !evdev.is_mouse_grabbed();
    evdev.set_grab(false);
    bool still_not_grabbed = !evdev.is_mouse_grabbed();
    evdev.shutdown();
    bool empty_after_shutdown = evdev.devices().empty() && !evdev.is_mouse_grabbed();

    CHECK_MESSAGE(not_grabbed_initially, "17.1 EvdevBackend initially mouse not grabbed");
    CHECK_MESSAGE(still_not_grabbed,
                  "17.1 EvdevBackend mouse remains ungrabbed after set_grab(false)");
    CHECK_MESSAGE(empty_after_shutdown,
                  "17.1 EvdevBackend devices empty and not grabbed after shutdown");
  }

  SUBCASE("Wayland Backend Mock Attachment & State Tracking") {
    WaylandBackend wayland;
    bool init_res = wayland.init();
    (void)init_res;
    bool init_no_display = !wayland.has_display();
    void* mock_display = reinterpret_cast<void*>(0x5678);
    wayland.attach_display(mock_display);
    bool attached = wayland.has_display();
    wayland.detach_display(mock_display);
    bool detached = !wayland.has_display();
    wayland.shutdown();
    bool shutdown_ok = !wayland.has_display();

    CHECK_MESSAGE(init_no_display, "17.2 WaylandBackend initially has no display");
    CHECK_MESSAGE(attached, "17.2 WaylandBackend tracks attached display");
    CHECK_MESSAGE(detached, "17.2 WaylandBackend tracks detached display");
    CHECK_MESSAGE(shutdown_ok, "17.2 WaylandBackend shutdown clears display reference");

    // In-process Wayland display attachment on InputManager
    InputManager im;
    im.attach_wayland_display(mock_display);
    CHECK_MESSAGE(im.has_wayland_display(), "InputManager registers attached Wayland display");
    im.detach_wayland_display(mock_display);
    CHECK_MESSAGE(!im.has_wayland_display(), "InputManager clears detached Wayland display");
  }

  SUBCASE("X11 Backend Decoupled Worker & Idempotent Shutdown") {
    X11Backend xb;
    bool init_res = xb.init();
    (void)init_res;
    xb.shutdown();  // Must safely join worker thread without deadlock
    xb.shutdown();  // Idempotent shutdown check

    CHECK(!xb.is_grabbed());
  }

  SUBCASE("InputManager Hotkey Routing & Keybind Capture") {
    InputManager im;
    HudConfig cfg{};
    cfg.enabled = true;
    cfg.gui_open = false;
    cfg.hud_visible = true;
    cfg.bind_toggle_gui = Keybind{0, KEY_F12};
    cfg.bind_toggle_hud = Keybind{KEY_LEFTSHIFT, KEY_F11};

    // F12 toggles GUI
    im.handle_key_event(KEY_F12, true, cfg, 1920.0f, 1080.0f);
    bool f12_opened_gui = cfg.gui_open;
    im.handle_key_event(KEY_F12, false, cfg, 1920.0f, 1080.0f);
    CHECK_MESSAGE(f12_opened_gui, "F12 key press toggles in-game GUI open");

    // Escape closes GUI
    im.handle_key_event(KEY_ESC, true, cfg, 1920.0f, 1080.0f);
    bool esc_closed_gui = !cfg.gui_open;
    im.handle_key_event(KEY_ESC, false, cfg, 1920.0f, 1080.0f);
    CHECK_MESSAGE(esc_closed_gui, "Escape key press closes in-game GUI");

    // Shift+F11 combo toggles HUD visibility
    im.handle_key_event(KEY_LEFTSHIFT, true, cfg, 1920.0f, 1080.0f);
    im.handle_key_event(KEY_F11, true, cfg, 1920.0f, 1080.0f);
    im.handle_key_event(KEY_F11, false, cfg, 1920.0f, 1080.0f);
    im.handle_key_event(KEY_LEFTSHIFT, false, cfg, 1920.0f, 1080.0f);
    CHECK(!cfg.hud_visible);

    // 1-key capture
    im.start_keybind_capture(KeybindTarget::ToggleHud);
    CHECK_MESSAGE(im.is_capturing_keybind(), "Keybind capture active for ToggleHud");
    im.handle_key_event(KEY_F8, true, cfg, 1920.0f, 1080.0f);
    im.handle_key_event(KEY_F8, false, cfg, 1920.0f, 1080.0f);
    bool one_key_captured = (cfg.bind_toggle_hud == Keybind{0, KEY_F8});
    CHECK_MESSAGE(!im.is_capturing_keybind(), "1-key capture finished");
    CHECK_MESSAGE(one_key_captured, "1-key capture mapped KEY_F8 to ToggleHud");

    // 2-key capture
    im.start_keybind_capture(KeybindTarget::ToggleGui);
    CHECK_MESSAGE(im.is_capturing_keybind(), "Keybind capture active for ToggleGui");
    im.handle_key_event(KEY_LEFTALT, true, cfg, 1920.0f, 1080.0f);
    im.handle_key_event(KEY_B, true, cfg, 1920.0f, 1080.0f);
    im.handle_key_event(KEY_B, false, cfg, 1920.0f, 1080.0f);
    im.handle_key_event(KEY_LEFTALT, false, cfg, 1920.0f, 1080.0f);
    bool two_key_captured = (cfg.bind_toggle_gui == Keybind{KEY_LEFTALT, KEY_B});
    CHECK_MESSAGE(!im.is_capturing_keybind(), "2-key combo capture finished");
    CHECK_MESSAGE(two_key_captured, "2-key capture mapped LeftAlt+B to ToggleGui");

    // Cancel capture via KEY_ESC
    im.start_keybind_capture(KeybindTarget::ToggleHud);
    CHECK(im.is_capturing_keybind());
    im.handle_key_event(KEY_ESC, true, cfg, 1920.0f, 1080.0f);
    im.handle_key_event(KEY_ESC, false, cfg, 1920.0f, 1080.0f);
    CHECK(!im.is_capturing_keybind());
    CHECK(cfg.bind_toggle_hud == Keybind{0, KEY_F8});

    // Rising-edge deduplication: duplicate down=true while key is held must NOT immediately
    // toggle HUD back off
    cfg.bind_toggle_hud = Keybind{0, KEY_F11};
    cfg.hud_visible = true;
    im.handle_key_event(KEY_F11, true, cfg, 1920.0f, 1080.0f);
    CHECK_MESSAGE(!cfg.hud_visible, "First KEY_F11 down=true hides HUD");
    im.handle_key_event(KEY_F11, true, cfg, 1920.0f, 1080.0f);
    CHECK_MESSAGE(!cfg.hud_visible, "Duplicate KEY_F11 down=true while held must not re-show HUD");
    im.handle_key_event(KEY_F11, false, cfg, 1920.0f, 1080.0f);
    CHECK_MESSAGE(!cfg.hud_visible, "KEY_F11 release keeps HUD hidden until next press");

    // Second distinct press re-shows HUD
    im.handle_key_event(KEY_F11, true, cfg, 1920.0f, 1080.0f);
    im.handle_key_event(KEY_F11, false, cfg, 1920.0f, 1080.0f);
    CHECK_MESSAGE(cfg.hud_visible, "Second distinct KEY_F11 press restores HUD");
  }

  SUBCASE("InputManager Mouse Isolation & Double-Cursor Safety") {
    fs::path so_path = dolphin_hud::test::find_libdolphin_hud_path();
    if (!so_path.empty()) {
      void* handle = dlopen(so_path.c_str(), RTLD_LAZY | RTLD_LOCAL);
      if (handle) {
        bool sym_poll = (dlsym(handle, "SDL_PollEvent") != nullptr);
        bool sym_peep = (dlsym(handle, "SDL_PeepEvents") != nullptr);
        bool sym_x11 = (dlsym(handle, "XNextEvent") != nullptr);
        bool sym_qptr = (dlsym(handle, "XQueryPointer") != nullptr);
        bool sym_wl_add = (dlsym(handle, "wl_proxy_add_listener") != nullptr);
        bool sym_wl_mf = (dlsym(handle, "wl_proxy_marshal_flags") != nullptr);
        bool sym_dlsym = (dlsym(handle, "dlsym") != nullptr);
        CHECK_MESSAGE(!sym_poll, "SDL_PollEvent not exported by libdolphin_hud.so");
        CHECK_MESSAGE(!sym_peep, "SDL_PeepEvents not exported by libdolphin_hud.so");
        CHECK_MESSAGE(sym_x11, "XNextEvent exported for LD_PRELOAD in-process input isolation");
        CHECK_MESSAGE(sym_qptr, "XQueryPointer exported for LD_PRELOAD in-process input isolation");
        CHECK_MESSAGE(sym_wl_add,
                      "wl_proxy_add_listener exported for LD_PRELOAD Wayland input isolation");
        CHECK_MESSAGE(sym_wl_mf,
                      "wl_proxy_marshal_flags exported for LD_PRELOAD Wayland input isolation");
        CHECK_MESSAGE(sym_dlsym, "dlsym exported for selective Wayland dlopen/dlsym hook");
        dlclose(handle);
      }
    }

    dolphin_hud::InputManager& im = dolphin_hud::get_input_manager();
    ImGuiContext* prev_ctx = ImGui::GetCurrentContext();
    ImGuiContext* test_ctx = ImGui::CreateContext();
    ImGui::SetCurrentContext(test_ctx);
    ImGuiIO& io = ImGui::GetIO();
    io.IniFilename = nullptr;
    io.DisplaySize = ImVec2(1920.0f, 1080.0f);
    io.DeltaTime = 1.0f / 60.0f;
    io.ConfigInputTrickleEventQueue = false;
    unsigned char* font_pixels = nullptr;
    int font_w = 0, font_h = 0;
    io.Fonts->GetTexDataAsRGBA32(&font_pixels, &font_w, &font_h);

    dolphin_hud::HudConfig test_cfg;
    test_cfg.enabled = true;

    // Reset baseline state from prior test suites
    test_cfg.gui_open = false;
    im.sync_grab_state(io, test_cfg);

    // GUI opened: verify double cursor protection!
    test_cfg.gui_open = true;
    im.sync_grab_state(io, test_cfg);
    bool double_cursor_prevented = (io.MouseDrawCursor == im.is_mouse_grabbed());
    CHECK_MESSAGE(double_cursor_prevented,
                  "io.MouseDrawCursor matches mouse grabbed state (double cursor prevented)");

    // Mouse motion forwarded
    im.handle_pointer_motion(800.0f, 600.0f, test_cfg, &io);
    bool motion_im_ok = (im.cursor_x() == 800.0f && im.cursor_y() == 600.0f);
    CHECK_MESSAGE(motion_im_ok, "InputManager cursor position updated to (800, 600)");

    // Mouse wheel forwarded
    im.handle_pointer_wheel(0.0f, 3.0f, test_cfg, &io);

    // Mouse button pressed
    im.handle_pointer_button(BTN_LEFT, true, test_cfg, &io);
    bool btn_down_im_ok = im.is_mouse_button_down(0);
    CHECK_MESSAGE(btn_down_im_ok, "Mouse button 0 is down in InputManager");

    // Run ImGui::NewFrame() to process queued events into Dear ImGui internal state
    ImGui::NewFrame();
    bool motion_imgui_ok = (io.MousePos.x == 800.0f && io.MousePos.y == 600.0f);
    bool wheel_imgui_ok = (io.MouseWheel == 3.0f);
    bool btn_imgui_ok = io.MouseDown[0];
    ImGui::EndFrame();

    CHECK_MESSAGE(motion_imgui_ok, "Dear ImGui MousePos matches forwarded pointer position");
    CHECK_MESSAGE(wheel_imgui_ok, "Dear ImGui MouseWheel matches forwarded wheel event");
    CHECK_MESSAGE(btn_imgui_ok, "Dear ImGui MouseDown[0] is true on mouse button click");

    // Close GUI while mouse button is still pressed: deferred ungrab
    test_cfg.gui_open = false;
    im.sync_grab_state(io, test_cfg);
    bool pending_ungrab_active = im.is_pending_ungrab();
    CHECK_MESSAGE(pending_ungrab_active, "Deferred ungrab active while mouse button is held");

    // Release mouse button: pending ungrab completes
    im.handle_pointer_button(BTN_LEFT, false, test_cfg, &io);
    bool fully_ungrabbed = !im.is_pending_ungrab();
    CHECK_MESSAGE(fully_ungrabbed, "Releasing mouse button completes deferred ungrab");

    test_cfg.gui_open = true;
    im.sync_grab_state(io, test_cfg);
    im.handle_pointer_motion(720.0f, 480.0f, test_cfg, &io);
    im.handle_pointer_button(BTN_LEFT, true, test_cfg, &io);
    im.handle_pointer_wheel(0.0f, 4.0f, test_cfg, &io);

    ImGui::NewFrame();
    bool direct_motion_ok = (io.MousePos.x == 720.0f && io.MousePos.y == 480.0f);
    bool direct_wheel_ok = (io.MouseWheel == 4.0f);
    bool direct_click_ok = io.MouseDown[0];
    ImGui::EndFrame();

    CHECK_MESSAGE(direct_motion_ok, "Direct pointer motion updated ImGui MousePos");
    CHECK_MESSAGE(direct_wheel_ok, "Direct wheel motion updated ImGui MouseWheel");
    CHECK_MESSAGE(direct_click_ok, "Direct click updated ImGui MouseDown[0]");

    // Clean up test context and state
    test_cfg.gui_open = false;
    im.sync_grab_state(io, test_cfg);
    im.handle_pointer_button(BTN_LEFT, false, test_cfg, &io);

    if (test_ctx) {
      ImGui::DestroyContext(test_ctx);
    }
    ImGui::SetCurrentContext(prev_ctx);
  }

  SUBCASE("Clean Architecture & Proton Input Documentation") {
    fs::path rroot = find_repo_root();
    bool im_queue_cleaned = rroot.empty();
    if (!rroot.empty()) {
      std::string im_hpp = read_text_file(rroot / "src" / "input" / "input_manager.hpp");
      im_queue_cleaned = (im_hpp.find("enqueue_intercepted_motion") == std::string::npos &&
                          im_hpp.find("pending_intercepted_inputs_") == std::string::npos);
    }
    CHECK_MESSAGE(im_queue_cleaned,
                  "11.1 InputManager removes redundant intercepted queue and dead mutexes");

    bool clean_version_script = rroot.empty();
    if (!rroot.empty()) {
      std::string ver_src = read_text_file(rroot / "manifest" / "libdolphin_hud.version");
      clean_version_script =
          (ver_src.find("SDL_") == std::string::npos &&
           ver_src.find("XNextEvent") != std::string::npos &&
           ver_src.find("XGetEventData") != std::string::npos &&
           ver_src.find("XQueryPointer") != std::string::npos &&
           ver_src.find("XWarpPointer") != std::string::npos &&
           ver_src.find("vkNegotiateLoaderLayerInterfaceVersion") != std::string::npos &&
           ver_src.find("glXSwapBuffers") != std::string::npos &&
           ver_src.find("eglSwapBuffers") != std::string::npos);
    }
    CHECK_MESSAGE(clean_version_script,
                  "11.2 Clean DSO version script with controlled Vulkan/GL/X11/XI2 exports only");

    bool launch_guidance_present = rroot.empty();
    if (!rroot.empty()) {
      std::string dolphin_hud_in = read_text_file(rroot / "scripts" / "dolphin-hud.in");
      std::string readme_en = read_text_file(rroot / "README.md");
      std::string readme_id = read_text_file(rroot / "README.id.md");
      launch_guidance_present =
          (dolphin_hud_in.find("dolphin-hud %command%") != std::string::npos &&
           dolphin_hud_in.find("Steam Launch Options for Proton & Native games") !=
               std::string::npos &&
           (readme_en.find("~/.local/bin/dolphin-hud %command%") != std::string::npos ||
            readme_en.find("LD_PRELOAD=$HOME/.local/lib/dolphin-hud/libdolphin_hud.so %command%") !=
                std::string::npos) &&
           readme_id.find("~/.local/bin/dolphin-hud %command%") != std::string::npos);
    }
    CHECK_MESSAGE(launch_guidance_present,
                  "11.3 Universal dolphin-hud wrapper and Steam Proton input isolation documented");
  }

  SUBCASE("Shared Game Input State, real_dlsym, & WaylandHookEventQueue") {
    clear_wayland_hook_events();
    WaylandHookEvent e1{WaylandHookEventType::Key, 10, 1, 0.0f, 0.0f};
    WaylandHookEvent e2{WaylandHookEventType::PointerMotion, 0, 0, 123.5f, 456.25f};
    WaylandHookEvent e3{WaylandHookEventType::RelativeMotion, 0, 0, -4.0f, 7.5f};
    CHECK(push_wayland_hook_event(e1));
    CHECK(push_wayland_hook_event(e2));
    CHECK(push_wayland_hook_event(e3));

    WaylandHookEvent out[4]{};
    const size_t n = drain_wayland_hook_events(out, 4);
    REQUIRE(n == 3);
    CHECK(out[0].type == WaylandHookEventType::Key);
    CHECK(out[0].code == 10);
    CHECK(out[0].state == 1);
    CHECK(out[1].type == WaylandHookEventType::PointerMotion);
    CHECK(out[1].x == doctest::Approx(123.5f));
    CHECK(out[1].y == doctest::Approx(456.25f));
    CHECK(out[2].type == WaylandHookEventType::RelativeMotion);
    CHECK(out[2].x == doctest::Approx(-4.0f));
    CHECK(out[2].y == doctest::Approx(7.5f));
    CHECK(drain_wayland_hook_events(out, 4) == 0);

    // Bounded drop-oldest ring buffer: 300 events pushed -> retains newest <= 256 ending at 299
    for (uint32_t i = 0; i < 300; ++i) {
      CHECK(push_wayland_hook_event({WaylandHookEventType::Key, i, 1, 0.0f, 0.0f}));
    }
    WaylandHookEvent overflow_buf[300]{};
    const size_t drained = drain_wayland_hook_events(overflow_buf, 300);
    CHECK(drained == 256);
    CHECK(overflow_buf[0].code == 44);
    CHECK(overflow_buf[drained - 1].code == 299);

    set_wayland_hook_active(true);
    set_wayland_pointer_constrained(true);
    set_wayland_cursor_hidden_by_hook(true);
    CHECK(is_wayland_hook_active());
    CHECK(is_wayland_pointer_constrained());
    CHECK(is_wayland_cursor_hidden_by_hook());
    set_wayland_hook_active(false);
    set_wayland_pointer_constrained(false);
    set_wayland_cursor_hidden_by_hook(false);
    CHECK(!is_wayland_hook_active());
    CHECK(!is_wayland_pointer_constrained());
    CHECK(!is_wayland_cursor_hidden_by_hook());

    init_real_dlsym();
    CHECK(real_dlsym(RTLD_DEFAULT, "printf") != nullptr);

    set_x11_game_input_suppressed(true);
    CHECK(is_game_input_suppressed());
    set_game_input_suppressed(false);
    CHECK(!is_x11_game_input_suppressed());
  }

  SUBCASE("Wayland Hook Logic: Signature Parse, Version Bounds, & Press/Release Tracking") {
    auto parse_helper = [](const char* sig, wl_hook::WlArgument* args, size_t max_args,
                           size_t* out_count, ...) -> bool {
      va_list ap;
      va_start(ap, out_count);
      bool ok = wl_hook::parse_wl_signature_args(sig, ap, args, max_args, out_count);
      va_end(ap);
      return ok;
    };

    wl_hook::WlArgument args[wl_hook::kWlClosureMaxArgs]{};
    size_t count = 0;

    // "usun" (wl_registry.bind)
    REQUIRE(parse_helper("usun", args, wl_hook::kWlClosureMaxArgs, &count, uint32_t{7}, "wl_seat",
                         uint32_t{5}, static_cast<void*>(nullptr)));
    CHECK(count == 4);
    CHECK(args[0].u == 7u);
    CHECK(std::strcmp(args[1].s, "wl_seat") == 0);
    CHECK(args[2].u == 5u);
    CHECK(args[3].n == 0u);

    // "2u?o" (version prefix + nullable object)
    int dummy_surface = 99;
    REQUIRE(parse_helper("2u?o", args, wl_hook::kWlClosureMaxArgs, &count, uint32_t{42},
                         &dummy_surface));
    CHECK(count == 2);
    CHECK(args[0].u == 42u);
    CHECK(args[1].o == &dummy_surface);

    // "ouii" and "noouu"
    REQUIRE(parse_helper("ouii", args, wl_hook::kWlClosureMaxArgs, &count, &dummy_surface,
                         uint32_t{9}, int32_t{-3}, int32_t{12}));
    CHECK(count == 4);
    CHECK(args[0].o == &dummy_surface);
    CHECK(args[1].u == 9u);
    CHECK(args[2].i == -3);
    CHECK(args[3].i == 12);

    REQUIRE(parse_helper("noouu", args, wl_hook::kWlClosureMaxArgs, &count,
                         static_cast<void*>(nullptr), &dummy_surface, &dummy_surface, uint32_t{0},
                         uint32_t{2}));
    CHECK(count == 5);
    CHECK(args[0].n == 0u);
    CHECK(args[4].u == 2u);

    // Invalid / overflow signatures
    CHECK(!parse_helper(nullptr, args, wl_hook::kWlClosureMaxArgs, &count));
    CHECK(!parse_helper("iz", args, wl_hook::kWlClosureMaxArgs, &count, int32_t{1}, int32_t{2}));
    CHECK(!parse_helper("iiiiiiiiiiiiiiiiiiiii", args, wl_hook::kWlClosureMaxArgs, &count));

    // Review Focus #1: exact version-gated listener slot bounds
    CHECK(wl_hook::wl_pointer_slot_count(1, 11) == 5);
    CHECK(wl_hook::wl_pointer_slot_count(4, 11) == 5);
    CHECK(wl_hook::wl_pointer_slot_count(5, 11) == 9);
    CHECK(wl_hook::wl_pointer_slot_count(7, 11) == 9);
    CHECK(wl_hook::wl_pointer_slot_count(8, 11) == 10);
    CHECK(wl_hook::wl_pointer_slot_count(9, 11) == 11);
    CHECK(wl_hook::wl_pointer_slot_count(10, 12) == 11);
    CHECK(wl_hook::wl_pointer_slot_count(11, 12) == 12);
    CHECK(wl_hook::wl_pointer_slot_count(11, 11) == 11);
    CHECK(wl_hook::wl_pointer_slot_count(9, 6) == 6);
    CHECK(wl_hook::wl_pointer_slot_count(1, -1) == 0);

    CHECK(wl_hook::wl_keyboard_slot_count(1, 6) == 5);
    CHECK(wl_hook::wl_keyboard_slot_count(3, 6) == 5);
    CHECK(wl_hook::wl_keyboard_slot_count(4, 6) == 6);
    CHECK(wl_hook::wl_keyboard_slot_count(4, 5) == 5);

    // Intercepted Wayland symbol list (exact 10 wl_proxy_* symbols)
    const char* intercepted[] = {
        "wl_proxy_add_listener",
        "wl_proxy_marshal_flags",
        "wl_proxy_marshal_array_flags",
        "wl_proxy_marshal",
        "wl_proxy_marshal_array",
        "wl_proxy_marshal_constructor",
        "wl_proxy_marshal_constructor_versioned",
        "wl_proxy_marshal_array_constructor",
        "wl_proxy_marshal_array_constructor_versioned",
        "wl_proxy_destroy",
    };
    for (const char* sym : intercepted) {
      CHECK(wl_hook::is_wayland_intercepted_symbol(sym));
    }
    CHECK(!wl_hook::is_wayland_intercepted_symbol("wl_display_connect"));
    CHECK(!wl_hook::is_wayland_intercepted_symbol("wl_proxy_get_version"));
    CHECK(!wl_hook::is_wayland_intercepted_symbol("XNextEvent"));
    CHECK(!wl_hook::is_wayland_intercepted_symbol(""));
    CHECK(!wl_hook::is_wayland_intercepted_symbol(nullptr));

    // Review Focus #4: press-before-suppress vs new press/release during suppress
    wl_hook::SuppressStateTracker tracker;
    CHECK(tracker.should_forward_key(KEY_W, 1, false));
    CHECK(tracker.should_forward_button(BTN_LEFT, 1, false));

    CHECK(!tracker.should_forward_key(KEY_A, 1, true));
    CHECK(!tracker.should_forward_key(KEY_A, 2, true));
    CHECK(!tracker.should_forward_key(KEY_A, 0, true));
    CHECK(tracker.should_forward_key(KEY_W, 0, true));
    CHECK(!tracker.should_forward_key(KEY_W, 0, true));

    CHECK(tracker.should_forward_button(BTN_LEFT, 0, true));
    CHECK(!tracker.should_forward_button(BTN_LEFT, 0, true));
    CHECK(!tracker.should_forward_button(BTN_RIGHT, 1, true));
    CHECK(!tracker.should_forward_button(BTN_RIGHT, 0, true));

    // Wheel deduplication
    wl_hook::WheelDedup dedup;
    CHECK(dedup.should_emit(1000, 0, 1));
    CHECK(!dedup.should_emit(1000, 0, 1));
    CHECK(dedup.should_emit(1000, 0, -1));
    CHECK(dedup.should_emit(1001, 0, -1));
  }

  SUBCASE("InputManager Wayland Hook Queue Drain, Confined RelativeMotion, & Double-Cursor") {
    ImGuiContext* prev_ctx = ImGui::GetCurrentContext();
    ImGuiContext* test_ctx = ImGui::CreateContext();
    ImGui::SetCurrentContext(test_ctx);
    ImGuiIO& io = ImGui::GetIO();
    io.IniFilename = nullptr;
    io.DisplaySize = ImVec2(1920.0f, 1080.0f);
    io.DeltaTime = 1.0f / 60.0f;
    io.ConfigInputTrickleEventQueue = false;
    unsigned char* font_pixels = nullptr;
    int font_w = 0, font_h = 0;
    io.Fonts->GetTexDataAsRGBA32(&font_pixels, &font_w, &font_h);

    InputManager im;
    HudConfig cfg{};
    cfg.enabled = true;
    cfg.gui_open = false;
    cfg.bind_toggle_gui = Keybind{0, KEY_F12};

    clear_wayland_hook_events();
    set_wayland_hook_active(true);
    set_wayland_pointer_constrained(false);
    set_wayland_cursor_hidden_by_hook(false);

    // Attach mock Wayland display to ensure WaylandBackend::poll is skipped while hook is active.
    im.attach_wayland_display(reinterpret_cast<void*>(0x5678));

    // Pressing F12 through WaylandHookEventQueue toggles GUI open and enables suppression.
    push_wayland_hook_event({WaylandHookEventType::Key, KEY_F12, 1, 0.0f, 0.0f});
    push_wayland_hook_event({WaylandHookEventType::Key, KEY_F12, 0, 0.0f, 0.0f});
    im.update_for_frame(io, cfg, 1920.0f, 1080.0f);
    CHECK(cfg.gui_open);
    CHECK(is_game_input_suppressed());

    // Review Focus #5: confined pointer ignores clamped motion and integrates relative_motion.
    set_wayland_pointer_constrained(true);
    set_wayland_cursor_hidden_by_hook(true);
    im.set_cursor_pos(960.0f, 540.0f);
    push_wayland_hook_event({WaylandHookEventType::PointerConfinedChanged, 0, 1, 0.0f, 0.0f});
    push_wayland_hook_event({WaylandHookEventType::PointerMotion, 0, 0, 1.0f, 1.0f});
    push_wayland_hook_event({WaylandHookEventType::RelativeMotion, 0, 0, 200.0f, -100.0f});
    push_wayland_hook_event({WaylandHookEventType::PointerButton, BTN_LEFT, 1, 0.0f, 0.0f});
    push_wayland_hook_event({WaylandHookEventType::PointerAxis, 0, 0, 0.0f, 2.0f});
    im.update_for_frame(io, cfg, 1920.0f, 1080.0f);

    CHECK(im.cursor_x() == doctest::Approx(1160.0f));
    CHECK(im.cursor_y() == doctest::Approx(440.0f));
    CHECK(im.is_mouse_button_down(0));
    CHECK(io.MouseDrawCursor);

    // Extreme delta clamps cleanly to [0, display_width] x [0, display_height].
    push_wayland_hook_event({WaylandHookEventType::RelativeMotion, 0, 0, 5000.0f, -5000.0f});
    im.update_for_frame(io, cfg, 1920.0f, 1080.0f);
    CHECK(im.cursor_x() == doctest::Approx(1920.0f));
    CHECK(im.cursor_y() == doctest::Approx(0.0f));

    // Clean teardown
    push_wayland_hook_event({WaylandHookEventType::PointerButton, BTN_LEFT, 0, 0.0f, 0.0f});
    cfg.gui_open = false;
    im.update_for_frame(io, cfg, 1920.0f, 1080.0f);
    CHECK(!is_game_input_suppressed());

    // Regression: Alt+Tab on Wayland can drop KEY_LEFTALT release on wl_keyboard.leave, causing
    // bare INSERT (bind_toggle_gui={0,110}) to mis-fire as Alt+INSERT (bind_toggle_hud={56,110}).
    cfg.bind_toggle_gui = Keybind{0, KEY_INSERT};
    cfg.bind_toggle_hud = Keybind{KEY_LEFTALT, KEY_INSERT};
    cfg.hud_visible = true;
    cfg.gui_open = false;

    // Case A: KeyboardLeave clears stuck KEY_LEFTALT
    push_wayland_hook_event({WaylandHookEventType::Key, KEY_LEFTALT, 1, 0.0f, 0.0f});
    push_wayland_hook_event({WaylandHookEventType::KeyboardLeave, 0, 0, 0.0f, 0.0f});
    push_wayland_hook_event({WaylandHookEventType::Key, KEY_INSERT, 1, 0.0f, 0.0f});
    push_wayland_hook_event({WaylandHookEventType::Key, KEY_INSERT, 0, 0.0f, 0.0f});
    im.update_for_frame(io, cfg, 1920.0f, 1080.0f);
    CHECK(cfg.gui_open);
    CHECK(cfg.hud_visible);

    // Case B: KeyboardModifiers(mods_depressed=0) clears stuck KEY_LEFTALT even without leave
    cfg.gui_open = false;
    im.update_for_frame(io, cfg, 1920.0f, 1080.0f);
    push_wayland_hook_event({WaylandHookEventType::Key, KEY_LEFTALT, 1, 0.0f, 0.0f});
    push_wayland_hook_event({WaylandHookEventType::KeyboardModifiers, 0, 0, 0.0f, 0.0f});
    push_wayland_hook_event({WaylandHookEventType::Key, KEY_INSERT, 1, 0.0f, 0.0f});
    push_wayland_hook_event({WaylandHookEventType::Key, KEY_INSERT, 0, 0.0f, 0.0f});
    im.update_for_frame(io, cfg, 1920.0f, 1080.0f);
    CHECK(cfg.gui_open);
    CHECK(cfg.hud_visible);

    // Case C: Real Alt+INSERT (mods_depressed != 0) still toggles HUD visibility cleanly
    cfg.gui_open = false;
    im.update_for_frame(io, cfg, 1920.0f, 1080.0f);
    push_wayland_hook_event({WaylandHookEventType::Key, KEY_LEFTALT, 1, 0.0f, 0.0f});
    push_wayland_hook_event({WaylandHookEventType::KeyboardModifiers, 8, 0, 0.0f, 0.0f});
    push_wayland_hook_event({WaylandHookEventType::Key, KEY_INSERT, 1, 0.0f, 0.0f});
    push_wayland_hook_event({WaylandHookEventType::Key, KEY_INSERT, 0, 0.0f, 0.0f});
    push_wayland_hook_event({WaylandHookEventType::Key, KEY_LEFTALT, 0, 0.0f, 0.0f});
    im.update_for_frame(io, cfg, 1920.0f, 1080.0f);
    CHECK(!cfg.gui_open);
    CHECK(!cfg.hud_visible);

    cfg.hud_visible = true;
    im.detach_wayland_display(reinterpret_cast<void*>(0x5678));
    set_wayland_hook_active(false);
    set_wayland_pointer_constrained(false);
    set_wayland_cursor_hidden_by_hook(false);
    clear_wayland_hook_events();

    if (test_ctx) {
      ImGui::DestroyContext(test_ctx);
    }
    ImGui::SetCurrentContext(prev_ctx);
  }
}
