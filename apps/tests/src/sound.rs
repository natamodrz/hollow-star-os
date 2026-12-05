//! Plays tones and shows how the sound hardware is set up.

use core::fmt::Write;

use libdelta::delta_abi::{
    AUDIO_STEREO, AudioPacket, IpcMessage, MSG_AUDIO_CODEC, MSG_AUDIO_PLAY_PCM_SHM,
    MSG_AUDIO_STATUS, SVC_AUDIO, errno, pack_msg, unpack_msg,
};
use libdelta::{Result, Shm, port_call, println, service_lookup, sleep};
use libdelta_ui::i18n::tr;
use libdelta_ui::{ACCENT_AMBER, Canvas, MUTED, Rect, TEXT, Text, font};

use crate::{Labels, Page, TURN, sine};

const RATE: usize = 48_000;
const TONE_HZ: usize = 440;

// Commands from the HD Audio specification.
const GET: u32 = 0xF0000;
const CHILDREN: u32 = 0x04;
const WIDGET: u32 = 0x09;
const PIN: u32 = 0x0C;
const INPUT_GAIN: u32 = 0x0D;
const GET_SELECTED: u32 = 0xF0100;
const GET_POWER: u32 = 0xF0500;
const GET_STREAM: u32 = 0xF0600;
const GET_PIN: u32 = 0xF0700;
const GET_PRESENCE: u32 = 0xF0900;
const GET_AMPLIFIER: u32 = 0xF0C00;
const GET_PIN_USE: u32 = 0xF1C00;
const GET_FORMAT: u32 = 0xA0000;
const GET_OUTPUT_GAIN: u32 = 0xBA000;
const GET_INPUT_GAIN: u32 = 0xB2000;
const SET_INPUT_GAIN: u32 = 0x37000;
const BEEP: u32 = 0x70A00;
const CHOOSE_VENDOR_DATA: u32 = 0x50000;
const GET_VENDOR_DATA: u32 = 0xC0000;

/// The part of the codec that has the others.
const GROUP: u32 = 1;
const VENDOR_NODE: u32 = 0x20;
pub(crate) const MAX_LINES: usize = 24;

#[derive(Default)]
pub struct Sound {
    /// Plays until it is replaced.
    samples: Option<Shm>,
    lines: Option<[Text<60>; MAX_LINES]>,
    position: u32,
    error: Option<isize>,
}

pub(crate) fn call(msg: &mut IpcMessage) -> Result<AudioPacket> {
    let port = service_lookup(SVC_AUDIO)?;
    let reply = unpack_msg::<AudioPacket>(&port_call(port, msg)?).ok_or(errno::EIO)?;
    match reply.status {
        0 => Ok(reply),
        code => Err(code as isize),
    }
}

fn ask(node: u32, command: u32) -> Result<AudioPacket> {
    let mut request = AudioPacket::EMPTY;
    request.shm_id = u64::from(node << 20 | command);
    call(&mut pack_msg(MSG_AUDIO_CODEC, &request))
}

fn get(node: u32, command: u32) -> u32 {
    ask(node, command).map_or(0, |reply| reply.frames_mixed as u32)
}

/// One second of a tone.
pub(crate) fn tone(left: bool, right: bool) -> Result<Shm> {
    let mut samples = Shm::new(RATE * 4)?;
    for (i, frame) in samples.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let wave = sine((i * TONE_HZ) as u64 * TURN / RATE as u64);
        let sample = (wave / 4) as i16;
        let [a, b] = if left { sample } else { 0 }.to_le_bytes();
        let [c, d] = if right { sample } else { 0 }.to_le_bytes();
        *frame = [a, b, c, d];
    }
    samples.allow(service_lookup(SVC_AUDIO)?)?;
    let mut request = AudioPacket::EMPTY;
    request.shm_id = samples.id() as u64;
    request.sample_count = RATE as u32 * 2;
    let mut msg = pack_msg(MSG_AUDIO_PLAY_PCM_SHM, &request);
    msg.flags = AUDIO_STEREO;
    call(&mut msg)?;
    Ok(samples)
}

/// Lets the codec make a sound by itself, without the memory of the computer. Realtek codecs mix
/// it into input 4 or 5 of node 0x0B, which is input 1 of the mixers for the outputs.
fn beep() -> Result<()> {
    let gain = get(0x0B, GET | INPUT_GAIN) & 0x7F;
    for input in [4, 5] {
        ask(0x0B, SET_INPUT_GAIN | input << 8 | gain)?;
    }
    for mixer in 0x0C..=0x0E {
        ask(mixer, SET_INPUT_GAIN | 1 << 8)?;
    }
    // 12000 Hz divided by this.
    ask(GROUP, BEEP | 24)?;
    sleep(800);
    ask(GROUP, BEEP)?;
    for mixer in 0x0C..=0x0E {
        ask(mixer, SET_INPUT_GAIN | 1 << 8 | 0x80)?;
    }
    Ok(())
}

/// Settings of everything that the sound can go through.
pub(crate) fn describe(lines: &mut [Text<60>; MAX_LINES]) {
    let mut free = lines.iter_mut();
    let children = get(GROUP, GET | CHILDREN);
    let first = children >> 16 & 0xFF;
    for node in first..first + (children & 0xFF) {
        let widget = get(node, GET | WIDGET);
        let digital = widget & 1 << 9 != 0;
        let how = get(node, GET_PIN_USE);
        let kind = widget >> 20 & 0xF;
        let pin = kind == 4 && how >> 30 != 1 && get(node, GET | PIN) & 1 << 4 != 0;
        if digital || !(matches!(kind, 0 | 2 | 3) || pin) {
            continue;
        }
        let Some(line) = free.next() else { return };
        let output = get(node, GET_OUTPUT_GAIN) & 0xFF;
        let _ = match kind {
            0 => write!(
                line,
                "{node:02x} dac s{:02x} f{:04x} o{output:02x} d{:02x}",
                get(node, GET_STREAM),
                get(node, GET_FORMAT),
                get(node, GET_POWER),
            ),
            4 => write!(
                line,
                "{node:02x} pin {how:08x} c{:02x} e{:x} j{} n{} o{output:02x}",
                get(node, GET_PIN),
                get(node, GET_AMPLIFIER),
                get(node, GET_PRESENCE) >> 31,
                get(node, GET_SELECTED),
            ),
            _ => write!(
                line,
                "{node:02x} mix i{:02x} {:02x} o{output:02x}",
                get(node, GET_INPUT_GAIN),
                get(node, GET_INPUT_GAIN | 1),
            ),
        };
    }
    if let Some(line) = free.next() {
        let vendor = |register| {
            let _ = ask(VENDOR_NODE, CHOOSE_VENDOR_DATA | register);
            get(VENDOR_NODE, GET_VENDOR_DATA)
        };
        let (a, b) = (vendor(0x7), vendor(0xD));
        let _ = write!(line, "20 ven 07:{a:04x} 0d:{b:04x}");
    }
}

impl Page for Sound {
    fn buttons(&self) -> Labels {
        tr(
            ["Left", "Right", "Both", "Codec beep"],
            ["Lewy", "Prawy", "Oba", "Pip układu"],
        )
    }

    fn press(&mut self, button: usize) {
        let played = match button {
            3 => beep(),
            _ => tone(button != 1, button != 0).map(|samples| self.samples = Some(samples)),
        };
        self.error = played.err();
        // The settings may have changed.
        self.lines = None;
    }

    fn wait_ms(&self) -> u32 {
        200
    }

    fn draw(&mut self, canvas: &mut Canvas, area: Rect) {
        let mut text = Text::<100>::default();
        match call(&mut IpcMessage::new(MSG_AUDIO_STATUS)) {
            Ok(status) => {
                let (codec, outputs) = (status.sample_count, status.duration_ms);
                let label = tr("outputs, volume", "wyjścia, głośność");
                let volume = status.volume;
                let _ = write!(text, "{codec:08x}: {outputs} {label} {volume}%");
                let label = match status.jack_plugged {
                    0 => tr("no headphones", "bez słuchawek"),
                    _ => tr("headphones", "słuchawki"),
                };
                let _ = write!(text, ", {label}");
            }
            Err(code) => {
                let label = tr("No sound driver", "Brak sterownika dźwięku");
                let _ = write!(text, "{label}: {code}");
            }
        }
        canvas.text(&font::BOLD, area.x, area.y, &text, ACCENT_AMBER);

        let position = ask(GROUP, GET).map_or(0, |reply| reply.sample_count);
        let moves = position != self.position;
        self.position = position;
        let mut text = Text::<100>::default();
        let label = match moves {
            true => tr("The controller plays", "Kontroler odtwarza"),
            false => tr("The controller stands still", "Kontroler stoi"),
        };
        let _ = write!(text, "{label} ({position})");
        if let Some(error) = self.error {
            let _ = write!(text, ", {} {error}", tr("error", "błąd"));
        }
        canvas.text(&font::TEXT, area.x, area.y + 22, &text, TEXT);

        let lines = self.lines.get_or_insert_with(|| {
            let mut lines = [Text::default(); MAX_LINES];
            describe(&mut lines);
            for line in lines.iter().filter(|line| !line.is_empty()) {
                println!("[sound]  {}", &**line);
            }
            lines
        });
        let rows = ((area.h - 50) / 17).max(1) as usize;
        for (i, line) in lines.iter().enumerate() {
            let x = area.x + (i / rows) as i32 * (area.w / 2);
            let y = area.y + 50 + (i % rows) as i32 * 17;
            canvas.text(&font::MONO, x, y, line, MUTED);
        }
    }
}
