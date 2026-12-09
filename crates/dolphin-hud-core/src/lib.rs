#![cfg_attr(not(test), no_std)]

pub mod config;
pub mod format;
pub mod frametime;
pub mod ini;
pub mod keybind;
pub mod math;
pub mod paths;

pub use config::{
    FontChoice, HudColors, HudConfig, HudOrientation, HudPosition, HudPreset, MetricType,
    RecordAudioMode, RecordCaptureMode, RecordEncoderPref, RecordResolution, RecorderConfig,
    ScreenshotQuality, pack_rgba8,
};
pub use frametime::{FRAMETIME_HISTORY_LEN, FRAMETIME_RING_CAP, FrameStats, FrametimeRing};
pub use ini::{
    load_config_from_disk, load_config_from_path, parse_config_ini, save_config_to_disk,
    save_config_to_path, serialize_config_ini,
};
pub use keybind::{
    KEY_ESC, KEY_F9, KEY_F10, KEY_F11, KEY_F12, KEY_SYSRQ, Keybind, MOD_ALT, MOD_CTRL, MOD_NONE,
    MOD_SHIFT, MOD_SUPER, evdev_key_name, format_keybind,
};
pub use paths::{
    config_file_path, pictures_dir, resolve_config_file_path, resolve_pictures_dir,
    resolve_videos_dir, videos_dir,
};
