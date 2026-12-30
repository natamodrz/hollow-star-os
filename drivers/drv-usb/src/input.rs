//! Translates reports of keyboards and mice for the input server (`svc.kbd`).

use libdelta::delta_abi::{
    IpcMessage, MSG_KBD_USB_KEY, MSG_KBD_USB_POINTER, POINTER_FLAG_ABSOLUTE, POINTER_FLAG_PRESENT,
    POINTER_FLAG_REPORT, PointerPacket, SVC_KBD, pack_msg,
    scancode::{
        BRIGHTER, CODES, DARKER, LOUDER, MODIFIERS, MUTE, NEXT, PLAY, PREVIOUS, QUIETER, STOP,
        SUPER,
    },
};
use libdelta::{port_call, service_lookup, uptime_ms};

use libhid::media::{self, Key, Keys};
use libhid::pointer::Moved;

const REPEAT_AFTER_MS: u64 = 450;
const REPEAT_MS: u64 = 35;
/// The same for the volume and the brightness, which change in larger steps.
const STEP_MS: u64 = 120;

#[derive(Default)]
pub struct Keyboard {
    last: [u8; 8],
    /// Held key and the time when it counts as pressed again.
    repeat: Option<(u8, u64)>,
}

impl Keyboard {
    pub fn report(&mut self, report: [u8; 8]) {
        const TOO_MANY_KEYS: u8 = 1;
        if report[2] == TOO_MANY_KEYS {
            return;
        }
        for (i, code) in MODIFIERS.into_iter().enumerate() {
            let is_held = |report: [u8; 8]| report[0] & 1 << i != 0;
            if is_held(report) != is_held(self.last) {
                key(code, is_held(report));
            }
        }
        for usage in self.last[2..].iter().filter(|u| !report[2..].contains(u)) {
            self.repeat = self.repeat.filter(|repeat| Some(repeat.0) != code(*usage));
            code(*usage).inspect(|code| key(*code, false));
        }
        for usage in report[2..].iter().filter(|u| !self.last[2..].contains(u)) {
            if let Some(code) = code(*usage) {
                key(code, true);
                self.repeat = Some((code, uptime_ms() + REPEAT_AFTER_MS));
            }
        }
        self.last = report;
    }

    pub fn repeat(&mut self) {
        const CAPS_LOCK: u8 = 0x3A;
        let now = uptime_ms();
        if let Some((code, next)) = &mut self.repeat
            && now >= *next
            && *code != CAPS_LOCK
        {
            key(*code, true);
            *next = now + REPEAT_MS;
        }
    }
}

/// Multimedia keys, which keyboards report apart from the others.
pub struct Buttons {
    layout: media::Layout,
    held: Keys,
    repeat: Option<(Key, u64)>,
}

impl Buttons {
    pub fn new(layout: media::Layout) -> Self {
        Self {
            layout,
            held: Keys::default(),
            repeat: None,
        }
    }

    pub fn report(&mut self, report: &[u8]) {
        self.change(self.layout.read(report, self.held));
    }

    pub fn release(&mut self) {
        self.change(Keys::default());
    }

    fn change(&mut self, now: Keys) {
        let before = core::mem::replace(&mut self.held, now);
        for button in Key::ALL {
            let pressed = now.contains(button);
            if pressed == before.contains(button) {
                continue;
            }
            key(media_code(button), pressed);
            if pressed && button.repeats() {
                self.repeat = Some((button, uptime_ms() + REPEAT_AFTER_MS));
            } else if !pressed {
                self.repeat = self.repeat.filter(|repeat| repeat.0 != button);
            }
        }
    }

    pub fn repeat(&mut self) {
        let now = uptime_ms();
        if let Some((button, next)) = &mut self.repeat
            && now >= *next
        {
            key(media_code(*button), true);
            *next = now + STEP_MS;
        }
    }
}

fn media_code(key: Key) -> u8 {
    match key {
        Key::Mute => MUTE,
        Key::Quieter => QUIETER,
        Key::Louder => LOUDER,
        Key::Play => PLAY,
        Key::Stop => STOP,
        Key::Next => NEXT,
        Key::Previous => PREVIOUS,
        Key::Darker => DARKER,
        Key::Brighter => BRIGHTER,
        Key::Home => SUPER,
    }
}

fn code(usage: u8) -> Option<u8> {
    let code = CODES.get(usize::from(usage.checked_sub(4)?)).copied();
    code.filter(|code| *code != 0)
}

fn key(code: u8, pressed: bool) {
    send(&IpcMessage::from_bytes(
        MSG_KBD_USB_KEY,
        &[code, pressed.into()],
    ));
}

pub fn mouse(moved: Moved) {
    let absolute = if moved.absolute {
        POINTER_FLAG_ABSOLUTE
    } else {
        0
    };
    let packet = PointerPacket {
        x: moved.x,
        y: moved.y,
        wheel: moved.wheel,
        buttons: moved.buttons & 0b111,
        flags: POINTER_FLAG_PRESENT | POINTER_FLAG_REPORT | absolute,
        _pad: 0,
    };
    send(&pack_msg(MSG_KBD_USB_POINTER, &packet));
}

/// Long-press threshold for touchscreen right-click (ms).
const LONG_PRESS_MS: u64 = 600;
/// Maximum drift (in `0..32767` absolute units, ~18 px on 1366×768) allowed during a long-press.
const LONG_PRESS_DRIFT: i32 = 450;

/// Filters USB HID touchscreen reports: suppresses coordinate jump on finger lift and converts
/// a stationary long-press (>= 600 ms) into a right-click so context menus work without a mouse.
#[derive(Default)]
pub struct Touch {
    down: bool,
    down_at: u64,
    start_x: i16,
    start_y: i16,
    last_x: i16,
    last_y: i16,
    moved: bool,
    right_fired: bool,
}

impl Touch {
    pub fn handle(&mut self, mut report: Moved) {
        if !report.is_touch {
            mouse(report);
            return;
        }
        let pressed = report.buttons & 1 != 0;
        if pressed {
            if !self.down {
                self.down = true;
                self.down_at = uptime_ms();
                self.start_x = report.x;
                self.start_y = report.y;
                self.last_x = report.x;
                self.last_y = report.y;
                self.moved = false;
                self.right_fired = false;
            } else {
                self.last_x = report.x;
                self.last_y = report.y;
                let dx = (i32::from(report.x) - i32::from(self.start_x)).abs();
                let dy = (i32::from(report.y) - i32::from(self.start_y)).abs();
                if dx > LONG_PRESS_DRIFT || dy > LONG_PRESS_DRIFT {
                    self.moved = true;
                }
            }
            if self.right_fired {
                report.buttons = 0b10;
            }
            mouse(report);
        } else if self.down {
            // Finger lifted: keep the last stable touch-down coordinates to prevent lift jitter.
            self.down = false;
            self.right_fired = false;
            report.x = self.last_x;
            report.y = self.last_y;
            report.buttons = 0;
            mouse(report);
        } else {
            mouse(report);
        }
    }

    /// Fires a right-click if a finger has been held still for [`LONG_PRESS_MS`].
    pub fn tick(&mut self) {
        if self.down
            && !self.moved
            && !self.right_fired
            && uptime_ms() - self.down_at >= LONG_PRESS_MS
        {
            self.right_fired = true;
            // Release left button and press right button at the held position.
            mouse(Moved {
                buttons: 0,
                x: self.start_x,
                y: self.start_y,
                wheel: 0,
                absolute: true,
                is_touch: true,
            });
            mouse(Moved {
                buttons: 0b10,
                x: self.start_x,
                y: self.start_y,
                wheel: 0,
                absolute: true,
                is_touch: true,
            });
        }
    }
}

fn send(msg: &IpcMessage) {
    let _ = service_lookup(SVC_KBD).and_then(|port| port_call(port, msg));
}
