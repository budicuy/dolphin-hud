#pragma once

namespace dolphin_hud {

// Controls whether in-process LD_PRELOAD X11/XI2 hooks suppress mouse/cursor events from reaching
// the game while the HUD configuration menu is open. Safe to call from any thread.
void set_x11_game_input_suppressed(bool suppressed) noexcept;
bool is_x11_game_input_suppressed() noexcept;
void add_x11_pending_wheel_y(int delta_notches) noexcept;
float consume_x11_pending_wheel_y() noexcept;

}  // namespace dolphin_hud
