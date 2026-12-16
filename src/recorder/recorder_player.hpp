#pragma once

#include <cstdint>

namespace dolphin_hud {

// Entrypoint for dedicated player worker process
// Called via: dolphin_hud_recorder_bin --player <shm_name> <socket_path> <video_file_path>
int run_player_worker(int argc, char** argv);

}  // namespace dolphin_hud
