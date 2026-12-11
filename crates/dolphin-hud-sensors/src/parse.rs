//! Pure `#![no_std]` byte-slice parsers for `/proc` and `/sys` files (zero heap allocations).

use crate::snapshot::MAX_CPU_CORES;
use dolphin_hud_sys::StackString;

/// Trims leading and trailing ASCII whitespace (` `, `\t`, `\r`, `\n`, `\0`).
#[inline]
pub fn trim_ascii(mut bytes: &[u8]) -> &[u8] {
    while let Some(&first) = bytes.first() {
        if matches!(first, b' ' | b'\t' | b'\r' | b'\n' | 0) {
            bytes = &bytes[1..];
        } else {
            break;
        }
    }
    while let Some(&last) = bytes.last() {
        if matches!(last, b' ' | b'\t' | b'\r' | b'\n' | 0) {
            bytes = &bytes[..bytes.len() - 1];
        } else {
            break;
        }
    }
    bytes
}

/// Parses an unsigned decimal integer from an ASCII byte slice.
pub fn parse_u64_ascii(bytes: &[u8]) -> Option<u64> {
    let s = trim_ascii(bytes);
    if s.is_empty() {
        return None;
    }
    let mut val = 0u64;
    for &b in s {
        if !b.is_ascii_digit() {
            return None;
        }
        val = val.checked_mul(10)?.checked_add(u64::from(b - b'0'))?;
    }
    Some(val)
}

/// Parses a signed decimal integer from an ASCII byte slice.
pub fn parse_i64_ascii(bytes: &[u8]) -> Option<i64> {
    let s = trim_ascii(bytes);
    if s.is_empty() {
        return None;
    }
    let (neg, digits) = if s[0] == b'-' {
        (true, &s[1..])
    } else if s[0] == b'+' {
        (false, &s[1..])
    } else {
        (false, s)
    };
    let mag = parse_u64_ascii(digits)?;
    if neg {
        if mag == (i64::MAX as u64) + 1 {
            Some(i64::MIN)
        } else if mag <= i64::MAX as u64 {
            Some(-(mag as i64))
        } else {
            None
        }
    } else if mag <= i64::MAX as u64 {
        Some(mag as i64)
    } else {
        None
    }
}

/// Parses a hexadecimal `u32` (with optional `0x`/`0X` prefix).
pub fn parse_hex_u32(bytes: &[u8]) -> Option<u32> {
    let mut s = trim_ascii(bytes);
    if s.len() >= 2 && s[0] == b'0' && (s[1] == b'x' || s[1] == b'X') {
        s = &s[2..];
    }
    if s.is_empty() {
        return None;
    }
    let mut val = 0u32;
    for &b in s {
        let d = match b {
            b'0'..=b'9' => u32::from(b - b'0'),
            b'a'..=b'f' => u32::from(b - b'a' + 10),
            b'A'..=b'F' => u32::from(b - b'A' + 10),
            _ => return None,
        };
        val = val.checked_mul(16)?.checked_add(d)?;
    }
    Some(val)
}

/// Parses a simple decimal floating-point number (e.g. `12.34`, `-0.5`) from ASCII bytes.
pub fn parse_f32_ascii(bytes: &[u8]) -> Option<f32> {
    let s = trim_ascii(bytes);
    if s.is_empty() {
        return None;
    }
    let (neg, rest) = if s[0] == b'-' {
        (true, &s[1..])
    } else if s[0] == b'+' {
        (false, &s[1..])
    } else {
        (false, s)
    };
    if rest.is_empty() {
        return None;
    }

    let mut int_part: f64 = 0.0;
    let mut frac_part: f64 = 0.0;
    let mut frac_scale: f64 = 1.0;
    let mut seen_dot = false;
    let mut seen_digit = false;

    for &b in rest {
        if b.is_ascii_digit() {
            seen_digit = true;
            let d = f64::from(b - b'0');
            if seen_dot {
                frac_scale *= 10.0;
                frac_part += d / frac_scale;
            } else {
                int_part = int_part * 10.0 + d;
            }
        } else if b == b'.' && !seen_dot {
            seen_dot = true;
        } else {
            return None;
        }
    }

    if !seen_digit {
        return None;
    }
    let v = (int_part + frac_part) as f32;
    Some(if neg { -v } else { v })
}

/// Returns the next whitespace-delimited token from `*cursor`, advancing it.
#[inline]
fn next_ws_token<'a>(cursor: &mut &'a [u8]) -> Option<&'a [u8]> {
    let mut s = *cursor;
    while let Some(&b) = s.first() {
        if matches!(b, b' ' | b'\t' | b'\r') {
            s = &s[1..];
        } else {
            break;
        }
    }
    if s.is_empty() {
        *cursor = s;
        return None;
    }
    let mut end = 0usize;
    while end < s.len() && !matches!(s[end], b' ' | b'\t' | b'\r') {
        end += 1;
    }
    let tok = &s[..end];
    *cursor = &s[end..];
    Some(tok)
}

/// Parsed CPU jiffy counters from `/proc/stat`.
#[derive(Debug, Clone, Copy)]
pub struct ProcStatSample {
    /// Index 0 = aggregate `cpu`, indices `1..=64` = `cpu0..cpu63`.
    pub total: [u64; MAX_CPU_CORES + 1],
    /// Index 0 = aggregate idle+iowait, indices `1..=64` = per-core idle+iowait.
    pub idle: [u64; MAX_CPU_CORES + 1],
    pub core_count: u8,
}

impl ProcStatSample {
    pub const fn empty() -> Self {
        Self {
            total: [0; MAX_CPU_CORES + 1],
            idle: [0; MAX_CPU_CORES + 1],
            core_count: 0,
        }
    }
}

/// Parses aggregate and per-core CPU counters from `/proc/stat`.
pub fn parse_proc_stat(data: &[u8]) -> ProcStatSample {
    let mut out = ProcStatSample::empty();
    for line in data.split(|&b| b == b'\n') {
        if !line.starts_with(b"cpu") {
            continue;
        }
        let mut cursor = line;
        let Some(label) = next_ws_token(&mut cursor) else {
            continue;
        };
        let slot = if label == b"cpu" {
            0usize
        } else if label.len() > 3 {
            let Some(core_idx) = parse_u64_ascii(&label[3..]) else {
                continue;
            };
            let idx = core_idx as usize;
            if idx >= MAX_CPU_CORES {
                continue;
            }
            let count = (idx + 1) as u8;
            if count > out.core_count {
                out.core_count = count;
            }
            idx + 1
        } else {
            continue;
        };

        let mut total = 0u64;
        let mut idle = 0u64;
        let mut field = 0usize;
        while let Some(tok) = next_ws_token(&mut cursor) {
            if field >= 8 {
                break;
            }
            if let Some(v) = parse_u64_ascii(tok) {
                total = total.saturating_add(v);
                if field == 3 || field == 4 {
                    // idle + iowait
                    idle = idle.saturating_add(v);
                }
            }
            field += 1;
        }
        out.total[slot] = total;
        out.idle[slot] = idle;
    }
    out
}

/// Parsed memory counters (in KiB) from `/proc/meminfo`.
#[derive(Debug, Clone, Copy, Default)]
pub struct MemInfoSample {
    pub total_kb: u64,
    pub available_kb: u64,
    pub free_kb: u64,
    pub buffers_kb: u64,
    pub cached_kb: u64,
    pub swap_total_kb: u64,
    pub swap_free_kb: u64,
    pub has_available: bool,
}

/// Parses key fields from `/proc/meminfo`.
pub fn parse_meminfo(data: &[u8]) -> MemInfoSample {
    let mut out = MemInfoSample::default();
    for line in data.split(|&b| b == b'\n') {
        let Some(colon) = line.iter().position(|&b| b == b':') else {
            continue;
        };
        let key = &line[..colon];
        let mut rest = &line[colon + 1..];
        let Some(val_tok) = next_ws_token(&mut rest) else {
            continue;
        };
        let Some(val) = parse_u64_ascii(val_tok) else {
            continue;
        };
        match key {
            b"MemTotal" => out.total_kb = val,
            b"MemAvailable" => {
                out.available_kb = val;
                out.has_available = true;
            }
            b"MemFree" => out.free_kb = val,
            b"Buffers" => out.buffers_kb = val,
            b"Cached" => out.cached_kb = val,
            b"SwapTotal" => out.swap_total_kb = val,
            b"SwapFree" => out.swap_free_kb = val,
            _ => {}
        }
    }
    out
}

/// Parses the 2nd field (RSS in pages) from `/proc/self/statm`.
pub fn parse_statm_rss_pages(data: &[u8]) -> Option<u64> {
    let mut cursor = data;
    let _size = next_ws_token(&mut cursor)?;
    let rss = next_ws_token(&mut cursor)?;
    parse_u64_ascii(rss)
}

/// Parses `some avg10=<f32>` from `/proc/pressure/memory`.
pub fn parse_mem_psi_some_avg10(data: &[u8]) -> Option<f32> {
    for line in data.split(|&b| b == b'\n') {
        let mut cursor = line;
        let Some(kind) = next_ws_token(&mut cursor) else {
            continue;
        };
        if kind != b"some" {
            continue;
        }
        while let Some(tok) = next_ws_token(&mut cursor) {
            if let Some(val) = tok.strip_prefix(b"avg10=") {
                return parse_f32_ascii(val);
            }
        }
    }
    None
}

/// Returns true if a `/proc/diskstats` device name is a physical whole-disk device.
fn is_whole_disk_device(name: &[u8]) -> bool {
    if name.is_empty()
        || name.starts_with(b"loop")
        || name.starts_with(b"ram")
        || name.starts_with(b"dm-")
        || name.starts_with(b"sr")
        || name.starts_with(b"zram")
    {
        return false;
    }
    if let Some(rest) = name.strip_prefix(b"nvme") {
        // Whole NVMe namespace: nvme0n1 (contains 'n', does NOT contain 'p' after 'n')
        return !rest.contains(&b'p');
    }
    if let Some(rest) = name.strip_prefix(b"mmcblk") {
        return !rest.contains(&b'p');
    }
    if name.starts_with(b"sd") || name.starts_with(b"vd") || name.starts_with(b"hd") {
        // Whole SATA/virtio disk ends in ASCII letter (sda, vda), partitions end in digit (sda1)
        return name.last().is_some_and(u8::is_ascii_alphabetic);
    }
    false
}

/// Aggregate sector read/write counters from `/proc/diskstats`.
#[derive(Debug, Clone, Copy, Default)]
pub struct DiskStatsSample {
    pub read_sectors: u64,
    pub write_sectors: u64,
}

/// Parses `/proc/diskstats`, summing read/write sectors across whole-disk block devices.
pub fn parse_diskstats(data: &[u8]) -> DiskStatsSample {
    let mut out = DiskStatsSample::default();
    for line in data.split(|&b| b == b'\n') {
        let mut cursor = line;
        let _major = match next_ws_token(&mut cursor) {
            Some(t) => t,
            None => continue,
        };
        let _minor = match next_ws_token(&mut cursor) {
            Some(t) => t,
            None => continue,
        };
        let Some(dev_name) = next_ws_token(&mut cursor) else {
            continue;
        };
        if !is_whole_disk_device(dev_name) {
            continue;
        }
        // Fields after device name:
        // 0: reads_completed, 1: reads_merged, 2: sectors_read, 3: time_reading,
        // 4: writes_completed, 5: writes_merged, 6: sectors_written
        let mut sectors_read = 0u64;
        let mut sectors_written = 0u64;
        for idx in 0..7 {
            let Some(tok) = next_ws_token(&mut cursor) else {
                break;
            };
            if idx == 2 {
                sectors_read = parse_u64_ascii(tok).unwrap_or(0);
            } else if idx == 6 {
                sectors_written = parse_u64_ascii(tok).unwrap_or(0);
            }
        }
        out.read_sectors = out.read_sectors.saturating_add(sectors_read);
        out.write_sectors = out.write_sectors.saturating_add(sectors_written);
    }
    out
}

/// Aggregate RX/TX byte counters from `/proc/net/dev`.
#[derive(Debug, Clone, Copy, Default)]
pub struct NetDevSample {
    pub rx_bytes: u64,
    pub tx_bytes: u64,
}

/// Parses `/proc/net/dev`, summing RX and TX bytes across all non-loopback interfaces.
pub fn parse_net_dev(data: &[u8]) -> NetDevSample {
    let mut out = NetDevSample::default();
    for line in data.split(|&b| b == b'\n') {
        let Some(colon) = line.iter().position(|&b| b == b':') else {
            continue;
        };
        let iface = trim_ascii(&line[..colon]);
        if iface.is_empty() || iface == b"lo" {
            continue;
        }
        let mut cursor = &line[colon + 1..];
        let mut rx = 0u64;
        let mut tx = 0u64;
        for idx in 0..9 {
            let Some(tok) = next_ws_token(&mut cursor) else {
                break;
            };
            if idx == 0 {
                rx = parse_u64_ascii(tok).unwrap_or(0);
            } else if idx == 8 {
                tx = parse_u64_ascii(tok).unwrap_or(0);
            }
        }
        out.rx_bytes = out.rx_bytes.saturating_add(rx);
        out.tx_bytes = out.tx_bytes.saturating_add(tx);
    }
    out
}

/// Extracts the first `model name` line from `/proc/cpuinfo` into `out`.
pub fn parse_cpuinfo_model(data: &[u8], out: &mut StackString<48>) {
    out.clear();
    for line in data.split(|&b| b == b'\n') {
        if !line.starts_with(b"model name") {
            continue;
        }
        let Some(colon) = line.iter().position(|&b| b == b':') else {
            continue;
        };
        let raw = trim_ascii(&line[colon + 1..]);
        if let Ok(s) = core::str::from_utf8(raw) {
            // Collapse repeated spaces so long Intel/AMD model names fit nicely.
            let mut prev_space = false;
            for ch in s.chars() {
                if ch == ' ' || ch == '\t' {
                    if !prev_space {
                        let _ = out.push(' ');
                        prev_space = true;
                    }
                } else {
                    let _ = out.push(ch);
                    prev_space = false;
                }
            }
            return;
        }
    }
}

/// Formats UNIX epoch seconds as `HH:MM` (24-hour UTC) into `out`.
pub fn format_hhmm_from_epoch(epoch_sec: i64, out: &mut StackString<8>) {
    out.clear();
    let secs_in_day = epoch_sec.rem_euclid(86_400) as u32;
    let hours = (secs_in_day / 3600) % 24;
    let mins = (secs_in_day % 3600) / 60;
    let _ = out.push((b'0' + (hours / 10) as u8) as char);
    let _ = out.push((b'0' + (hours % 10) as u8) as char);
    let _ = out.push(':');
    let _ = out.push((b'0' + (mins / 10) as u8) as char);
    let _ = out.push((b'0' + (mins % 10) as u8) as char);
}
