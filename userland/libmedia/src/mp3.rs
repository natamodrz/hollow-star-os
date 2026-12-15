//! MPEG-1 / MPEG-2 Layer III (MP3) audio decoder and ID3v2/ID3v1 tag reader.
//!
//! Pure `#![no_std]` fixed-point integer arithmetic (`#![forbid(unsafe_code)]`, zero heap).
#![allow(clippy::needless_range_loop)]

use crate::mp3_tables::{
    BITRATES, HuffEntry, PRETAB, QUAD_A, SAMPLE_RATES, SFB_LONG, SFB_SHORT, SLEN1, SLEN2,
    huff_table,
};
use crate::mp4::Source;
use crate::tables;

/// Fixed-capacity UTF-8 tag string (title, artist, album).
#[derive(Clone, Copy)]
pub struct Mp3Tag {
    bytes: [u8; 64],
    len: usize,
}

impl Default for Mp3Tag {
    fn default() -> Self {
        Self {
            bytes: [0; 64],
            len: 0,
        }
    }
}

impl Mp3Tag {
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }

    pub fn push_str(&mut self, s: &str) {
        let take = s.len().min(self.bytes.len() - self.len);
        let mut end = take;
        while end > 0 && !s.is_char_boundary(end) {
            end -= 1;
        }
        self.bytes[self.len..self.len + end].copy_from_slice(&s.as_bytes()[..end]);
        self.len += end;
    }
}

#[derive(Clone, Copy, Default)]
pub struct Mp3Tags {
    pub title: Mp3Tag,
    pub artist: Mp3Tag,
    pub album: Mp3Tag,
}

fn read_bytes(source: &mut impl Source, offset: u64, out: &mut [u8]) -> usize {
    let size = source.size();
    if offset >= size {
        return 0;
    }
    let take = ((size - offset) as usize).min(out.len());
    source.read(offset, &mut out[..take]);
    take
}

/// Maximum PCM samples per channel in one MP3 frame (MPEG-1 Layer III = 1152).
pub const MAX_FRAME_SAMPLES: usize = 1152;
/// Maximum byte size of a single MP3 frame (320 kbps @ 32 kHz + padding = 1441 bytes).
pub const MAX_FRAME_BYTES: usize = 1600;
const RESERVOIR_SIZE: usize = 4096;

/// Metadata of an MP3 stream discovered by [`probe`].
#[derive(Clone, Copy, Debug)]
pub struct Mp3Info {
    /// Byte offset of the first audio frame (after any ID3v2 tag).
    pub first_frame: u64,
    pub sample_rate: u32,
    pub channels: u8,
    pub samples_per_frame: u16,
    /// Estimated or Xing-reported total PCM moments (samples per channel).
    pub total_moments: u64,
    /// Average bytes per frame (for approximate seeking).
    pub avg_frame_bytes: u32,
    /// Total audio byte span (`first_frame..audio_end`).
    pub audio_bytes: u64,
}

impl Mp3Info {
    pub fn seconds(&self) -> u32 {
        if self.sample_rate == 0 {
            0
        } else {
            (self.total_moments / u64::from(self.sample_rate)) as u32
        }
    }
}

/// Parsed 4-byte MPEG Layer III frame header.
#[derive(Clone, Copy, Debug)]
pub struct FrameHeader {
    /// `0` = MPEG-1, `1` = MPEG-2, `2` = MPEG-2.5.
    pub version: u8,
    pub crc: bool,
    pub bitrate_kbps: u32,
    pub sample_rate: u32,
    pub rate_table: usize,
    pub padding: bool,
    /// `0` = Stereo, `1` = Joint Stereo, `2` = Dual Channel, `3` = Mono.
    pub mode: u8,
    pub mode_ext: u8,
    pub channels: u8,
    pub granules: usize,
    pub samples_per_frame: usize,
    pub frame_bytes: usize,
    pub side_info_bytes: usize,
}

impl FrameHeader {
    pub fn parse(b: &[u8]) -> Option<Self> {
        if b.len() < 4 || b[0] != 0xFF || (b[1] & 0xE0) != 0xE0 {
            return None;
        }
        let ver_bits = (b[1] >> 3) & 0x03;
        let version = match ver_bits {
            3 => 0, // MPEG-1
            2 => 1, // MPEG-2
            0 => 2, // MPEG-2.5
            _ => return None,
        };
        let layer = (b[1] >> 1) & 0x03;
        if layer != 1 {
            // Only Layer III (MP3).
            return None;
        }
        let crc = (b[1] & 1) == 0;
        let br_idx = ((b[2] >> 4) & 0x0F) as usize;
        let sr_idx = ((b[2] >> 2) & 0x03) as usize;
        let bitrate_kbps = BITRATES[usize::from(version != 0)][br_idx];
        let sample_rate = SAMPLE_RATES[usize::from(version)][sr_idx];
        if bitrate_kbps == 0 || sample_rate == 0 {
            return None;
        }
        let padding = ((b[2] >> 1) & 1) != 0;
        let mode = (b[3] >> 6) & 0x03;
        let mode_ext = (b[3] >> 4) & 0x03;
        let channels = if mode == 3 { 1 } else { 2 };
        let granules = if version == 0 { 2 } else { 1 };
        let samples_per_frame = granules * 576;
        let coeff = if version == 0 { 144_000 } else { 72_000 };
        let frame_bytes = (coeff * bitrate_kbps / sample_rate) as usize + usize::from(padding);
        if !(16..=MAX_FRAME_BYTES).contains(&frame_bytes) {
            return None;
        }
        let side_info_bytes = match (version == 0, channels == 1) {
            (true, true) => 17,
            (true, false) => 32,
            (false, true) => 9,
            (false, false) => 17,
        };
        Some(Self {
            version,
            crc,
            bitrate_kbps,
            sample_rate,
            rate_table: usize::from(version) * 3 + sr_idx,
            padding,
            mode,
            mode_ext,
            channels,
            granules,
            samples_per_frame,
            frame_bytes,
            side_info_bytes,
        })
    }

    pub fn ms_stereo(&self) -> bool {
        self.mode == 1 && (self.mode_ext & 2) != 0
    }

    pub fn intensity_stereo(&self) -> bool {
        self.mode == 1 && (self.mode_ext & 1) != 0
    }
}

/// Probes an MP3 file for stream info and ID3v2/ID3v1 tags.
pub fn probe(source: &mut impl Source) -> Option<(Mp3Info, Mp3Tags)> {
    let size = source.size();
    if size < 32 {
        return None;
    }
    let mut tags = Mp3Tags::default();
    let mut start = 0u64;
    let mut head = [0u8; 10];
    if read_bytes(source, 0, &mut head) == 10 && &head[..3] == b"ID3" {
        let tag_size = syncsafe(&head[6..10]);
        let ver = head[3];
        if ver >= 3 && tag_size > 0 {
            parse_id3v2(source, 10, tag_size.min(64 * 1024), &mut tags);
        }
        start = 10 + u64::from(tag_size);
    }
    // Fall back to ID3v1 at the end of the file if title/artist is empty.
    let mut audio_end = size;
    if size >= 128 {
        let mut tail = [0u8; 128];
        if read_bytes(source, size - 128, &mut tail) == 128 && &tail[..3] == b"TAG" {
            audio_end = size - 128;
            if tags.title.is_empty() {
                copy_latin1(&tail[3..33], &mut tags.title);
            }
            if tags.artist.is_empty() {
                copy_latin1(&tail[33..63], &mut tags.artist);
            }
            if tags.album.is_empty() {
                copy_latin1(&tail[63..93], &mut tags.album);
            }
        }
    }
    if start >= audio_end {
        return None;
    }
    // Scan up to 8 KiB for the first valid MPEG Layer III sync frame.
    let mut scan = [0u8; 4096];
    let mut base = start;
    let mut found: Option<(u64, FrameHeader)> = None;
    for _ in 0..2 {
        let n = read_bytes(source, base, &mut scan);
        if n < 4 {
            break;
        }
        for i in 0..=n - 4 {
            if let Some(hdr) = FrameHeader::parse(&scan[i..i + 4]) {
                let pos = base + i as u64;
                let next_pos = pos + hdr.frame_bytes as u64;
                // Confirm a second matching header if the file is long enough.
                if next_pos + 4 <= audio_end {
                    let mut next_b = [0u8; 4];
                    if read_bytes(source, next_pos, &mut next_b) == 4
                        && let Some(next_h) = FrameHeader::parse(&next_b)
                        && next_h.sample_rate == hdr.sample_rate
                        && next_h.version == hdr.version
                    {
                        found = Some((pos, hdr));
                        break;
                    }
                } else {
                    found = Some((pos, hdr));
                    break;
                }
            }
        }
        if found.is_some() {
            break;
        }
        base += (n - 3) as u64;
        if base >= audio_end {
            break;
        }
    }
    let (first_frame, hdr) = found?;
    let audio_bytes = audio_end.saturating_sub(first_frame);
    // Check for Xing / Info VBR frame count inside the first frame.
    let mut first_buf = [0u8; 256];
    let read_n = read_bytes(source, first_frame, &mut first_buf);
    let xing_off = 4 + usize::from(hdr.crc) * 2 + hdr.side_info_bytes;
    let total_frames = if xing_off + 12 <= read_n
        && (&first_buf[xing_off..xing_off + 4] == b"Xing"
            || &first_buf[xing_off..xing_off + 4] == b"Info")
        && (first_buf[xing_off + 7] & 1) != 0
    {
        u64::from(u32::from_be_bytes([
            first_buf[xing_off + 8],
            first_buf[xing_off + 9],
            first_buf[xing_off + 10],
            first_buf[xing_off + 11],
        ]))
    } else {
        (audio_bytes / hdr.frame_bytes as u64).max(1)
    };
    let avg_frame_bytes = audio_bytes
        .checked_div(total_frames)
        .map_or(hdr.frame_bytes as u32, |v| v.max(16) as u32);
    let info = Mp3Info {
        first_frame,
        sample_rate: hdr.sample_rate,
        channels: hdr.channels,
        samples_per_frame: hdr.samples_per_frame as u16,
        total_moments: total_frames * hdr.samples_per_frame as u64,
        avg_frame_bytes,
        audio_bytes,
    };
    Some((info, tags))
}

fn syncsafe(b: &[u8]) -> u32 {
    (u32::from(b[0] & 0x7F) << 21)
        | (u32::from(b[1] & 0x7F) << 14)
        | (u32::from(b[2] & 0x7F) << 7)
        | u32::from(b[3] & 0x7F)
}

fn parse_id3v2(source: &mut impl Source, start: u64, len: u32, tags: &mut Mp3Tags) {
    let mut off = 0u64;
    let limit = u64::from(len);
    let mut fh = [0u8; 10];
    let mut val = [0u8; 160];
    while off + 10 <= limit {
        if read_bytes(source, start + off, &mut fh) < 10 || fh[0] == 0 {
            break;
        }
        let id = &fh[..4];
        let fsize = u32::from_be_bytes([fh[4], fh[5], fh[6], fh[7]]);
        if fsize == 0 || off + 10 + u64::from(fsize) > limit {
            break;
        }
        let target = match id {
            b"TIT2" => Some(&mut tags.title),
            b"TPE1" => Some(&mut tags.artist),
            b"TALB" => Some(&mut tags.album),
            _ => None,
        };
        if let Some(dst) = target {
            let take = (fsize as usize).min(val.len());
            let got = read_bytes(source, start + off + 10, &mut val[..take]);
            if got > 1 {
                decode_id3_text(val[0], &val[1..got], dst);
            }
        }
        off += 10 + u64::from(fsize);
    }
}

fn decode_id3_text(encoding: u8, data: &[u8], out: &mut Mp3Tag) {
    match encoding {
        0 => copy_latin1(data, out),
        3 => {
            let s = core::str::from_utf8(data).unwrap_or("");
            let s = s.trim_end_matches('\0').trim();
            out.push_str(s);
        }
        1 | 2 => {
            // UTF-16 (with or without BOM) -> best-effort BMP decode.
            let (le, body) = if data.len() >= 2 && data[0] == 0xFF && data[1] == 0xFE {
                (true, &data[2..])
            } else if data.len() >= 2 && data[0] == 0xFE && data[1] == 0xFF {
                (false, &data[2..])
            } else {
                (encoding == 1, data)
            };
            let mut buf = [0u8; 4];
            for pair in body.as_chunks::<2>().0 {
                let u = if le {
                    u16::from_le_bytes([pair[0], pair[1]])
                } else {
                    u16::from_be_bytes([pair[0], pair[1]])
                };
                if u == 0 {
                    break;
                }
                if let Some(ch) = char::from_u32(u32::from(u))
                    && !ch.is_control()
                {
                    out.push_str(ch.encode_utf8(&mut buf));
                }
            }
        }
        _ => {}
    }
}

fn copy_latin1(data: &[u8], out: &mut Mp3Tag) {
    let mut end = data.iter().position(|&b| b == 0).unwrap_or(data.len());
    while end > 0 && data[end - 1] == b' ' {
        end -= 1;
    }
    let mut buf = [0u8; 4];
    for &b in &data[..end] {
        let ch = char::from(b);
        if !ch.is_control() {
            out.push_str(ch.encode_utf8(&mut buf));
        }
    }
}

/// Bitstream reader over a byte slice.
struct BitReader<'a> {
    data: &'a [u8],
    bit_pos: usize,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, bit_pos: 0 }
    }

    fn bits_left(&self) -> usize {
        (self.data.len() * 8).saturating_sub(self.bit_pos)
    }

    fn read(&mut self, n: usize) -> u32 {
        let mut v = 0u32;
        for _ in 0..n {
            let byte = self.bit_pos >> 3;
            let bit = 7 - (self.bit_pos & 7);
            v = (v << 1) | u32::from((self.data.get(byte).copied().unwrap_or(0) >> bit) & 1);
            self.bit_pos += 1;
        }
        v
    }

    fn peek(&self, n: usize) -> u32 {
        let mut tmp = BitReader {
            data: self.data,
            bit_pos: self.bit_pos,
        };
        tmp.read(n)
    }

    fn skip(&mut self, n: usize) {
        self.bit_pos = self.bit_pos.saturating_add(n);
    }
}

#[derive(Clone, Copy, Default)]
struct GranuleInfo {
    part2_3_length: u16,
    big_values: u16,
    global_gain: u8,
    scalefac_compress: u16,
    window_switching: bool,
    block_type: u8,
    mixed_block: bool,
    table_select: [u8; 3],
    subblock_gain: [u8; 3],
    region0_count: u8,
    region1_count: u8,
    preflag: bool,
    scalefac_scale: bool,
    count1table: bool,
}

#[derive(Clone, Copy, Default)]
struct ScaleFactors {
    long: [u8; 22],
    short: [[u8; 3]; 13],
}

/// Stateful MPEG-1 / MPEG-2 Layer III decoder (no heap, fixed-point Q24/Q30).
pub struct Mp3Decoder {
    reservoir: [u8; RESERVOIR_SIZE],
    res_len: usize,
    overlap: [[[i32; 18]; 32]; 2],
    synth_v: [[i32; 1024]; 2],
    synth_pos: [usize; 2],
}

impl Mp3Decoder {
    pub fn reset(&mut self) {
        self.res_len = 0;
        self.overlap = [[[0; 18]; 32]; 2];
        self.synth_v = [[0; 1024]; 2];
        self.synth_pos = [0; 2];
    }

    /// Decodes one complete MP3 frame into interleaved 16-bit PCM in `out`.
    /// Returns the number of `i16` samples written (`samples_per_frame * channels`).
    pub fn decode_frame(&mut self, frame: &[u8], out: &mut [i16]) -> Option<usize> {
        let hdr = FrameHeader::parse(frame)?;
        if frame.len() < hdr.frame_bytes {
            return None;
        }
        let needed_out = hdr.samples_per_frame * usize::from(hdr.channels);
        if out.len() < needed_out {
            return None;
        }

        let side_start = 4 + usize::from(hdr.crc) * 2;
        let main_start = side_start + hdr.side_info_bytes;
        if main_start > hdr.frame_bytes {
            return None;
        }
        let side = &frame[side_start..main_start];
        let main_part = &frame[main_start..hdr.frame_bytes];

        let mut sr = BitReader::new(side);
        let main_data_begin = if hdr.version == 0 {
            sr.read(9) as usize
        } else {
            sr.read(8) as usize
        };
        let _private = sr.read(if hdr.version == 0 {
            if hdr.channels == 1 { 5 } else { 3 }
        } else if hdr.channels == 1 {
            1
        } else {
            2
        });

        let mut scfsi = [[0u8; 4]; 2];
        if hdr.version == 0 {
            for ch in 0..usize::from(hdr.channels) {
                for band in 0..4 {
                    scfsi[ch][band] = sr.read(1) as u8;
                }
            }
        }

        let mut gr_info = [[GranuleInfo::default(); 2]; 2];
        for gr in 0..hdr.granules {
            for ch in 0..usize::from(hdr.channels) {
                let g = &mut gr_info[gr][ch];
                g.part2_3_length = sr.read(12) as u16;
                g.big_values = (sr.read(9) as u16).min(288);
                g.global_gain = sr.read(8) as u8;
                g.scalefac_compress = sr.read(if hdr.version == 0 { 4 } else { 9 }) as u16;
                g.window_switching = sr.read(1) != 0;
                if g.window_switching {
                    g.block_type = sr.read(2) as u8;
                    g.mixed_block = sr.read(1) != 0;
                    g.table_select[0] = sr.read(5) as u8;
                    g.table_select[1] = sr.read(5) as u8;
                    g.subblock_gain[0] = sr.read(3) as u8;
                    g.subblock_gain[1] = sr.read(3) as u8;
                    g.subblock_gain[2] = sr.read(3) as u8;
                    g.region0_count = if g.block_type == 2 && !g.mixed_block {
                        8
                    } else {
                        7
                    };
                    g.region1_count = 20u8.saturating_sub(g.region0_count);
                } else {
                    g.table_select[0] = sr.read(5) as u8;
                    g.table_select[1] = sr.read(5) as u8;
                    g.table_select[2] = sr.read(5) as u8;
                    g.region0_count = sr.read(4) as u8;
                    g.region1_count = sr.read(3) as u8;
                }
                if hdr.version == 0 {
                    g.preflag = sr.read(1) != 0;
                }
                g.scalefac_scale = sr.read(1) != 0;
                g.count1table = sr.read(1) != 0;
            }
        }

        // Update bit reservoir: append `main_part`, keeping at most `RESERVOIR_SIZE` bytes.
        let prev_len = self.res_len;
        if self.res_len + main_part.len() > RESERVOIR_SIZE {
            let drop_n = (self.res_len + main_part.len()) - RESERVOIR_SIZE;
            if drop_n < self.res_len {
                self.reservoir.copy_within(drop_n..self.res_len, 0);
                self.res_len -= drop_n;
            } else {
                self.res_len = 0;
            }
        }
        let main_offset = self.res_len;
        let copy_n = main_part.len().min(RESERVOIR_SIZE - self.res_len);
        self.reservoir[self.res_len..self.res_len + copy_n].copy_from_slice(&main_part[..copy_n]);
        self.res_len += copy_n;

        if main_data_begin > prev_len || main_data_begin > main_offset {
            // Reservoir doesn't yet have previous frame's tail (e.g. right after seek).
            out[..needed_out].fill(0);
            return Some(needed_out);
        }

        let start_byte = main_offset - main_data_begin;
        let mut br = BitReader::new(&self.reservoir[start_byte..self.res_len]);
        let mut sfs = [ScaleFactors::default(); 2];
        let channels = usize::from(hdr.channels);

        for gr in 0..hdr.granules {
            let mut xr = [[0i32; 576]; 2];
            for ch in 0..channels {
                let g = &gr_info[gr][ch];
                let start_bit = br.bit_pos;
                let end_bit = start_bit + usize::from(g.part2_3_length);
                if hdr.version == 0 {
                    read_scalefactors_mpeg1(&mut br, g, gr, &scfsi[ch], &mut sfs[ch]);
                } else {
                    read_scalefactors_mpeg2(&mut br, g, &mut sfs[ch]);
                }
                let mut is_vals = [0i32; 576];
                decode_huffman(&mut br, g, hdr.rate_table, end_bit, &mut is_vals);
                br.bit_pos = end_bit.min(self.reservoir.len() * 8);
                requantize(&is_vals, g, &sfs[ch], hdr.rate_table, &mut xr[ch]);
            }

            // M/S stereo decoding (joint stereo mode_ext bit 1).
            if channels == 2 && hdr.ms_stereo() {
                const INV_SQRT2_Q30: i64 = 759_250_125; // 0.70710678 * 2^30
                for i in 0..576 {
                    let m = i64::from(xr[0][i]);
                    let s = i64::from(xr[1][i]);
                    xr[0][i] = (((m + s) * INV_SQRT2_Q30) >> 30) as i32;
                    xr[1][i] = (((m - s) * INV_SQRT2_Q30) >> 30) as i32;
                }
            }

            let gr_out_base = gr * 576 * channels;
            for ch in 0..channels {
                let g = &gr_info[gr][ch];
                if g.window_switching && g.block_type == 2 {
                    reorder_short(&mut xr[ch], hdr.rate_table, g.mixed_block);
                }
                if !g.window_switching || g.block_type != 2 || g.mixed_block {
                    let max_sb = if g.window_switching && g.block_type == 2 && g.mixed_block {
                        2
                    } else {
                        32
                    };
                    antialias(&mut xr[ch], max_sb);
                }
                let mut sb_samples = [[0i32; 32]; 18];
                hybrid_imdct(&xr[ch], g, &mut self.overlap[ch], &mut sb_samples);
                for t in 0..18 {
                    let mut pcm32 = [0i16; 32];
                    synth_filter(
                        &sb_samples[t],
                        &mut self.synth_v[ch],
                        &mut self.synth_pos[ch],
                        &mut pcm32,
                    );
                    for s in 0..32 {
                        let sample_idx = gr_out_base + (t * 32 + s) * channels + ch;
                        out[sample_idx] = pcm32[s];
                    }
                }
            }
        }
        Some(needed_out)
    }
}

fn read_scalefactors_mpeg1(
    br: &mut BitReader<'_>,
    g: &GranuleInfo,
    gr: usize,
    scfsi: &[u8; 4],
    sf: &mut ScaleFactors,
) {
    let slen1 = usize::from(SLEN1[usize::from(g.scalefac_compress) & 15]);
    let slen2 = usize::from(SLEN2[usize::from(g.scalefac_compress) & 15]);
    if g.window_switching && g.block_type == 2 {
        if g.mixed_block {
            for sfb in 0..8 {
                sf.long[sfb] = br.read(slen1) as u8;
            }
            for sfb in 3..6 {
                for w in 0..3 {
                    sf.short[sfb][w] = br.read(slen1) as u8;
                }
            }
            for sfb in 6..12 {
                for w in 0..3 {
                    sf.short[sfb][w] = br.read(slen2) as u8;
                }
            }
        } else {
            for sfb in 0..6 {
                for w in 0..3 {
                    sf.short[sfb][w] = br.read(slen1) as u8;
                }
            }
            for sfb in 6..12 {
                for w in 0..3 {
                    sf.short[sfb][w] = br.read(slen2) as u8;
                }
            }
        }
        sf.short[12] = [0; 3];
    } else {
        let ranges = [
            (0..6, slen1, 0),
            (6..11, slen1, 1),
            (11..16, slen2, 2),
            (16..21, slen2, 3),
        ];
        for (range, bits, band) in ranges {
            if gr == 0 || scfsi[band] == 0 {
                for sfb in range {
                    sf.long[sfb] = br.read(bits) as u8;
                }
            }
        }
        sf.long[21] = 0;
    }
}

fn read_scalefactors_mpeg2(br: &mut BitReader<'_>, g: &GranuleInfo, sf: &mut ScaleFactors) {
    let sc = usize::from(g.scalefac_compress);
    let (slen, nr) = if sc < 400 {
        let s = [
            ((sc >> 4) / 5) as u8,
            ((sc >> 4) % 5) as u8,
            ((sc & 15) >> 2) as u8,
            (sc & 3) as u8,
        ];
        let n = if g.window_switching && g.block_type == 2 {
            [9, 9, 9, 9]
        } else {
            [6, 5, 5, 5]
        };
        (s, n)
    } else if sc < 500 {
        let c = sc - 400;
        let s = [((c >> 2) / 5) as u8, ((c >> 2) % 5) as u8, (c & 3) as u8, 0];
        let n = if g.window_switching && g.block_type == 2 {
            [9, 9, 12, 6]
        } else {
            [6, 5, 7, 3]
        };
        (s, n)
    } else {
        let c = sc - 500;
        let s = [(c / 3) as u8, (c % 3) as u8, 0, 0];
        let n = if g.window_switching && g.block_type == 2 {
            [15, 18, 3, 0]
        } else {
            [11, 10, 0, 0]
        };
        (s, n)
    };
    let mut vals = [0u8; 36];
    let mut pos = 0;
    for part in 0..4 {
        for _ in 0..nr[part] {
            if pos < vals.len() {
                vals[pos] = br.read(usize::from(slen[part])) as u8;
                pos += 1;
            }
        }
    }
    if g.window_switching && g.block_type == 2 {
        for sfb in 0..12 {
            for w in 0..3 {
                sf.short[sfb][w] = vals[sfb * 3 + w];
            }
        }
        sf.short[12] = [0; 3];
    } else {
        sf.long[..21].copy_from_slice(&vals[..21]);
        sf.long[21] = 0;
    }
}

fn decode_huffman(
    br: &mut BitReader<'_>,
    g: &GranuleInfo,
    rate_table: usize,
    end_bit: usize,
    out: &mut [i32; 576],
) {
    let sfb = &SFB_LONG[rate_table];
    let (r1, r2) = if g.window_switching && g.block_type == 2 {
        (36usize, 576usize)
    } else {
        let i1 = (usize::from(g.region0_count) + 1).min(22);
        let i2 = (i1 + usize::from(g.region1_count) + 1).min(22);
        (usize::from(sfb[i1]), usize::from(sfb[i2]))
    };
    let big_end = (usize::from(g.big_values) * 2).min(576);
    let mut i = 0usize;
    while i < big_end && br.bit_pos < end_bit && br.bits_left() > 0 {
        let tbl_id = if i < r1 {
            g.table_select[0]
        } else if i < r2 {
            g.table_select[1]
        } else {
            g.table_select[2]
        };
        if tbl_id == 0 {
            out[i] = 0;
            out[i + 1] = 0;
            i += 2;
            continue;
        }
        let (table, linbits) = huff_table(usize::from(tbl_id));
        let Some(sym) = decode_symbol(br, table) else {
            break;
        };
        let mut x = i32::from(sym >> 4);
        let mut y = i32::from(sym & 0x0F);
        if x == 15 && linbits > 0 {
            x += br.read(usize::from(linbits)) as i32;
        }
        if x != 0 && br.read(1) != 0 {
            x = -x;
        }
        if y == 15 && linbits > 0 {
            y += br.read(usize::from(linbits)) as i32;
        }
        if y != 0 && br.read(1) != 0 {
            y = -y;
        }
        out[i] = x;
        out[i + 1] = y;
        i += 2;
    }

    // Count1 (quads) region
    while i + 4 <= 576 && br.bit_pos < end_bit && br.bits_left() > 0 {
        let sym = if g.count1table {
            (!br.read(4)) as u8 & 0x0F
        } else {
            let Some(s) = decode_symbol(br, &QUAD_A) else {
                break;
            };
            s
        };
        for k in 0..4 {
            let bit = (sym >> (3 - k)) & 1;
            if bit != 0 {
                let sign = if br.bit_pos < end_bit && br.read(1) != 0 {
                    -1
                } else {
                    1
                };
                out[i + k] = sign;
            }
        }
        i += 4;
    }
}

fn decode_symbol(br: &mut BitReader<'_>, table: &[HuffEntry]) -> Option<u8> {
    if table.is_empty() {
        return None;
    }
    let bits = br.peek(16);
    for &(code, len, val) in table {
        if len > 0 && (bits >> (16 - len)) == code {
            br.skip(usize::from(len));
            return Some(val);
        }
    }
    None
}

fn requantize(
    is_vals: &[i32; 576],
    g: &GranuleInfo,
    sf: &ScaleFactors,
    rate_table: usize,
    out: &mut [i32; 576],
) {
    let sf_mult = if g.scalefac_scale { 2 } else { 1 };
    let base_gain = i32::from(g.global_gain) - 210;
    let is_short = g.window_switching && g.block_type == 2;
    let sfb_l = &SFB_LONG[rate_table];
    let sfb_s = &SFB_SHORT[rate_table];

    if !is_short {
        let mut sfb = 0usize;
        for i in 0..576 {
            while sfb < 21 && i >= usize::from(sfb_l[sfb + 1]) {
                sfb += 1;
            }
            let v = is_vals[i];
            if v == 0 {
                continue;
            }
            let pre = if g.preflag { i32::from(PRETAB[sfb]) } else { 0 };
            let exp = base_gain - 2 * sf_mult * (i32::from(sf.long[sfb]) + pre);
            out[i] = requant_sample(v, exp);
        }
    } else {
        // Mixed block: first 36 samples use long scalefactors.
        let mut i = 0usize;
        if g.mixed_block {
            let mut sfb = 0usize;
            while i < 36 {
                while sfb < 21 && i >= usize::from(sfb_l[sfb + 1]) {
                    sfb += 1;
                }
                let v = is_vals[i];
                if v != 0 {
                    let pre = if g.preflag { i32::from(PRETAB[sfb]) } else { 0 };
                    let exp = base_gain - 2 * sf_mult * (i32::from(sf.long[sfb]) + pre);
                    out[i] = requant_sample(v, exp);
                }
                i += 1;
            }
        }
        let start_sfb = if g.mixed_block { 3 } else { 0 };
        for sfb in start_sfb..13 {
            let width = usize::from(sfb_s[sfb + 1] - sfb_s[sfb]);
            for w in 0..3 {
                let exp = base_gain
                    - 8 * i32::from(g.subblock_gain[w])
                    - 2 * sf_mult * i32::from(sf.short[sfb][w]);
                for _ in 0..width {
                    if i >= 576 {
                        return;
                    }
                    let v = is_vals[i];
                    if v != 0 {
                        out[i] = requant_sample(v, exp);
                    }
                    i += 1;
                }
            }
        }
    }
}

/// Computes `sign(v) * |v|^(4/3) * 2^(exp / 4)` in Q24 fixed-point (`1 << 24` = 1.0).
fn requant_sample(v: i32, exp: i32) -> i32 {
    let abs = v.unsigned_abs() as usize;
    let p43 = if abs < tables::POWERS.len() {
        i64::from(tables::POWERS[abs]) // Q13
    } else {
        // Clamp huge escape values safely.
        i64::from(tables::POWERS[tables::POWERS.len() - 1])
    };
    // Multiply by 2^(rem / 4) in Q30 -> result in Q43, then shift to Q24.
    let shift = exp.div_euclid(4);
    let rem = exp.rem_euclid(4) as usize;
    let scaled = (p43 * i64::from(tables::ROOTS[rem])) >> 19; // Q24
    let mag = if shift >= 0 {
        scaled
            .checked_shl(shift.min(20) as u32)
            .unwrap_or(i32::MAX as i64)
    } else {
        let r = (-shift) as u32;
        if r >= 63 { 0 } else { scaled >> r }
    };
    let clamped = mag.min(i32::MAX as i64) as i32;
    if v < 0 { -clamped } else { clamped }
}

fn reorder_short(xr: &mut [i32; 576], rate_table: usize, mixed: bool) {
    let sfb = &SFB_SHORT[rate_table];
    let mut tmp = [0i32; 576];
    let mut src = if mixed {
        tmp[..36].copy_from_slice(&xr[..36]);
        36
    } else {
        0
    };
    let start_sfb = if mixed { 3 } else { 0 };
    for b in start_sfb..13 {
        let start = usize::from(sfb[b]);
        let width = usize::from(sfb[b + 1] - sfb[b]);
        for w in 0..3 {
            for k in 0..width {
                let dst = (start + k) * 3 + w;
                if dst < 576 && src < 576 {
                    tmp[dst] = xr[src];
                }
                src += 1;
            }
        }
    }
    *xr = tmp;
}

fn antialias(xr: &mut [i32; 576], max_sb: usize) {
    for sb in 1..max_sb {
        let base = sb * 18;
        for i in 0..8 {
            let a = i64::from(xr[base - 1 - i]);
            let b = i64::from(xr[base + i]);
            let cs = i64::from(tables::MP3_CS[i]);
            let ca = i64::from(tables::MP3_CA[i]);
            xr[base - 1 - i] = ((a * cs - b * ca) >> 30) as i32;
            xr[base + i] = ((b * cs + a * ca) >> 30) as i32;
        }
    }
}

fn hybrid_imdct(
    xr: &[i32; 576],
    g: &GranuleInfo,
    overlap: &mut [[i32; 18]; 32],
    out: &mut [[i32; 32]; 18],
) {
    for sb in 0..32 {
        let block_type = if g.window_switching && g.mixed_block && sb < 2 {
            0
        } else if g.window_switching {
            g.block_type
        } else {
            0
        };
        let mut raw = [0i32; 36];
        let src = &xr[sb * 18..(sb + 1) * 18];
        if block_type == 2 {
            // 3 short 12-point IMDCTs overlapped by 6 samples into `raw[6..30]`.
            for w in 0..3 {
                let mut x6 = [0i32; 6];
                for k in 0..6 {
                    x6[k] = src[k * 3 + w];
                }
                for i in 0..12 {
                    let mut sum = 0i64;
                    let row = &tables::MP3_IMDCT12[i * 6..(i + 1) * 6];
                    for k in 0..6 {
                        sum += i64::from(x6[k]) * i64::from(row[k]);
                    }
                    let y = (sum >> 30) as i32;
                    let win = ((i64::from(y) * i64::from(tables::MP3_WIN_SHORT[i])) >> 30) as i32;
                    raw[6 + w * 6 + i] = raw[6 + w * 6 + i].saturating_add(win);
                }
            }
        } else {
            let win_tbl = match block_type {
                1 => &tables::MP3_WIN_START,
                3 => &tables::MP3_WIN_STOP,
                _ => &tables::MP3_WIN_NORMAL,
            };
            for i in 0..36 {
                let mut sum = 0i64;
                let row = &tables::MP3_IMDCT36[i * 18..(i + 1) * 18];
                for k in 0..18 {
                    sum += i64::from(src[k]) * i64::from(row[k]);
                }
                let y = (sum >> 30) as i32;
                raw[i] = ((i64::from(y) * i64::from(win_tbl[i])) >> 30) as i32;
            }
        }
        // Overlap-add + frequency inversion for odd subbands & odd time slots.
        for t in 0..18 {
            let mut sample = raw[t].saturating_add(overlap[sb][t]);
            overlap[sb][t] = raw[t + 18];
            if (sb & 1) != 0 && (t & 1) != 0 {
                sample = sample.saturating_neg();
            }
            out[t][sb] = sample;
        }
    }
}

fn synth_filter(sb: &[i32; 32], v: &mut [i32; 1024], pos: &mut usize, pcm: &mut [i16; 32]) {
    *pos = (*pos + 1024 - 64) & 1023;
    let base = *pos;
    // Matrixing: 32 subbands -> 64 V samples (Q24).
    for i in 0..64 {
        let mut sum = 0i64;
        let row = &tables::MP3_SYNTH_COS[i * 32..(i + 1) * 32];
        for k in 0..32 {
            sum += i64::from(sb[k]) * i64::from(row[k]);
        }
        v[(base + i) & 1023] = (sum >> 30) as i32;
    }
    // Windowing & summing 16 taps per output sample (32 PCM samples).
    for j in 0..32 {
        let mut acc = 0i64;
        for i in 0..8 {
            let v1 = v[(base + i * 128 + j) & 1023];
            let v2 = v[(base + i * 128 + 96 + j) & 1023];
            let d1 = tables::MP3_SYNTH_WIN[i * 64 + j];
            let d2 = tables::MP3_SYNTH_WIN[i * 64 + 32 + j];
            acc += i64::from(v1) * i64::from(d1) + i64::from(v2) * i64::from(d2);
        }
        // `acc` is Q24 * Q30 = Q54; shift by 39 -> Q15 (i16 full scale).
        let s = acc >> 39;
        pcm[j] = s.clamp(i64::from(i16::MIN), i64::from(i16::MAX)) as i16;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Mem<'a>(&'a [u8]);
    impl Source for Mem<'_> {
        fn size(&self) -> u64 {
            self.0.len() as u64
        }
        fn read(&mut self, from: u64, to: &mut [u8]) {
            to.fill(0);
            let from = from as usize;
            if from < self.0.len() {
                let n = (self.0.len() - from).min(to.len());
                to[..n].copy_from_slice(&self.0[from..from + n]);
            }
        }
    }

    #[test]
    fn parses_header_and_id3_and_decodes_silent_frame() {
        // MPEG-1 Layer III, 128 kbps, 44100 Hz, Stereo, no CRC, no padding -> 417 bytes/frame.
        let hdr_bytes = [0xFF, 0xFB, 0x90, 0x00];
        let hdr = FrameHeader::parse(&hdr_bytes).expect("valid MP3 header");
        assert_eq!(hdr.sample_rate, 44_100);
        assert_eq!(hdr.channels, 2);
        assert_eq!(hdr.frame_bytes, 417);
        assert_eq!(hdr.samples_per_frame, 1152);

        // Build minimal ID3v2.3 header ("TIT2" = "Test") + 2 silent frames.
        let mut file = Vec::new();
        let tit2 = b"TIT2\x00\x00\x00\x05\x00\x00\x03Test";
        let tag_len = tit2.len() as u32;
        file.extend_from_slice(b"ID3\x03\x00\x00");
        file.extend_from_slice(&[
            ((tag_len >> 21) & 0x7F) as u8,
            ((tag_len >> 14) & 0x7F) as u8,
            ((tag_len >> 7) & 0x7F) as u8,
            (tag_len & 0x7F) as u8,
        ]);
        file.extend_from_slice(tit2);
        let frame_start = file.len();
        for _ in 0..2 {
            let mut frame = vec![0u8; 417];
            frame[..4].copy_from_slice(&hdr_bytes);
            file.extend_from_slice(&frame);
        }

        let mut mem = Mem(&file);
        let (info, tags) = probe(&mut mem).expect("probe MP3");
        assert_eq!(info.first_frame, frame_start as u64);
        assert_eq!(info.sample_rate, 44_100);
        assert_eq!(info.channels, 2);
        assert_eq!(tags.title.as_str(), "Test");

        let mut dec = Mp3Decoder {
            reservoir: [0; RESERVOIR_SIZE],
            res_len: 0,
            overlap: [[[0; 18]; 32]; 2],
            synth_v: [[0; 1024]; 2],
            synth_pos: [0; 2],
        };
        let mut pcm = [0i16; 1152 * 2];
        let n = dec
            .decode_frame(&file[frame_start..frame_start + 417], &mut pcm)
            .expect("decode silent frame");
        assert_eq!(n, 1152 * 2);
        assert!(pcm.iter().all(|&s| s == 0));
    }
}
