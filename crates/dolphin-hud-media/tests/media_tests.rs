use dolphin_hud_core::{
    RecordAudioMode, RecordCaptureMode, RecordEncoderPref, RecordResolution, RecorderConfig,
    ScreenshotQuality,
};
use dolphin_hud_media::{
    MediaError, RecorderSession, STDERR_RING_CAP, StderrRing, adler32, crc32, encode_png_rgb24,
    locate_host_ffmpeg, probe_host_ffmpeg, sanitize_child_env, sanitize_env_entries,
    spawn_screenshot_save_to_path,
};
use dolphin_hud_sys::{MmapBuf, StackString, StackVec};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::Mutex;

static ENV_LOCK: Mutex<()> = Mutex::new(());

fn write_exec_script(path: &Path, body: &str) {
    fs::write(path, body).expect("write script");
    let mut perms = fs::metadata(path).expect("metadata").permissions();
    perms.set_mode(0o755);
    fs::set_permissions(path, perms).expect("chmod +x");
}

// ---------------------------------------------------------------------------
// Minimal RFC 1950 + RFC 1951 (stored + fixed-Huffman) PNG decoder for tests
// ---------------------------------------------------------------------------

struct BitReader<'a> {
    data: &'a [u8],
    byte_pos: usize,
    bit_pos: u8,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            byte_pos: 0,
            bit_pos: 0,
        }
    }

    fn read_bit(&mut self) -> u32 {
        assert!(self.byte_pos < self.data.len(), "unexpected EOF in deflate");
        let b = (self.data[self.byte_pos] >> self.bit_pos) & 1;
        self.bit_pos += 1;
        if self.bit_pos == 8 {
            self.bit_pos = 0;
            self.byte_pos += 1;
        }
        b as u32
    }

    fn read_bits_lsb(&mut self, n: u8) -> u32 {
        let mut v = 0u32;
        for i in 0..n {
            v |= self.read_bit() << i;
        }
        v
    }

    fn read_bits_msb(&mut self, n: u8) -> u32 {
        let mut v = 0u32;
        for _ in 0..n {
            v = (v << 1) | self.read_bit();
        }
        v
    }

    fn align_byte(&mut self) {
        if self.bit_pos != 0 {
            self.bit_pos = 0;
            self.byte_pos += 1;
        }
    }

    fn read_u16_le(&mut self) -> u16 {
        self.align_byte();
        let lo = self.data[self.byte_pos] as u16;
        let hi = self.data[self.byte_pos + 1] as u16;
        self.byte_pos += 2;
        lo | (hi << 8)
    }

    fn read_fixed_litlen(&mut self) -> u16 {
        let mut code = self.read_bits_msb(7);
        if code <= 0x17 {
            return (256 + code) as u16;
        }
        code = (code << 1) | self.read_bit();
        if (0x30..=0xBF).contains(&code) {
            return (code - 0x30) as u16;
        }
        if (0xC0..=0xC7).contains(&code) {
            return (280 + (code - 0xC0)) as u16;
        }
        code = (code << 1) | self.read_bit();
        assert!(
            (0x190..=0x1FF).contains(&code),
            "invalid fixed huffman code: {code:#x}"
        );
        (144 + (code - 0x190)) as u16
    }
}

fn inflate_zlib(zlib_data: &[u8]) -> Vec<u8> {
    assert!(zlib_data.len() >= 6, "zlib stream too short");
    let cmf = zlib_data[0];
    let flg = zlib_data[1];
    assert_eq!(cmf & 0x0F, 8, "expected deflate CM=8");
    assert_eq!(
        ((cmf as u16) * 256 + (flg as u16)) % 31,
        0,
        "invalid zlib header check"
    );
    assert_eq!(flg & 0x20, 0, "unexpected preset dictionary");

    let deflate_payload = &zlib_data[2..zlib_data.len() - 4];
    let stored_adler = u32::from_be_bytes([
        zlib_data[zlib_data.len() - 4],
        zlib_data[zlib_data.len() - 3],
        zlib_data[zlib_data.len() - 2],
        zlib_data[zlib_data.len() - 1],
    ]);

    const LEN_BASE: [u16; 29] = [
        3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115,
        131, 163, 195, 227, 258,
    ];
    const LEN_EXTRA: [u8; 29] = [
        0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
    ];
    const DIST_BASE: [u16; 30] = [
        1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
        2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
    ];
    const DIST_EXTRA: [u8; 30] = [
        0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12,
        13, 13,
    ];

    let mut br = BitReader::new(deflate_payload);
    let mut out = Vec::new();
    loop {
        let bfinal = br.read_bit();
        let btype = br.read_bits_lsb(2);
        match btype {
            0 => {
                let len = br.read_u16_le();
                let nlen = br.read_u16_le();
                assert_eq!(len, !nlen, "stored block LEN/NLEN mismatch");
                let end = br.byte_pos + len as usize;
                out.extend_from_slice(&br.data[br.byte_pos..end]);
                br.byte_pos = end;
            }
            1 => loop {
                let sym = br.read_fixed_litlen();
                if sym < 256 {
                    out.push(sym as u8);
                } else if sym == 256 {
                    break;
                } else {
                    let lidx = (sym - 257) as usize;
                    let length = LEN_BASE[lidx] as usize + br.read_bits_lsb(LEN_EXTRA[lidx]) as usize;
                    let dsym = br.read_bits_msb(5) as usize;
                    let dist = DIST_BASE[dsym] as usize + br.read_bits_lsb(DIST_EXTRA[dsym]) as usize;
                    assert!(dist >= 1 && dist <= out.len(), "invalid LZ77 distance");
                    for _ in 0..length {
                        let b = out[out.len() - dist];
                        out.push(b);
                    }
                }
            },
            other => panic!("unexpected deflate block type {other}"),
        }
        if bfinal == 1 {
            break;
        }
    }

    assert_eq!(
        adler32(&out),
        stored_adler,
        "zlib Adler-32 checksum mismatch"
    );
    out
}

fn decode_and_verify_png(png_bytes: &[u8]) -> (u32, u32, Vec<u8>) {
    const SIG: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];
    assert!(png_bytes.len() >= 8 + 12 * 3, "PNG file too short");
    assert_eq!(&png_bytes[..8], &SIG, "invalid PNG signature");

    let mut pos = 8usize;
    let mut width = 0u32;
    let mut height = 0u32;
    let mut saw_ihdr = false;
    let mut saw_iend = false;
    let mut idat = Vec::new();

    while pos < png_bytes.len() {
        assert!(pos + 12 <= png_bytes.len(), "truncated PNG chunk");
        let len = u32::from_be_bytes([
            png_bytes[pos],
            png_bytes[pos + 1],
            png_bytes[pos + 2],
            png_bytes[pos + 3],
        ]) as usize;
        let ctype = &png_bytes[pos + 4..pos + 8];
        let data_start = pos + 8;
        let data_end = data_start + len;
        assert!(data_end + 4 <= png_bytes.len(), "truncated PNG chunk payload");
        let crc_stored = u32::from_be_bytes([
            png_bytes[data_end],
            png_bytes[data_end + 1],
            png_bytes[data_end + 2],
            png_bytes[data_end + 3],
        ]);
        let crc_calc = crc32(&png_bytes[pos + 4..data_end]);
        assert_eq!(
            crc_calc,
            crc_stored,
            "CRC-32 mismatch on chunk {:?}",
            core::str::from_utf8(ctype)
        );

        let payload = &png_bytes[data_start..data_end];
        match ctype {
            b"IHDR" => {
                assert!(!saw_ihdr, "duplicate IHDR");
                assert_eq!(len, 13);
                width = u32::from_be_bytes([payload[0], payload[1], payload[2], payload[3]]);
                height = u32::from_be_bytes([payload[4], payload[5], payload[6], payload[7]]);
                assert_eq!(payload[8], 8, "bit depth must be 8");
                assert_eq!(payload[9], 2, "color type must be 2 (RGB24)");
                assert_eq!(payload[10], 0, "compression method must be 0");
                assert_eq!(payload[11], 0, "filter method must be 0");
                assert_eq!(payload[12], 0, "interlace method must be 0");
                saw_ihdr = true;
            }
            b"IDAT" => {
                assert!(saw_ihdr, "IDAT before IHDR");
                idat.extend_from_slice(payload);
            }
            b"IEND" => {
                assert_eq!(len, 0, "IEND must be empty");
                saw_iend = true;
            }
            _ => {}
        }
        pos = data_end + 4;
    }

    assert!(saw_ihdr, "missing IHDR");
    assert!(saw_iend, "missing IEND");
    assert!(!idat.is_empty(), "missing IDAT");

    let filtered = inflate_zlib(&idat);
    let stride = (width as usize) * 3;
    assert_eq!(
        filtered.len(),
        (height as usize) * (1 + stride),
        "filtered scanline byte count mismatch"
    );

    let mut rgb = Vec::with_capacity((height as usize) * stride);
    for y in 0..height as usize {
        let row = &filtered[y * (1 + stride)..(y + 1) * (1 + stride)];
        let filter = row[0];
        let src = &row[1..];
        match filter {
            0 => rgb.extend_from_slice(src),
            1 => {
                let row_start = rgb.len();
                for x in 0..stride {
                    let left = if x >= 3 { rgb[row_start + x - 3] } else { 0 };
                    rgb.push(src[x].wrapping_add(left));
                }
            }
            other => panic!("unexpected PNG filter type {other}"),
        }
    }

    (width, height, rgb)
}

// ---------------------------------------------------------------------------
// Required Test 1: PNG Encoder chunks, CRC32, Adler32, & Pixel Roundtrip
// ---------------------------------------------------------------------------

#[test]
fn test_nostd_png_encoder_valid_chunks_and_crc() {
    let dir = tempfile::tempdir().expect("tempdir");

    // 16x16 BGRA gradient
    let width = 16u32;
    let height = 16u32;
    let mut bgra = vec![0u8; (width * height * 4) as usize];
    let mut expected_rgb = Vec::with_capacity((width * height * 3) as usize);
    for y in 0..height {
        for x in 0..width {
            let r = (x * 16) as u8;
            let g = (y * 16) as u8;
            let b = ((x + y) * 8) as u8;
            let idx = ((y * width + x) * 4) as usize;
            bgra[idx] = b;
            bgra[idx + 1] = g;
            bgra[idx + 2] = r;
            bgra[idx + 3] = 255;
            expected_rgb.extend_from_slice(&[r, g, b]);
        }
    }

    for quality in [
        ScreenshotQuality::Fast,
        ScreenshotQuality::Balanced,
        ScreenshotQuality::High,
        ScreenshotQuality::ExtraHigh,
    ] {
        let out_path = dir
            .path()
            .join("nested")
            .join(format!("grad_{}.png", quality.as_str()));
        encode_png_rgb24(
            width,
            height,
            &bgra,
            true,
            quality,
            out_path.to_str().unwrap(),
        )
        .expect("encode_png_rgb24");

        let bytes = fs::read(&out_path).expect("read png");
        let (dw, dh, decoded_rgb) = decode_and_verify_png(&bytes);
        assert_eq!((dw, dh), (width, height));
        assert_eq!(decoded_rgb, expected_rgb, "pixel mismatch for {quality:?}");
    }

    // Larger 64x48 RGBA test with flat runs + gradients to stress LZ77 matches & multi-row Sub filter
    let w2 = 64u32;
    let h2 = 48u32;
    let mut rgba = vec![0u8; (w2 * h2 * 4) as usize];
    let mut expected_rgb2 = Vec::with_capacity((w2 * h2 * 3) as usize);
    for y in 0..h2 {
        for x in 0..w2 {
            let (r, g, b) = if y < 16 {
                (40u8, 120u8, 220u8) // long uniform run
            } else if y < 32 {
                (((x * 7) & 0xFF) as u8, ((y * 11) & 0xFF) as u8, ((x ^ y) * 5) as u8)
            } else {
                (((x * 37 + y * 53) & 0xFF) as u8, ((x * 97) & 0xFF) as u8, ((y * 131) & 0xFF) as u8)
            };
            let idx = ((y * w2 + x) * 4) as usize;
            rgba[idx] = r;
            rgba[idx + 1] = g;
            rgba[idx + 2] = b;
            rgba[idx + 3] = 255;
            expected_rgb2.extend_from_slice(&[r, g, b]);
        }
    }
    let out2 = dir.path().join("stress_rgba.png");
    encode_png_rgb24(
        w2,
        h2,
        &rgba,
        false,
        ScreenshotQuality::High,
        out2.to_str().unwrap(),
    )
    .expect("encode stress rgba");
    let bytes2 = fs::read(&out2).expect("read stress png");
    let (dw2, dh2, decoded_rgb2) = decode_and_verify_png(&bytes2);
    assert_eq!((dw2, dh2), (w2, h2));
    assert_eq!(decoded_rgb2, expected_rgb2);

    // Invalid dimension / short buffer error handling
    assert_eq!(
        encode_png_rgb24(0, 16, &bgra, true, ScreenshotQuality::Fast, out2.to_str().unwrap()),
        Err(MediaError::InvalidDimensions)
    );
    assert_eq!(
        encode_png_rgb24(16, 16, &bgra[..10], true, ScreenshotQuality::Fast, out2.to_str().unwrap()),
        Err(MediaError::InvalidBufferLength)
    );
}

#[test]
fn test_nostd_png_encoder_large_multiblock_and_multi_idat() {
    let dir = tempfile::tempdir().expect("tempdir");
    // 256x128 RGB24 = 98,432 filtered bytes (> 65,535 stored block limit & > 32,768 LZ77 window).
    let w = 256u32;
    let h = 128u32;
    let mut bgra = vec![0u8; (w * h * 4) as usize];
    let mut expected_rgb = Vec::with_capacity((w * h * 3) as usize);
    let mut state = 0x1234_5678u32;
    for y in 0..h {
        for x in 0..w {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let (r, g, b) = if (y / 8) % 2 == 0 {
                (((state >> 24) & 0xFF) as u8, ((state >> 16) & 0xFF) as u8, ((state >> 8) & 0xFF) as u8)
            } else {
                ((x & 0xFF) as u8, ((x + y) & 0xFF) as u8, 0xA5)
            };
            let idx = ((y * w + x) * 4) as usize;
            bgra[idx] = b;
            bgra[idx + 1] = g;
            bgra[idx + 2] = r;
            bgra[idx + 3] = 255;
            expected_rgb.extend_from_slice(&[r, g, b]);
        }
    }

    for quality in [ScreenshotQuality::Balanced, ScreenshotQuality::ExtraHigh] {
        let out = dir.path().join(format!("large_{}.png", quality.as_str()));
        encode_png_rgb24(w, h, &bgra, true, quality, out.to_str().unwrap()).expect("encode large");
        let bytes = fs::read(&out).expect("read large png");
        let (dw, dh, decoded) = decode_and_verify_png(&bytes);
        assert_eq!((dw, dh), (w, h));
        assert_eq!(decoded, expected_rgb, "large roundtrip mismatch for {quality:?}");
    }
}

// ---------------------------------------------------------------------------
// Required Test 2: Host FFmpeg Locate Priority & Child Env Sanitization
// ---------------------------------------------------------------------------

#[test]
fn test_locate_host_ffmpeg_priority_and_env_sanitization() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().expect("tempdir");

    let override_bin = dir.path().join("override-ffmpeg");
    let path_dir = dir.path().join("pathbin");
    fs::create_dir_all(&path_dir).expect("mkdir pathbin");
    let path_bin = path_dir.join("ffmpeg");
    write_exec_script(&override_bin, "#!/bin/sh\nexit 0\n");
    write_exec_script(&path_bin, "#!/bin/sh\nexit 0\n");

    let orig_override = std::env::var_os("DOLPHIN_HUD_FFMPEG_PATH");
    let orig_path = std::env::var_os("PATH");
    let orig_ld_preload = std::env::var_os("LD_PRELOAD");
    let orig_dhud = std::env::var_os("DOLPHIN_HUD");
    let orig_vk_layer = std::env::var_os("VK_LAYER_DOLPHIN_HUD_overlay");
    let orig_vk_inst = std::env::var_os("VK_INSTANCE_LAYERS");
    let orig_ld_lib = std::env::var_os("LD_LIBRARY_PATH");

    // SAFETY: Serialized by ENV_LOCK across tests in this binary.
    unsafe {
        std::env::set_var("DOLPHIN_HUD_FFMPEG_PATH", &override_bin);
        std::env::set_var("PATH", &path_dir);
        std::env::set_var("LD_PRELOAD", "/home/user/.local/share/dolphin-hud/libdolphin_hud.so");
        std::env::set_var("DOLPHIN_HUD", "1");
        std::env::set_var("VK_LAYER_DOLPHIN_HUD_overlay", "1");
        std::env::set_var(
            "VK_INSTANCE_LAYERS",
            "VK_LAYER_KHRONOS_validation:VK_LAYER_DOLPHIN_HUD_overlay:VK_LAYER_MESA_overlay",
        );
        std::env::set_var(
            "LD_LIBRARY_PATH",
            "/home/u/.steam/SteamLinuxRuntime_sniper/var/lib:/usr/lib/pressure-vessel/overrides/lib:/opt/custom/lib",
        );
    }

    // 1) DOLPHIN_HUD_FFMPEG_PATH wins over PATH
    let found = locate_host_ffmpeg().expect("locate override");
    assert_eq!(found.as_str(), override_bin.to_str().unwrap());

    // 2) Removing override falls back to $PATH
    unsafe {
        std::env::remove_var("DOLPHIN_HUD_FFMPEG_PATH");
    }
    let found_path = locate_host_ffmpeg().expect("locate from PATH");
    assert_eq!(found_path.as_str(), path_bin.to_str().unwrap());

    // 3) Child env sanitization
    let mut env_out = StackVec::<StackString<512>, 128>::new();
    sanitize_child_env(&mut env_out);

    let has_prefix = |prefix: &str| env_out.as_slice().iter().any(|s| s.as_str().starts_with(prefix));
    let get_val = |prefix: &str| {
        env_out
            .as_slice()
            .iter()
            .find_map(|s| s.as_str().strip_prefix(prefix))
    };

    assert!(!has_prefix("LD_PRELOAD="), "LD_PRELOAD must be stripped");
    assert!(
        !has_prefix("VK_LAYER_DOLPHIN_HUD_overlay="),
        "VK_LAYER_DOLPHIN_HUD_overlay must be stripped"
    );
    assert_eq!(
        get_val("DOLPHIN_HUD="),
        Some("0"),
        "DOLPHIN_HUD=0 must be set"
    );
    let dhud_count = env_out
        .as_slice()
        .iter()
        .filter(|s| s.as_str().starts_with("DOLPHIN_HUD="))
        .count();
    assert_eq!(dhud_count, 1, "exactly one DOLPHIN_HUD entry must be present");
    assert_eq!(
        get_val("VK_INSTANCE_LAYERS="),
        Some("VK_LAYER_KHRONOS_validation:VK_LAYER_MESA_overlay"),
        "VK_INSTANCE_LAYERS must strip only dolphin hud layer"
    );
    assert_eq!(
        get_val("LD_LIBRARY_PATH="),
        Some("/opt/custom/lib"),
        "SteamLinuxRuntime / pressure-vessel LD_LIBRARY_PATH segments must be stripped"
    );

    // Restore original env
    unsafe {
        match orig_override {
            Some(v) => std::env::set_var("DOLPHIN_HUD_FFMPEG_PATH", v),
            None => std::env::remove_var("DOLPHIN_HUD_FFMPEG_PATH"),
        }
        match orig_path {
            Some(v) => std::env::set_var("PATH", v),
            None => std::env::remove_var("PATH"),
        }
        match orig_ld_preload {
            Some(v) => std::env::set_var("LD_PRELOAD", v),
            None => std::env::remove_var("LD_PRELOAD"),
        }
        match orig_dhud {
            Some(v) => std::env::set_var("DOLPHIN_HUD", v),
            None => std::env::remove_var("DOLPHIN_HUD"),
        }
        match orig_vk_layer {
            Some(v) => std::env::set_var("VK_LAYER_DOLPHIN_HUD_overlay", v),
            None => std::env::remove_var("VK_LAYER_DOLPHIN_HUD_overlay"),
        }
        match orig_vk_inst {
            Some(v) => std::env::set_var("VK_INSTANCE_LAYERS", v),
            None => std::env::remove_var("VK_INSTANCE_LAYERS"),
        }
        match orig_ld_lib {
            Some(v) => std::env::set_var("LD_LIBRARY_PATH", v),
            None => std::env::remove_var("LD_LIBRARY_PATH"),
        }
    }
}

// ---------------------------------------------------------------------------
// Required Test 3: Recorder Audio Failure Retries Once Video-Only With Stderr
// ---------------------------------------------------------------------------

#[test]
fn test_recorder_audio_failure_retries_video_only_with_stderr() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().expect("tempdir");
    let fake_ffmpeg = dir.path().join("fake-ffmpeg");
    let log_file = dir.path().join("invocations.log");
    let videos_root = dir.path().join("videos");
    fs::create_dir_all(&videos_root).expect("mkdir videos");

    let script = format!(
        r#"#!/bin/sh
echo "ARGS:$*" >> "{log}"
for arg in "$@"; do
    if [ "$arg" = "-version" ]; then
        echo "ffmpeg version 7.1-mock Copyright (c) 2000-2025"
        exit 0
    fi
    if [ "$arg" = "-encoders" ]; then
        echo " V..... libx264              libx264 H.264"
        exit 0
    fi
    if [ "$arg" = "-demuxers" ]; then
        echo " D  pulse           Pulse audio input"
        exit 0
    fi
done
case " $* " in
    *" -f pulse "*)
        echo "pulse: Connection refused" >&2
        exit 1
        ;;
esac
cat > /dev/null
exit 0
"#,
        log = log_file.display()
    );
    write_exec_script(&fake_ffmpeg, &script);

    let orig_ffmpeg = std::env::var_os("DOLPHIN_HUD_FFMPEG_PATH");
    let orig_videos = std::env::var_os("XDG_VIDEOS_DIR");
    unsafe {
        std::env::set_var("DOLPHIN_HUD_FFMPEG_PATH", &fake_ffmpeg);
        std::env::set_var("XDG_VIDEOS_DIR", &videos_root);
    }

    let cfg = RecorderConfig {
        encoder: RecordEncoderPref::Libx264,
        audio_mode: RecordAudioMode::GameAudio,
        capture_mode: RecordCaptureMode::CleanGame,
        resolution: RecordResolution::Native,
        fps: 60,
        bitrate_kbps: 8_000,
    };

    let mut session = RecorderSession::start(&cfg, 32, 32, false)
        .expect("recorder should retry video-only and succeed");

    let frame = vec![0x7Fu8; 32 * 32 * 4];
    for _ in 0..4 {
        session.push_frame(&frame, 32, 32);
        std::thread::sleep(std::time::Duration::from_millis(15));
    }

    let mid_status = session.status();
    assert!(
        mid_status.audio_fallback_warn,
        "expected audio_fallback_warn=true after pulse failure"
    );
    assert!(
        mid_status.last_error.as_str().contains("pulse: Connection refused"),
        "expected captured stderr warning in last_error, got: {:?}",
        mid_status.last_error.as_str()
    );

    let mut stderr_buf = [0u8; STDERR_RING_CAP];
    let stderr_len = session.stderr_snapshot(&mut stderr_buf);
    let stderr_text = core::str::from_utf8(&stderr_buf[..stderr_len]).unwrap_or("");
    assert!(
        stderr_text.contains("pulse: Connection refused"),
        "expected full stderr ring to contain warning, got: {stderr_text:?}"
    );

    session.stop_and_join();

    let final_status = session.status();
    assert!(!final_status.recording);
    assert!(
        final_status.frames_written > 0,
        "expected frames written to video-only ffmpeg retry"
    );

    let invocations = fs::read_to_string(&log_file).expect("read invocation log");
    let rec_lines: Vec<&str> = invocations
        .lines()
        .filter(|l| l.contains("rawvideo"))
        .collect();
    assert_eq!(
        rec_lines.len(),
        2,
        "expected exactly 2 recording attempts (audio + video-only retry), got:\n{invocations}"
    );
    assert!(rec_lines[0].contains("-f pulse"));
    assert!(!rec_lines[1].contains("-f pulse"));

    unsafe {
        match orig_ffmpeg {
            Some(v) => std::env::set_var("DOLPHIN_HUD_FFMPEG_PATH", v),
            None => std::env::remove_var("DOLPHIN_HUD_FFMPEG_PATH"),
        }
        match orig_videos {
            Some(v) => std::env::set_var("XDG_VIDEOS_DIR", v),
            None => std::env::remove_var("XDG_VIDEOS_DIR"),
        }
    }
}

// ---------------------------------------------------------------------------
// Additional Coverage Tests: Probe, StderrRing, Dimension Split, Screenshot
// ---------------------------------------------------------------------------

#[test]
fn test_probe_host_ffmpeg_parses_version_encoders_and_demuxers() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().expect("tempdir");
    let fake_ffmpeg = dir.path().join("mock-probe-ffmpeg");
    write_exec_script(
        &fake_ffmpeg,
        r#"#!/bin/sh
for arg in "$@"; do
    case "$arg" in
        -version)
            echo "ffmpeg version 7.1.2-arch Copyright (c) 2000-2025 the FFmpeg developers"
            exit 0
            ;;
        -encoders)
            echo "Encoders:"
            echo " V..... h264_nvenc           NVIDIA NVENC H.264 encoder"
            echo " V..... hevc_nvenc           NVIDIA NVENC hevc encoder"
            echo " V..... h264_vaapi           H.264/AVC (VAAPI)"
            echo " V..... libx264              libx264 H.264 / AVC"
            exit 0
            ;;
        -demuxers)
            echo "File formats:"
            echo " D  pulse           Pulse audio input"
            exit 0
            ;;
    esac
done
exit 0
"#,
    );

    let orig = std::env::var_os("DOLPHIN_HUD_FFMPEG_PATH");
    unsafe {
        std::env::set_var("DOLPHIN_HUD_FFMPEG_PATH", &fake_ffmpeg);
    }

    let report = probe_host_ffmpeg();
    assert_eq!(
        report.bin_path.as_ref().map(|s| s.as_str()),
        Some(fake_ffmpeg.to_str().unwrap())
    );
    assert_eq!(report.version.as_str(), "7.1.2-arch");
    assert!(report.encoders.h264_nvenc);
    assert!(report.encoders.hevc_nvenc);
    assert!(report.encoders.h264_vaapi);
    assert!(!report.encoders.h264_vulkan);
    assert!(report.encoders.libx264);
    assert!(report.has_pulse_demuxer);

    unsafe {
        match orig {
            Some(v) => std::env::set_var("DOLPHIN_HUD_FFMPEG_PATH", v),
            None => std::env::remove_var("DOLPHIN_HUD_FFMPEG_PATH"),
        }
    }
}

#[test]
fn test_stderr_ring_wraps_at_4kb() {
    let mut ring = StderrRing::new();
    let chunk_a = [b'A'; 3000];
    let chunk_b = [b'B'; 2500];
    ring.push_bytes(&chunk_a);
    ring.push_bytes(&chunk_b);

    assert_eq!(ring.len(), STDERR_RING_CAP);
    let mut out = [0u8; STDERR_RING_CAP];
    let n = ring.copy_to(&mut out);
    assert_eq!(n, STDERR_RING_CAP);
    assert!(out[..STDERR_RING_CAP - 2500].iter().all(|&b| b == b'A'));
    assert!(out[STDERR_RING_CAP - 2500..].iter().all(|&b| b == b'B'));
}

#[test]
fn test_recorder_dimension_change_splits_segment() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().expect("tempdir");
    let fake_ffmpeg = dir.path().join("split-ffmpeg");
    let log_file = dir.path().join("split.log");
    let videos_root = dir.path().join("videos");
    fs::create_dir_all(&videos_root).expect("mkdir videos");

    let script = format!(
        r#"#!/bin/sh
echo "RUN:$*" >> "{log}"
cat > /dev/null
exit 0
"#,
        log = log_file.display()
    );
    write_exec_script(&fake_ffmpeg, &script);

    let orig_ffmpeg = std::env::var_os("DOLPHIN_HUD_FFMPEG_PATH");
    let orig_videos = std::env::var_os("XDG_VIDEOS_DIR");
    unsafe {
        std::env::set_var("DOLPHIN_HUD_FFMPEG_PATH", &fake_ffmpeg);
        std::env::set_var("XDG_VIDEOS_DIR", &videos_root);
    }

    let cfg = RecorderConfig {
        encoder: RecordEncoderPref::Libx264,
        audio_mode: RecordAudioMode::Off,
        capture_mode: RecordCaptureMode::CleanGame,
        resolution: RecordResolution::Native,
        fps: 60,
        bitrate_kbps: 8_000,
    };

    let mut session = RecorderSession::start(&cfg, 32, 32, false).expect("start");
    let f1 = vec![0x11u8; 32 * 32 * 4];
    session.push_frame(&f1, 32, 32);
    std::thread::sleep(std::time::Duration::from_millis(30));

    let f2 = vec![0x22u8; 64 * 32 * 4];
    session.push_frame(&f2, 64, 32);
    std::thread::sleep(std::time::Duration::from_millis(30));

    session.stop_and_join();

    let log = fs::read_to_string(&log_file).expect("read split log");
    let lines: Vec<&str> = log.lines().collect();
    assert_eq!(lines.len(), 2, "expected 2 segments on resize, got:\n{log}");
    assert!(lines[0].contains("32x32"));
    assert!(lines[1].contains("64x32"));
    assert!(lines[1].contains("_part2.mp4"));

    unsafe {
        match orig_ffmpeg {
            Some(v) => std::env::set_var("DOLPHIN_HUD_FFMPEG_PATH", v),
            None => std::env::remove_var("DOLPHIN_HUD_FFMPEG_PATH"),
        }
        match orig_videos {
            Some(v) => std::env::set_var("XDG_VIDEOS_DIR", v),
            None => std::env::remove_var("XDG_VIDEOS_DIR"),
        }
    }
}

#[test]
fn test_spawn_screenshot_save_writes_valid_png() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out_path = dir.path().join("shot.png");

    let w = 8u32;
    let h = 8u32;
    let mut buf = MmapBuf::alloc_zeroed((w * h * 4) as usize).expect("mmap");
    for (i, px) in buf.as_mut_slice().as_chunks_mut::<4>().0.iter_mut().enumerate() {
        px[0] = (i * 3) as u8;
        px[1] = (i * 5) as u8;
        px[2] = (i * 7) as u8;
        px[3] = 255;
    }

    let handle = spawn_screenshot_save_to_path(
        buf,
        w,
        h,
        true,
        ScreenshotQuality::Balanced,
        StackString::from_str_trunc(out_path.to_str().unwrap()),
    )
    .expect("spawn dhud_shot");
    handle.join();

    let bytes = fs::read(&out_path).expect("read shot.png");
    let (dw, dh, rgb) = decode_and_verify_png(&bytes);
    assert_eq!((dw, dh), (w, h));
    assert_eq!(rgb.len(), (w * h * 3) as usize);
    assert_eq!(&rgb[0..3], &[0, 0, 0]);
    assert_eq!(&rgb[3..6], &[7, 5, 3]);
}

#[test]
fn test_recorder_broken_pipe_mid_large_frame_survives_sigpipe() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().expect("tempdir");
    let fake_ffmpeg = dir.path().join("epipe-ffmpeg");
    let sigblk_file = dir.path().join("child_sigblk.txt");
    let videos_root = dir.path().join("videos");
    fs::create_dir_all(&videos_root).expect("mkdir videos");

    // Reads only 4 KiB from stdin (forcing EPIPE/SIGPIPE on a >1 MiB frame write), records its
    // own kernel SigBlk mask to prove SIGPIPE was unblocked in the child, then exits non-zero.
    let script = format!(
        r#"#!/bin/sh
grep '^SigBlk:' /proc/self/status > "{sigblk}" 2>/dev/null || true
dd bs=4096 count=1 of=/dev/null 2>/dev/null
echo "simulated encoder crash mid-frame" >&2
exit 1
"#,
        sigblk = sigblk_file.display()
    );
    write_exec_script(&fake_ffmpeg, &script);

    let orig_ffmpeg = std::env::var_os("DOLPHIN_HUD_FFMPEG_PATH");
    let orig_videos = std::env::var_os("XDG_VIDEOS_DIR");
    unsafe {
        std::env::set_var("DOLPHIN_HUD_FFMPEG_PATH", &fake_ffmpeg);
        std::env::set_var("XDG_VIDEOS_DIR", &videos_root);
    }

    let cfg = RecorderConfig {
        encoder: RecordEncoderPref::H264Vulkan,
        audio_mode: RecordAudioMode::Off,
        capture_mode: RecordCaptureMode::CleanGame,
        resolution: RecordResolution::Native,
        fps: 60,
        bitrate_kbps: 12_000,
    };

    // > 1 MiB BGRA frame (640 * 512 * 4 = 1,310,720 bytes > 1,048,576 pipe capacity).
    let w = 640u32;
    let h = 512u32;
    let big_frame = vec![0x5Au8; (w * h * 4) as usize];

    let mut session = RecorderSession::start(&cfg, w, h, false).expect("start");
    session.push_frame(&big_frame, w, h);
    std::thread::sleep(std::time::Duration::from_millis(40));
    session.push_frame(&big_frame, w, h);
    std::thread::sleep(std::time::Duration::from_millis(60));
    session.stop_and_join();

    let status = session.status();
    assert!(!status.recording);
    let mut stderr_buf = [0u8; STDERR_RING_CAP];
    let n = session.stderr_snapshot(&mut stderr_buf);
    let stderr_text = core::str::from_utf8(&stderr_buf[..n]).unwrap_or("");
    assert!(
        stderr_text.contains("simulated encoder crash mid-frame")
            || status.last_error.as_str().contains("simulated encoder crash mid-frame")
            || status.last_error.as_str().contains("pipe write failed"),
        "expected EPIPE/crash diagnostic, got last_error={:?}, stderr={:?}",
        status.last_error.as_str(),
        stderr_text
    );

    // Verify child inherited SIGPIPE (signal 13, bit 12 = 0x1000) unblocked.
    if let Ok(line) = fs::read_to_string(&sigblk_file)
        && let Some(hex) = line.split_whitespace().nth(1)
        && let Ok(mask) = u64::from_str_radix(hex, 16)
    {
        assert_eq!(
            mask & (1u64 << (13 - 1)),
            0,
            "child SigBlk should have SIGPIPE unblocked, got {line:?}"
        );
    }

    unsafe {
        match orig_ffmpeg {
            Some(v) => std::env::set_var("DOLPHIN_HUD_FFMPEG_PATH", v),
            None => std::env::remove_var("DOLPHIN_HUD_FFMPEG_PATH"),
        }
        match orig_videos {
            Some(v) => std::env::set_var("XDG_VIDEOS_DIR", v),
            None => std::env::remove_var("XDG_VIDEOS_DIR"),
        }
    }
}

#[test]
fn test_sanitize_env_truncates_overlong_path_at_colon_boundary() {
    let mut long_path = String::from("/usr/local/bin:/usr/bin:/bin");
    for i in 0..40 {
        long_path.push_str(&format!(":/opt/very/long/tool/directory/entry_{i:02}/bin"));
    }
    assert!(long_path.len() > 600);

    let mut out = StackVec::<StackString<512>, 128>::new();
    sanitize_env_entries([("PATH", long_path.as_str())], &mut out);

    let path_val = out
        .as_slice()
        .iter()
        .find_map(|s| s.as_str().strip_prefix("PATH="))
        .expect("overlong PATH must be truncated rather than dropped");
    assert!(path_val.len() <= 506);
    assert!(path_val.starts_with("/usr/local/bin:/usr/bin:/bin"));
    assert!(
        !path_val.ends_with(':'),
        "truncated PATH must end cleanly at a ':' boundary: {path_val:?}"
    );
    // Ensure the final retained segment was not cut mid-component.
    assert!(
        long_path.starts_with(path_val)
            && long_path.as_bytes().get(path_val.len()) == Some(&b':'),
        "PATH must be cut at an exact ':' separator"
    );
}
