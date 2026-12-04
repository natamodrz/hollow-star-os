#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]

//! Sound server (`svc.audio`) for AC'97 and HD Audio. Mixes the sounds of all programs.

mod ac97;
mod hda;
mod mixer;

use libdelta::delta_abi::{
    AUDIO_HDA, AudioPacket, DmaPageInfo, IpcMessage, MSG_AUDIO_ACK, MSG_AUDIO_CODEC,
    MSG_AUDIO_PLAY_PCM_SHM, MSG_AUDIO_PLAY_TONE, MSG_AUDIO_SET_VOL, MSG_AUDIO_STATUS,
    MSG_AUDIO_STOP, SVC_AUDIO, errno, pack_msg, unpack_msg,
};
use libdelta::{
    Result, dma_page, port_create, port_recv_timeout, port_reply, println, service_register, sleep,
    sound_controller, uptime_ms,
};
use mixer::Mixer;

/// Stereo samples of 16 bits per second.
const RATE: u32 = 48_000;
const FRAME: usize = 4;
const PAGE: usize = 4096;
const PAGES: usize = 8;
/// The device plays this memory again and again.
const RING: usize = PAGES * PAGE;
/// How much is prepared, which is 64 ms.
const AHEAD: usize = 3 * PAGE;
const TICK_MS: usize = 10;
/// How often the headphone jack is checked.
const JACK_MS: u64 = 500;

type Pages = [DmaPageInfo; PAGES];

enum Output {
    Ac97(ac97::Device),
    Hda(hda::Device),
}

impl Output {
    /// Byte of the ring that is played now.
    fn position(&mut self) -> usize {
        match self {
            Self::Ac97(device) => device.position(),
            Self::Hda(device) => device.position(),
        }
    }

    /// Codec (0 for AC'97) and number of outputs.
    fn description(&self) -> (u32, u16) {
        match self {
            Self::Ac97(_) => (0, 1),
            Self::Hda(device) => (device.codec, device.outputs() as u16),
        }
    }

    /// Sends a command of a test program to the codec.
    fn ask(&mut self, command: u32) -> Result<u32> {
        match self {
            Self::Ac97(_) => Err(errno::ENODEV),
            Self::Hda(device) => device.ask(command),
        }
    }

    /// Returns whether headphones are plugged in, and silences the speakers if so.
    fn check_jack(&mut self) -> bool {
        match self {
            Self::Ac97(_) => false,
            Self::Hda(device) => device.check_jack(),
        }
    }
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    serve().map_or(1, |()| 0)
}

fn serve() -> Result<()> {
    // Before anything that takes time, because `init` compares free memory.
    let mut pages = [DmaPageInfo {
        phys_addr: 0,
        user_va: 0,
    }; PAGES];
    for page in &mut pages {
        *page = dma_page()?;
    }
    let control = dma_page()?;
    let mut output = open(&pages, control).inspect_err(|_| println!("[sound]  No sound output"))?;

    let port = port_create(16)?;
    service_register(SVC_AUDIO, port)?;
    let mut mixer = Mixer::default();
    let mut headphones = false;
    // Byte of the ring that is written next.
    let mut next = AHEAD;
    let (mut last_fill, mut last_check) = (0, 0);
    loop {
        if let Ok(msg) = port_recv_timeout(port, TICK_MS) {
            // Asking for the status needs no data.
            let reply = match unpack_msg::<AudioPacket>(&msg).or(Some(AudioPacket::EMPTY)) {
                Some(mut packet) => {
                    let result = handle(&mut mixer, &msg, &packet);
                    packet.status = result.err().unwrap_or(0) as i32;
                    packet.playing = mixer.playing().into();
                    packet.volume = mixer.volume;
                    packet.frames_mixed = mixer.frames;
                    packet.jack_plugged = headphones.into();
                    packet.rt_priority = 110;
                    if msg.tag == MSG_AUDIO_STATUS {
                        (packet.sample_count, packet.duration_ms) = output.description();
                    }
                    if msg.tag == MSG_AUDIO_CODEC {
                        let answer = output.ask(packet.shm_id as u32);
                        packet.status = answer.err().unwrap_or(0) as i32;
                        packet.frames_mixed = answer.unwrap_or(0).into();
                        packet.sample_count = output.position() as u32;
                    }
                    pack_msg(MSG_AUDIO_ACK, &packet)
                }
                None => IpcMessage::new(MSG_AUDIO_ACK),
            };
            let _ = port_reply(&msg, &reply);
        }
        let now = uptime_ms();
        if now - last_fill < TICK_MS as u64 {
            continue;
        }
        last_fill = now;
        if now - last_check >= JACK_MS {
            last_check = now;
            headphones = output.check_jack();
        }
        let position = output.position() / FRAME * FRAME;
        let mut ready = (next + RING - position) % RING;
        if ready > AHEAD + PAGE {
            // We were too late, so the device has overtaken us.
            next = position;
            ready = 0;
        }
        while ready < AHEAD {
            let (left, right) = mixer.frame();
            let page = &pages[next / PAGE];
            let value = u32::from(left as u16) | u32::from(right as u16) << 16;
            // SAFETY: inside the page, which only the device reads.
            unsafe { ((page.user_va + next % PAGE) as *mut u32).write_volatile(value) };
            next = (next + FRAME) % RING;
            ready += FRAME;
        }
    }
}

fn open(pages: &Pages, control: DmaPageInfo) -> Result<Output> {
    let mut index = 0;
    while let Ok(controller) = sound_controller(index) {
        index += 1;
        let opened = if controller.kind == AUDIO_HDA {
            hda::Device::open(controller.virt_base, pages, control).map(Output::Hda)
        } else {
            ac97::Device::open(controller.virt_base, pages, control).map(Output::Ac97)
        };
        match opened {
            Ok(output) => {
                let name = match output {
                    Output::Ac97(_) => "AC'97",
                    Output::Hda(_) => "HD Audio",
                };
                let (codec, outputs) = output.description();
                println!("[sound]  {name} is ready (codec {codec:08x}, {outputs} outputs)");
                return Ok(output);
            }
            Err(code) => println!("[sound]  Controller failed: error {code}"),
        }
    }
    Err(errno::ENODEV)
}

fn handle(mixer: &mut Mixer, msg: &IpcMessage, request: &AudioPacket) -> Result<()> {
    match msg.tag {
        MSG_AUDIO_PLAY_TONE => mixer.play_tone(msg.sender_pid, request),
        MSG_AUDIO_PLAY_PCM_SHM => mixer.play(msg.sender_pid, msg.flags, request),
        MSG_AUDIO_SET_VOL => {
            mixer.volume = request.volume.min(100);
            Ok(())
        }
        MSG_AUDIO_STOP => {
            mixer.stop(msg.sender_pid);
            Ok(())
        }
        MSG_AUDIO_STATUS | MSG_AUDIO_CODEC => Ok(()),
        _ => Err(errno::ENOSYS),
    }
}

/// Waits without using the CPU until `check` succeeds.
fn wait(limit_ms: u64, mut check: impl FnMut() -> bool) -> Result<()> {
    let start = uptime_ms();
    loop {
        if check() {
            return Ok(());
        }
        if uptime_ms() - start > limit_ms {
            return Err(errno::EIO);
        }
        sleep(1);
    }
}
