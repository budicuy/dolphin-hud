//! Pure `#![no_std]` PNG RGB24 encoder (BGRA/RGBA -> RGB24, PNG Sub/None filter,
//! IEEE CRC-32, zlib Adler-32, and fixed-Huffman LZ77 / stored-block DEFLATE using lazy `MmapBuf`).

use crate::MediaError;
use dolphin_hud_core::ScreenshotQuality;
use dolphin_hud_sys::os::{
    RawFd, close_fd, mkdir_p, open_create_trunc, rename_path, unlink_path, write_all_fd,
};
use dolphin_hud_sys::{MmapBuf, StackString};

const PNG_SIGNATURE: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];
const IDAT_CHUNK_CAP: usize = 32_768;
const LZ77_MAX_DIST: usize = 32_768;
const HASH_BITS: usize = 13;
const HASH_BUCKETS: usize = 1 << HASH_BITS; // 8192 buckets * 2 u32s = 64 KiB
const HASH_TABLE_BYTES: usize = HASH_BUCKETS * 2 * core::mem::size_of::<u32>();

const fn make_crc32_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0u32;
    while i < 256 {
        let mut c = i;
        let mut k = 0;
        while k < 8 {
            if (c & 1) != 0 {
                c = 0xEDB8_8320 ^ (c >> 1);
            } else {
                c >>= 1;
            }
            k += 1;
        }
        table[i as usize] = c;
        i += 1;
    }
    table
}

static CRC32_TABLE: [u32; 256] = make_crc32_table();

/// Updates a running IEEE CRC-32 state (`state` starts at `0xFFFF_FFFF`).
#[inline]
fn crc32_update(mut state: u32, data: &[u8]) -> u32 {
    for &b in data {
        let idx = ((state ^ (b as u32)) & 0xFF) as usize;
        state = CRC32_TABLE[idx] ^ (state >> 8);
    }
    state
}

/// Computes the IEEE 802.3 CRC-32 checksum used by PNG chunks.
pub fn crc32(data: &[u8]) -> u32 {
    !crc32_update(0xFFFF_FFFF, data)
}

/// Computes the RFC 1950 zlib Adler-32 checksum.
pub fn adler32(data: &[u8]) -> u32 {
    const MOD_ADLER: u32 = 65_521;
    const NMAX: usize = 5_552;
    let mut s1: u32 = 1;
    let mut s2: u32 = 0;

    let mut offset = 0usize;
    while offset < data.len() {
        let end = (offset + NMAX).min(data.len());
        for &b in &data[offset..end] {
            s1 += b as u32;
            s2 += s1;
        }
        s1 %= MOD_ADLER;
        s2 %= MOD_ADLER;
        offset = end;
    }
    (s2 << 16) | s1
}

fn write_png_chunk(fd: RawFd, chunk_type: &[u8; 4], payload: &[u8]) -> bool {
    let Ok(len_u32) = u32::try_from(payload.len()) else {
        return false;
    };
    let len_be = len_u32.to_be_bytes();
    let crc = !crc32_update(crc32_update(0xFFFF_FFFF, chunk_type), payload);
    let crc_be = crc.to_be_bytes();

    write_all_fd(fd, &len_be)
        && write_all_fd(fd, chunk_type)
        && (payload.is_empty() || write_all_fd(fd, payload))
        && write_all_fd(fd, &crc_be)
}

struct IdatWriter<'a> {
    fd: RawFd,
    buf: &'a mut [u8],
    len: usize,
    failed: bool,
}

impl<'a> IdatWriter<'a> {
    fn new(fd: RawFd, buf: &'a mut [u8]) -> Self {
        Self {
            fd,
            buf,
            len: 0,
            failed: false,
        }
    }

    #[inline]
    fn push_byte(&mut self, b: u8) {
        if self.failed {
            return;
        }
        if self.len == self.buf.len() {
            self.flush();
            if self.failed {
                return;
            }
        }
        self.buf[self.len] = b;
        self.len += 1;
    }

    fn push_slice(&mut self, mut data: &[u8]) {
        while !data.is_empty() && !self.failed {
            let space = self.buf.len() - self.len;
            if space == 0 {
                self.flush();
                continue;
            }
            let take = space.min(data.len());
            self.buf[self.len..self.len + take].copy_from_slice(&data[..take]);
            self.len += take;
            data = &data[take..];
        }
    }

    fn flush(&mut self) {
        if self.failed || self.len == 0 {
            return;
        }
        if !write_png_chunk(self.fd, b"IDAT", &self.buf[..self.len]) {
            self.failed = true;
        }
        self.len = 0;
    }
}

struct BitWriter<'a, 'b> {
    out: &'a mut IdatWriter<'b>,
    acc: u64,
    bits: u8,
}

impl<'a, 'b> BitWriter<'a, 'b> {
    fn new(out: &'a mut IdatWriter<'b>) -> Self {
        Self {
            out,
            acc: 0,
            bits: 0,
        }
    }

    #[inline]
    fn write_bits_lsb(&mut self, val: u32, nbits: u8) {
        self.acc |= (val as u64) << self.bits;
        self.bits += nbits;
        while self.bits >= 8 {
            self.out.push_byte((self.acc & 0xFF) as u8);
            self.acc >>= 8;
            self.bits -= 8;
        }
    }

    fn finish_byte(&mut self) {
        if self.bits > 0 {
            self.out.push_byte((self.acc & 0xFF) as u8);
            self.acc = 0;
            self.bits = 0;
        }
    }
}

#[inline]
const fn reverse_bits(mut v: u32, nbits: u8) -> u32 {
    let mut out = 0u32;
    let mut i = 0u8;
    while i < nbits {
        out = (out << 1) | (v & 1);
        v >>= 1;
        i += 1;
    }
    out
}

const fn make_fixed_litlen_table() -> [(u16, u8); 286] {
    let mut tbl = [(0u16, 0u8); 286];
    let mut sym = 0usize;
    while sym <= 143 {
        let code = 0x30 + (sym as u32);
        tbl[sym] = (reverse_bits(code, 8) as u16, 8);
        sym += 1;
    }
    while sym <= 255 {
        let code = 0x190 + ((sym - 144) as u32);
        tbl[sym] = (reverse_bits(code, 9) as u16, 9);
        sym += 1;
    }
    while sym <= 279 {
        let code = (sym - 256) as u32;
        tbl[sym] = (reverse_bits(code, 7) as u16, 7);
        sym += 1;
    }
    while sym <= 285 {
        let code = 0xC0 + ((sym - 280) as u32);
        tbl[sym] = (reverse_bits(code, 8) as u16, 8);
        sym += 1;
    }
    tbl
}

const fn make_fixed_dist_table() -> [u8; 30] {
    let mut tbl = [0u8; 30];
    let mut sym = 0usize;
    while sym < 30 {
        tbl[sym] = reverse_bits(sym as u32, 5) as u8;
        sym += 1;
    }
    tbl
}

static FIXED_LITLEN: [(u16, u8); 286] = make_fixed_litlen_table();
static FIXED_DIST: [u8; 30] = make_fixed_dist_table();

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

#[inline]
fn encode_length(length: usize) -> (usize, u32, u8) {
    if length == 258 {
        return (285, 0, 0);
    }
    let len_u16 = length as u16;
    // Linear/binary scan over 28 entries (fast and branch-light).
    let mut lo = 0usize;
    let mut hi = 27usize;
    while lo < hi {
        let mid = (lo + hi + 1) >> 1;
        if LEN_BASE[mid] <= len_u16 {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let extra_val = (len_u16 - LEN_BASE[lo]) as u32;
    (257 + lo, extra_val, LEN_EXTRA[lo])
}

#[inline]
fn encode_distance(dist: usize) -> (usize, u32, u8) {
    let d_u16 = dist as u16;
    let mut lo = 0usize;
    let mut hi = 29usize;
    while lo < hi {
        let mid = (lo + hi + 1) >> 1;
        if DIST_BASE[mid] <= d_u16 {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let extra_val = (d_u16 - DIST_BASE[lo]) as u32;
    (lo, extra_val, DIST_EXTRA[lo])
}

#[inline]
fn hash3(b0: u8, b1: u8, b2: u8) -> usize {
    let v = (b0 as u32) | ((b1 as u32) << 8) | ((b2 as u32) << 16);
    ((v.wrapping_mul(0x1E35_A7BD)) >> (32 - HASH_BITS)) as usize
}

#[inline]
fn read_u32_le(buf: &[u8], idx: usize) -> u32 {
    let off = idx * 4;
    u32::from_ne_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}

#[inline]
fn write_u32_le(buf: &mut [u8], idx: usize, val: u32) {
    let off = idx * 4;
    buf[off..off + 4].copy_from_slice(&val.to_ne_bytes());
}

fn write_zlib_stored(src: &[u8], writer: &mut IdatWriter<'_>) {
    // Zlib header: CMF=0x78 (Deflate, 32K), FLG=0x01 (FLEVEL=0, valid FCHECK).
    writer.push_slice(&[0x78, 0x01]);
    let checksum = adler32(src);

    let mut pos = 0usize;
    while pos < src.len() {
        let take = (src.len() - pos).min(65_535);
        let is_final = pos + take == src.len();
        let header = if is_final { 0x01u8 } else { 0x00u8 };
        let len_u16 = take as u16;
        let nlen_u16 = !len_u16;
        writer.push_byte(header);
        writer.push_slice(&len_u16.to_le_bytes());
        writer.push_slice(&nlen_u16.to_le_bytes());
        writer.push_slice(&src[pos..pos + take]);
        pos += take;
    }

    writer.push_slice(&checksum.to_be_bytes());
    writer.flush();
}

fn write_zlib_fixed_lz77(
    src: &[u8],
    quality: ScreenshotQuality,
    hash_mem: &mut [u8],
    writer: &mut IdatWriter<'_>,
) {
    // Zlib header: CMF=0x78, FLG=0x9C (FLEVEL=2, valid FCHECK).
    writer.push_slice(&[0x78, 0x9C]);
    let checksum = adler32(src);

    let (max_len, probe_slots, max_insert_match) = match quality {
        ScreenshotQuality::Fast => (64usize, 1usize, 1usize),
        ScreenshotQuality::Balanced => (128usize, 2usize, 4usize),
        ScreenshotQuality::High | ScreenshotQuality::ExtraHigh => (258usize, 2usize, 16usize),
    };

    {
        let mut bw = BitWriter::new(writer);
        // BFINAL = 1 (bit 0), BTYPE = 01 fixed Huffman (bits 1..2) -> 0b011.
        bw.write_bits_lsb(0b011, 3);

        let n = src.len();
        let mut pos = 0usize;

        while pos < n {
            if pos + 3 <= n {
                let h = hash3(src[pos], src[pos + 1], src[pos + 2]);
                let slot0 = h * 2;
                let slot1 = slot0 + 1;
                let c0 = read_u32_le(hash_mem, slot0);
                let c1 = if probe_slots > 1 {
                    read_u32_le(hash_mem, slot1)
                } else {
                    0
                };

                // Update 2-way bucket (most recent in slot0, previous in slot1).
                let pos_plus1 = (pos + 1) as u32;
                write_u32_le(hash_mem, slot1, c0);
                write_u32_le(hash_mem, slot0, pos_plus1);

                let limit = max_len.min(n - pos);
                let mut best_len = 0usize;
                let mut best_dist = 0usize;

                let candidates = [c0, c1];
                for &cand in candidates.iter().take(probe_slots) {
                    if cand == 0 {
                        continue;
                    }
                    let prev = (cand - 1) as usize;
                    if prev >= pos {
                        continue;
                    }
                    let dist = pos - prev;
                    if dist == 0 || dist > LZ77_MAX_DIST {
                        continue;
                    }
                    if src[prev] == src[pos]
                        && src[prev + 1] == src[pos + 1]
                        && src[prev + 2] == src[pos + 2]
                    {
                        let mut mlen = 3usize;
                        while mlen < limit && src[prev + mlen] == src[pos + mlen] {
                            mlen += 1;
                        }
                        if mlen > best_len {
                            best_len = mlen;
                            best_dist = dist;
                            if best_len == limit {
                                break;
                            }
                        }
                    }
                }

                if best_len >= 3 {
                    let (lsym, lextra, lbits) = encode_length(best_len);
                    let (lcode, lnbits) = FIXED_LITLEN[lsym];
                    bw.write_bits_lsb(lcode as u32, lnbits);
                    if lbits > 0 {
                        bw.write_bits_lsb(lextra, lbits);
                    }

                    let (dsym, dextra, dbits) = encode_distance(best_dist);
                    bw.write_bits_lsb(FIXED_DIST[dsym] as u32, 5);
                    if dbits > 0 {
                        bw.write_bits_lsb(dextra, dbits);
                    }

                    let insert_end = (pos + best_len).min(pos + max_insert_match);
                    let mut p = pos + 1;
                    while p < insert_end && p + 3 <= n {
                        let hp = hash3(src[p], src[p + 1], src[p + 2]);
                        let s0 = hp * 2;
                        let prev_head = read_u32_le(hash_mem, s0);
                        write_u32_le(hash_mem, s0 + 1, prev_head);
                        write_u32_le(hash_mem, s0, (p + 1) as u32);
                        p += 1;
                    }
                    pos += best_len;
                    continue;
                }
            }

            let (code, nbits) = FIXED_LITLEN[src[pos] as usize];
            bw.write_bits_lsb(code as u32, nbits);
            pos += 1;
        }

        // End-of-block symbol (256).
        let (eob_code, eob_bits) = FIXED_LITLEN[256];
        bw.write_bits_lsb(eob_code as u32, eob_bits);
        bw.finish_byte();
    }

    writer.push_slice(&checksum.to_be_bytes());
    writer.flush();
}

fn fill_filtered_scanlines(
    width: usize,
    height: usize,
    pixels: &[u8],
    is_bgra: bool,
    use_sub_filter: bool,
    out: &mut [u8],
) {
    let row_rgb_bytes = width * 3;
    let row_out_stride = 1 + row_rgb_bytes;
    let row_in_stride = width * 4;

    for y in 0..height {
        let src_row = &pixels[y * row_in_stride..(y + 1) * row_in_stride];
        let dst_row = &mut out[y * row_out_stride..(y + 1) * row_out_stride];

        if use_sub_filter {
            dst_row[0] = 1; // PNG Sub filter
            let mut prev_r = 0u8;
            let mut prev_g = 0u8;
            let mut prev_b = 0u8;
            for x in 0..width {
                let s = x * 4;
                let (r, g, b) = if is_bgra {
                    (src_row[s + 2], src_row[s + 1], src_row[s])
                } else {
                    (src_row[s], src_row[s + 1], src_row[s + 2])
                };
                let d = 1 + x * 3;
                dst_row[d] = r.wrapping_sub(prev_r);
                dst_row[d + 1] = g.wrapping_sub(prev_g);
                dst_row[d + 2] = b.wrapping_sub(prev_b);
                prev_r = r;
                prev_g = g;
                prev_b = b;
            }
        } else {
            dst_row[0] = 0; // PNG None filter
            for x in 0..width {
                let s = x * 4;
                let (r, g, b) = if is_bgra {
                    (src_row[s + 2], src_row[s + 1], src_row[s])
                } else {
                    (src_row[s], src_row[s + 1], src_row[s + 2])
                };
                let d = 1 + x * 3;
                dst_row[d] = r;
                dst_row[d + 1] = g;
                dst_row[d + 2] = b;
            }
        }
    }
}

/// Encodes BGRA or RGBA 8-bit pixels to an RGB24 PNG file atomically via `.tmp` + `rename_path`.
pub fn encode_png_rgb24(
    width: u32,
    height: u32,
    pixels: &[u8],
    is_bgra: bool,
    quality: ScreenshotQuality,
    out_path: &str,
) -> Result<(), MediaError> {
    if width == 0 || height == 0 {
        return Err(MediaError::InvalidDimensions);
    }
    let w = width as usize;
    let h = height as usize;
    let expected_in = w
        .checked_mul(h)
        .and_then(|n| n.checked_mul(4))
        .ok_or(MediaError::InvalidDimensions)?;
    if pixels.len() < expected_in {
        return Err(MediaError::InvalidBufferLength);
    }

    let filtered_len = w
        .checked_mul(3)
        .and_then(|n| n.checked_add(1))
        .and_then(|n| n.checked_mul(h))
        .ok_or(MediaError::InvalidDimensions)?;
    if filtered_len >= (u32::MAX as usize) {
        return Err(MediaError::InvalidDimensions);
    }

    // Ensure parent directory exists.
    if let Some(slash) = out_path.rfind('/')
        && slash > 0
    {
        let _ = mkdir_p(&out_path[..slash]);
    }

    // Build atomic temp path (`{out_path}.tmp`).
    if out_path.is_empty() || out_path.len() + 4 > 511 {
        return Err(MediaError::IoError);
    }
    let mut tmp_path = StackString::<512>::new();
    let _ = tmp_path.push_str(out_path);
    let _ = tmp_path.push_str(".tmp");

    let use_stored = matches!(quality, ScreenshotQuality::ExtraHigh);
    let scratch_len = filtered_len
        .checked_add(IDAT_CHUNK_CAP)
        .and_then(|n| {
            if use_stored {
                Some(n)
            } else {
                n.checked_add(HASH_TABLE_BYTES)
            }
        })
        .ok_or(MediaError::AllocFailed)?;

    let mut scratch = MmapBuf::alloc_zeroed(scratch_len).ok_or(MediaError::AllocFailed)?;

    let fd = open_create_trunc(tmp_path.as_str(), 0o644).ok_or(MediaError::IoError)?;

    let write_ok = (|| -> bool {
        if !write_all_fd(fd, &PNG_SIGNATURE) {
            return false;
        }

        // IHDR: 13 bytes (width, height, bit_depth=8, color_type=2 RGB, comp=0, filter=0, interlace=0).
        let mut ihdr = [0u8; 13];
        ihdr[0..4].copy_from_slice(&width.to_be_bytes());
        ihdr[4..8].copy_from_slice(&height.to_be_bytes());
        ihdr[8] = 8;
        ihdr[9] = 2;
        ihdr[10] = 0;
        ihdr[11] = 0;
        ihdr[12] = 0;
        if !write_png_chunk(fd, b"IHDR", &ihdr) {
            return false;
        }

        let (filtered_buf, rest) = scratch.as_mut_slice().split_at_mut(filtered_len);
        fill_filtered_scanlines(w, h, &pixels[..expected_in], is_bgra, !use_stored, filtered_buf);

        let (idat_buf, hash_buf) = rest.split_at_mut(IDAT_CHUNK_CAP);
        let mut writer = IdatWriter::new(fd, idat_buf);
        if use_stored {
            write_zlib_stored(filtered_buf, &mut writer);
        } else {
            write_zlib_fixed_lz77(filtered_buf, quality, hash_buf, &mut writer);
        }
        if writer.failed {
            return false;
        }

        write_png_chunk(fd, b"IEND", &[])
    })();

    close_fd(fd);

    if !write_ok {
        let _ = unlink_path(tmp_path.as_str());
        return Err(MediaError::IoError);
    }

    if !rename_path(tmp_path.as_str(), out_path) {
        let _ = unlink_path(tmp_path.as_str());
        return Err(MediaError::IoError);
    }

    Ok(())
}
