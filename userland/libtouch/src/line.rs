//! Talks to a device on the PS/2 port.

pub const RESET: u8 = 0xFF;
pub const DEFAULTS: u8 = 0xF6;
pub const GET_ID: u8 = 0xF2;
/// Reports only when asked.
pub const LISTEN: u8 = 0xF0;
/// Ends a mode for tests, which a mouse is not in.
pub const WAKE: u8 = 0xEC;
/// Reports on its own.
pub const STREAM: u8 = 0xEA;
pub const DISABLE: u8 = 0xF5;
pub const ENABLE: u8 = 0xF4;
pub const SET_RATE: u8 = 0xF3;
pub const GET_STATUS: u8 = 0xE9;
pub const SET_RESOLUTION: u8 = 0xE8;
/// Movements twice as fast.
pub const DOUBLE: u8 = 0xE7;
pub const SINGLE: u8 = 0xE6;

/// The port with the device. The driver has the real one, and the tests have devices of their own.
pub trait Line {
    /// Sends a byte, and tells whether the device has accepted it.
    fn send(&mut self, byte: u8) -> bool;
    /// Next byte of an answer, if there is one soon.
    fn receive(&mut self) -> Option<u8>;
    fn wait(&mut self, ms: u64);
}

pub fn send(line: &mut dyn Line, bytes: &[u8]) -> Option<()> {
    bytes.iter().all(|byte| line.send(*byte)).then_some(())
}

/// Sends a byte that a mouse takes for four resolutions.
pub fn hide(line: &mut dyn Line, byte: u8) -> Option<()> {
    send(line, &[SINGLE])?;
    [6, 4, 2, 0]
        .iter()
        .try_for_each(|shift| send(line, &[SET_RESOLUTION, byte >> shift & 3]))
}

pub fn status(line: &mut dyn Line) -> Option<[u8; 3]> {
    send(line, &[GET_STATUS])?;
    Some([line.receive()?, line.receive()?, line.receive()?])
}

pub fn ask(line: &mut dyn Line, question: u8) -> Option<[u8; 3]> {
    hide(line, question)?;
    status(line)
}

/// Makes a touchpad forget everything. It tests itself then, which takes a while.
pub fn reset(line: &mut dyn Line) {
    const TESTED: u8 = 0xAA;
    if line.send(RESET) {
        for _ in 0..40 {
            if line.receive() == Some(TESTED) {
                // Its kind follows.
                line.receive();
                return;
            }
            line.wait(25);
        }
    }
}
