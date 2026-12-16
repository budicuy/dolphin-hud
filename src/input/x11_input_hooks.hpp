#pragma once

namespace dolphin_hud {

// Controls whether in-process LD_PRELOAD X11/XI2 hooks suppress mouse/cursor events from reaching
// the game while the HUD configuration menu is open. Safe to call from any thread.
void set_x11_game_input_suppressed(bool suppressed) noexcept;
bool is_x11_game_input_suppressed() noexcept;

}  // namespace dolphin_hud
