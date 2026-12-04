#![no_std]
#![no_main]

//! Window with a text shell. All programs that the shell starts use this window as their console,
//! because the terminal offers them its own `svc.uart`.

mod screen;

use libdelta::delta_abi::{
    CLIPBOARD_SIZE, IpcMessage, KeyCode, MSG_UART_ACK, MSG_UART_READ, MSG_UART_WRITE, SVC_UART,
    UART_READ_WAIT,
};
use libdelta::{
    Result, port_create, port_recv_timeout, port_reply, service_register_for_children, spawn_elf,
    try_wait_pid, uptime_ms,
};
use libdelta_ui::client::{self, Event, Pointer, Window};
use libdelta_ui::i18n::tr;
use libdelta_ui::scroll::{self, ScrollBar};
use screen::{CHARACTER_WIDTH, LINE_HEIGHT, Screen};

const MARGIN: usize = 8;
const COLUMNS: usize = 80;
const ROWS: usize = 25;

static SHELL: &[u8] = include_bytes!(env!("PROGRAM_SHELL"));

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    run().map_or(1, |()| 0)
}

/// Typed characters that no program has read yet.
struct Input {
    bytes: [u8; 1024],
    len: usize,
    reader: Option<IpcMessage>,
}

impl Input {
    fn push(&mut self, byte: u8) {
        if self.len < self.bytes.len() {
            self.bytes[self.len] = byte;
            self.len += 1;
        }
        if let Some(reader) = self.reader.take() {
            self.answer(&reader);
        }
    }

    fn answer(&mut self, request: &IpcMessage) {
        let count = self.len.min(1);
        let _ = port_reply(
            request,
            &IpcMessage::from_bytes(MSG_UART_ACK, &self.bytes[..count]),
        );
        self.bytes.copy_within(count.., 0);
        self.len -= count;
    }
}

fn run() -> Result<()> {
    let port = port_create(16)?;
    service_register_for_children(SVC_UART, port)?;
    let width = COLUMNS * CHARACTER_WIDTH + 2 * MARGIN;
    let mut window = Window::resizable("Terminal", width, ROWS * LINE_HEIGHT + 2 * MARGIN)?;
    window.set_menus(|bar| {
        bar.menu(tr("Edit", "Edycja"))
            .item(tr("Copy\tCtrl+C", "Kopiuj\tCtrl+C"), KeyCode::CtrlC, '\0')
            .item(tr("Paste\tCtrl+V", "Wklej\tCtrl+V"), KeyCode::CtrlV, '\0');
    });
    let shell = spawn_elf("shell", SHELL)?;

    let screen = Screen::new()?;
    resize(screen, window.canvas().width(), window.canvas().height());
    let mut input = Input {
        bytes: [0; 1024],
        len: 0,
        reader: None,
    };
    let program = Window::argument()?;
    if !program.is_empty() {
        for byte in "run ".bytes().chain(program.bytes()).chain(*b"\r") {
            input.push(byte);
        }
    }
    let mut bar = ScrollBar::default();
    let mut changed = true;
    let mut last_look = 0;
    loop {
        if let Ok(msg) = port_recv_timeout(port, 1) {
            changed |= serve(&msg, screen, &mut input);
        }
        let now = uptime_ms();
        if now == last_look {
            continue;
        }
        last_look = now;
        let width = window.canvas().width();
        let pointer = |x, _| match x < width - scroll::WIDTH {
            true => Pointer::Text,
            false => Pointer::Arrow,
        };
        while let Some(event) = window.event_over(0, pointer) {
            let view = screen.view(window.canvas().width(), window.canvas().height());
            if let Some(first) = bar.react(&event, &view) {
                screen.scroll(view.first - first);
                changed = true;
            } else {
                changed |= react(event, screen, &mut input);
            }
        }
        if changed {
            changed = false;
            let canvas = &mut window.canvas();
            screen.draw(canvas, MARGIN as i32);
            screen
                .view(canvas.width(), canvas.height())
                .draw(canvas, bar.held());
            window.present();
        }
        if try_wait_pid(shell).is_ok() {
            return Ok(());
        }
    }
}

fn resize(screen: &mut Screen, width: i32, height: i32) {
    let margins = 2 * MARGIN as i32;
    screen.resize(width - margins, height - margins);
}

/// Answers a program. Returns whether the picture changed.
fn serve(msg: &IpcMessage, screen: &mut Screen, input: &mut Input) -> bool {
    match msg.tag {
        MSG_UART_WRITE => {
            screen.write(msg.payload());
            let mut reply = IpcMessage::new(MSG_UART_ACK);
            reply.len = msg.payload().len() as u32;
            let _ = port_reply(msg, &reply);
            true
        }
        MSG_UART_READ if msg.flags & UART_READ_WAIT != 0 && input.len == 0 => {
            // Only one program can wait. The previous one gets an empty answer.
            if let Some(previous) = input.reader.replace(*msg) {
                let _ = port_reply(&previous, &IpcMessage::new(MSG_UART_ACK));
            }
            false
        }
        _ => {
            input.answer(msg);
            false
        }
    }
}

/// Returns whether the picture changed.
fn react(event: Event, screen: &mut Screen, input: &mut Input) -> bool {
    match event {
        Event::Key(KeyCode::Char, ch) => {
            let mut bytes = [0; 4];
            let character = ch.encode_utf8(&mut bytes);
            character.bytes().for_each(|byte| input.push(byte));
        }
        Event::Key(KeyCode::CtrlC, _) => {
            let mut buffer = [0; CLIPBOARD_SIZE];
            let text = screen.selected_text(&mut buffer);
            if !text.is_empty() {
                let _ = client::copy(text);
            }
        }
        Event::Click { x, y, buttons: 1 } | Event::Drag { x, y, buttons: 1 } => {
            let margin = MARGIN as i32;
            let start = matches!(event, Event::Click { .. });
            screen.select(x - margin, y - margin, start);
            return true;
        }
        Event::Key(KeyCode::CtrlV, _) => {
            if let Ok(text) = client::paste(&mut [0; CLIPBOARD_SIZE]) {
                let enter = |byte| if byte == b'\n' { b'\r' } else { byte };
                text.bytes().for_each(|byte| input.push(enter(byte)));
            }
        }
        Event::Resize { width, height } => {
            resize(screen, width, height);
            return true;
        }
        Event::Settings => return true,
        Event::Key(KeyCode::Enter, _) => input.push(b'\r'),
        Event::Key(KeyCode::Backspace, _) => input.push(8),
        Event::Drop { path, .. } => path.bytes().for_each(|byte| input.push(byte)),
        Event::Scroll(steps) => {
            screen.scroll(i32::from(steps) * 3);
            return true;
        }
        _ => {}
    }
    false
}
