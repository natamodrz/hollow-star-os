//! What is typed, until programs read it. Like the line discipline of Unix terminals: for readers
//! that ask for it (`UART_READ_LINE`), the terminal edits a whole line and shows what is typed;
//! others get the keys as they come. Keys without characters (arrows, Home, Delete, ...) are
//! VT100 escape sequences, which the built-in shell does not get.
//!
//! For the Terminal window and for pseudoterminals (`userland/pty`).

#![no_std]

use libdelta::delta_abi::{
    IPC_MAX_DATA, IpcMessage, MSG_UART_ACK, UART_ANSWER_EDITED, UART_ANSWER_END,
    UART_ANSWER_INTERRUPTED, UART_READ_ECHO, UART_READ_KEYS, UART_READ_LINE, UART_READ_NO_SIGNALS,
    UART_READ_RAW_OUTPUT, UART_READ_WAIT,
};
use libdelta::port_reply;

/// Where typed characters appear.
pub trait Screen {
    fn write(&mut self, bytes: &[u8]);
}

const SIZE: usize = 1024;
/// What Backspace types, as on Linux.
pub const ERASE: u8 = 0x7F;
const ESCAPE: u8 = 0x1B;
const END: u8 = 0x04;
const KILL_LINE: u8 = 0x15;
const KILL_WORD: u8 = 0x17;
/// Flags of readers that know more than one character per answer.
const NEW_READER: u32 = UART_READ_LINE | UART_READ_ECHO | UART_READ_KEYS | UART_READ_NO_SIGNALS;

struct Buffer {
    bytes: [u8; SIZE],
    len: usize,
}

impl Buffer {
    const EMPTY: Self = Self {
        bytes: [0; SIZE],
        len: 0,
    };

    fn push(&mut self, byte: u8) {
        if self.len < SIZE {
            self.bytes[self.len] = byte;
            self.len += 1;
        }
    }

    fn first(&self) -> Option<u8> {
        self.bytes[..self.len].first().copied()
    }

    fn remove(&mut self, count: usize) {
        let count = count.min(self.len);
        self.bytes.copy_within(count..self.len, 0);
        self.len -= count;
    }

    /// Length of the escape sequence at the start, at least 1.
    fn sequence(&self) -> usize {
        let bytes = &self.bytes[..self.len];
        // F1 to F4: ESC O P to ESC O S.
        if bytes.get(1) == Some(&b'O') {
            return bytes.len().min(3);
        }
        if bytes.get(1) != Some(&b'[') {
            return bytes.len().min(2);
        }
        let end = bytes[2..].iter().position(|b| (0x40..=0x7E).contains(b));
        end.map_or(bytes.len(), |end| end + 3)
    }
}

/// How editing a line went.
enum Edited {
    Waiting,
    Line,
    End,
}

pub struct Input {
    /// Keys that no reader has taken yet.
    typed: Buffer,
    /// The line being edited.
    line: Buffer,
    /// Finished lines, which readers get in parts of at most [`IPC_MAX_DATA`] bytes.
    ready: Buffer,
    reader: Option<IpcMessage>,
    /// What the last reader wanted.
    last_flags: u32,
}

impl Default for Input {
    fn default() -> Self {
        Self::new()
    }
}

impl Input {
    pub fn new() -> Self {
        Self {
            typed: Buffer::EMPTY,
            line: Buffer::EMPTY,
            ready: Buffer::EMPTY,
            reader: None,
            last_flags: 0,
        }
    }

    /// Whether a program waits for keys now.
    pub fn is_awaited(&self) -> bool {
        self.reader.is_some()
    }

    /// Whether Ctrl+C, Ctrl+Z and Ctrl+\ make signals: not for readers that turned `ISIG` off.
    pub fn signals(&self) -> bool {
        self.last_flags & UART_READ_NO_SIGNALS == 0
    }

    /// Adds typed bytes. Returns whether the picture changed.
    pub fn type_bytes(&mut self, bytes: &[u8], screen: &mut impl Screen) -> bool {
        bytes.iter().for_each(|byte| self.typed.push(*byte));
        self.serve(screen)
    }

    /// Whether `\n` goes to the start of the next line, or only down.
    pub fn new_lines(&self) -> bool {
        self.last_flags & UART_READ_RAW_OUTPUT == 0
    }

    /// A program changed its terminal settings (`MSG_UART_MODE`).
    pub fn set_mode(&mut self, flags: u32) {
        self.last_flags = flags;
    }

    /// A program wants to read. Returns whether the picture changed.
    pub fn request(&mut self, msg: &IpcMessage, screen: &mut impl Screen) -> bool {
        // Only one program can wait. The previous one gets an empty answer.
        if let Some(previous) = self.reader.replace(*msg) {
            let _ = Self::answer(&previous, &[], 0);
        }
        self.last_flags = msg.flags;
        let changed = self.serve(screen);
        if let Some(reader) = self.reader.take_if(|r| r.flags & UART_READ_WAIT == 0) {
            let _ = Self::answer(&reader, &[], Self::edited(reader.flags));
        }
        changed
    }

    /// Ctrl+C or another key that makes a signal: what is typed goes away, `shown` appears, and
    /// a waiting reader learns that a signal came. Returns whether the picture changed.
    pub fn interrupt(&mut self, shown: &[u8], screen: &mut impl Screen) -> bool {
        self.typed.len = 0;
        self.line.len = 0;
        self.ready.len = 0;
        // Programs that read keys themselves (readline) show it on their own. Otherwise it is
        // shown also while a program runs that reads nothing, as `ECHOCTL` does.
        let raw = |flags: u32| flags & NEW_READER != 0 && flags & UART_READ_LINE == 0;
        if !self.reader.is_some_and(|r| raw(r.flags)) {
            screen.write(shown);
            // The built-in shell does not start a new line itself.
            if self.last_flags & NEW_READER == 0 {
                screen.write(b"\n");
            }
        }
        if let Some(reader) = self.reader.take_if(|r| r.flags & NEW_READER != 0) {
            let _ = Self::answer(&reader, &[], UART_ANSWER_EDITED | UART_ANSWER_INTERRUPTED);
        }
        true
    }

    /// The terminal goes away: a reader that still waits learns that nothing comes.
    pub fn end(&mut self) {
        if let Some(reader) = self.reader.take() {
            let _ = Self::answer(&reader, &[], UART_ANSWER_EDITED | UART_ANSWER_END);
        }
    }

    fn edited(flags: u32) -> u32 {
        if flags & NEW_READER != 0 {
            UART_ANSWER_EDITED
        } else {
            0
        }
    }

    /// Returns whether the reader took the answer: one that a signal ended no longer waits, and
    /// what it would have got stays for the next one.
    fn answer(request: &IpcMessage, bytes: &[u8], flags: u32) -> bool {
        let mut reply = IpcMessage::from_bytes(MSG_UART_ACK, bytes);
        reply.flags = flags;
        port_reply(request, &reply).is_ok()
    }

    /// Answers the waiting reader if its input is there. Returns whether the picture changed.
    fn serve(&mut self, screen: &mut impl Screen) -> bool {
        let Some(reader) = self.reader else {
            return false;
        };
        let flags = reader.flags;
        let echo = flags & UART_READ_ECHO != 0;
        if flags & UART_READ_LINE != 0 {
            let mut changed = false;
            if self.ready.len == 0 {
                let (edited, shown) = self.edit(echo, screen);
                changed = shown;
                match edited {
                    Edited::Waiting => return changed,
                    Edited::End => {
                        self.reader = None;
                        let _ = Self::answer(&reader, &[], UART_ANSWER_EDITED | UART_ANSWER_END);
                        return changed;
                    }
                    Edited::Line => {}
                }
            }
            let count = self.ready.len.min(IPC_MAX_DATA);
            self.reader = None;
            if Self::answer(&reader, &self.ready.bytes[..count], UART_ANSWER_EDITED) {
                self.ready.remove(count);
            }
            return changed;
        }
        // A line begun for a reader of lines goes to this one, which reads keys (Bash after a
        // program that read lines), as when `ICANON` is turned off.
        self.give_back_line();
        let new = flags & NEW_READER != 0;
        let keys = flags & UART_READ_KEYS != 0;
        let most = if new { IPC_MAX_DATA } else { 1 };
        let saved = Buffer {
            bytes: self.typed.bytes,
            len: self.typed.len,
        };
        let mut out = [0; IPC_MAX_DATA];
        let mut count = 0;
        while count < most
            && let Some(byte) = self.typed.first()
        {
            if byte == ESCAPE && !keys {
                self.typed.remove(self.typed.sequence());
                continue;
            }
            // The built-in shell knows Backspace as 8.
            out[count] = if byte == ERASE && !new { 8 } else { byte };
            count += 1;
            self.typed.remove(1);
        }
        if count == 0 {
            return false;
        }
        self.reader = None;
        if !Self::answer(&reader, &out[..count], Self::edited(flags)) {
            self.typed = saved;
            return false;
        }
        if echo {
            screen.write(&out[..count]);
        }
        echo
    }

    /// Edits the line with the typed keys. Returns how far it got and whether something was shown.
    fn edit<S: Screen>(&mut self, echo: bool, screen: &mut S) -> (Edited, bool) {
        let mut shown = false;
        let mut show = |screen: &mut S, bytes: &[u8]| {
            if echo {
                screen.write(bytes);
                shown = true;
            }
        };
        while let Some(byte) = self.typed.first() {
            if byte == ESCAPE {
                // Arrows and other keys do not edit the line.
                self.typed.remove(self.typed.sequence());
                continue;
            }
            self.typed.remove(1);
            match byte {
                b'\r' | b'\n' => {
                    show(screen, b"\n");
                    self.line.push(b'\n');
                    self.finish_line();
                    return (Edited::Line, shown);
                }
                END if self.line.len == 0 => return (Edited::End, shown),
                END => {
                    self.finish_line();
                    return (Edited::Line, shown);
                }
                ERASE | 8 => {
                    if self.erase_character() {
                        show(screen, b"\x08 \x08");
                    }
                }
                KILL_LINE => {
                    while self.erase_character() {
                        show(screen, b"\x08 \x08");
                    }
                }
                KILL_WORD => {
                    let last = |line: &Buffer| line.bytes[..line.len].last().copied();
                    while last(&self.line) == Some(b' ') && self.erase_character() {
                        show(screen, b"\x08 \x08");
                    }
                    while last(&self.line).is_some_and(|b| b != b' ') && self.erase_character() {
                        show(screen, b"\x08 \x08");
                    }
                }
                byte if byte < 0x20 && byte != b'\t' => {}
                byte => {
                    self.line.push(byte);
                    show(screen, &[byte]);
                }
            }
        }
        (Edited::Waiting, shown)
    }

    /// Puts finished lines and the line being edited before the typed keys.
    fn give_back_line(&mut self) {
        if self.ready.len + self.line.len == 0 {
            return;
        }
        let mut all = Buffer::EMPTY;
        for buffer in [&self.ready, &self.line, &self.typed] {
            buffer.bytes[..buffer.len].iter().for_each(|b| all.push(*b));
        }
        self.typed = all;
        self.ready.len = 0;
        self.line.len = 0;
    }

    /// Removes the last character (with all its bytes) of the line being edited.
    fn erase_character(&mut self) -> bool {
        if self.line.len == 0 {
            return false;
        }
        self.line.len -= 1;
        while self.line.len > 0 && self.line.bytes[self.line.len] & 0xC0 == 0x80 {
            self.line.len -= 1;
        }
        true
    }

    fn finish_line(&mut self) {
        for i in 0..self.line.len {
            self.ready.push(self.line.bytes[i]);
        }
        self.line.len = 0;
    }
}
