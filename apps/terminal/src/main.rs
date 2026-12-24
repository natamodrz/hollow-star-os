#![no_std]
#![no_main]

//! Window with Bash (`/system/bin/bash`). All programs that the shell starts use this window as
//! their console, because the terminal offers them its own `svc.uart`. The kernel console
//! `star>` runs on the serial port, and here as the command `star`.

mod screen;
mod style;

use core::fmt::Write;

use libdelta::delta_abi::{
    CLIPBOARD_SIZE, IpcMessage, KeyCode, MSG_UART_ACK, MSG_UART_FOREGROUND, MSG_UART_MODE,
    MSG_UART_READ, MSG_UART_SIZE, MSG_UART_WRITE, ProcessInfo, SVC_UART, UART_ANSWER_EDITED, errno,
    signal,
};
use libdelta::{
    Result, port_create, port_recv_timeout, port_reply, service_register_for_children,
    try_wait_pid, uptime_ms,
};
use libdelta_ui::Text;
use libdelta_ui::client::{self, Event, Pointer, Window};
use libdelta_ui::i18n::tr;
use libdelta_ui::scroll::{self, ScrollBar};
use line_input::{ERASE, Input};
use screen::{CHARACTER_WIDTH, Follow, LINE_HEIGHT, Screen};

impl line_input::Screen for Screen {
    fn write(&mut self, bytes: &[u8]) {
        Screen::write(self, bytes);
    }
}

const MARGIN: usize = 8;
const COLUMNS: usize = 80;
const ROWS: usize = 25;

/// Items of the menu, with characters that no key has.
const SELECT_ALL: char = '\u{F001}';
const CLEAR: char = '\u{F002}';

/// The shell of every Terminal.
const BASH: &str = "/system/bin/bash";

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    run().map_or(1, |()| 0)
}

struct Terminal {
    input: Input,
    /// Process group that gets the signals of Ctrl+C and Ctrl+Z (`tcsetpgrp`), `0` = none yet.
    foreground: i64,
    /// `0` = Bash could not start.
    shell: usize,
    /// Where the mouse is, and the button that is held, for programs that use it.
    pointer: (i32, i32),
    held: Option<u8>,
}

fn run() -> Result<()> {
    let port = port_create(16)?;
    service_register_for_children(SVC_UART, port)?;
    let width = COLUMNS * CHARACTER_WIDTH + 2 * MARGIN;
    let mut window = Window::resizable("Terminal", width, ROWS * LINE_HEIGHT + 2 * MARGIN)?;
    window.reports_close = true;
    window.set_menus(|bar| {
        bar.menu(tr("Edit", "Edycja"))
            .item(tr("Copy\tCtrl+C", "Kopiuj\tCtrl+C"), KeyCode::CtrlC, '\0')
            .item(tr("Paste\tCtrl+V", "Wklej\tCtrl+V"), KeyCode::CtrlV, '\0')
            .item(
                tr("Select all", "Zaznacz wszystko"),
                KeyCode::Function,
                SELECT_ALL,
            )
            .item(tr("Clear", "Wyczyść"), KeyCode::Function, CLEAR);
    });
    let program = Window::argument()?;
    let started = start_bash(&program);
    let shell = *started.as_ref().unwrap_or(&0);
    // The shell and what it starts are a group of their own, apart from the desktop.
    if shell != 0 {
        let _ = libdelta::set_process_group(shell, 0);
    }

    let screen = Screen::new()?;
    resize(screen, window.canvas().width(), window.canvas().height());
    let mut terminal = Terminal {
        input: Input::new(),
        foreground: 0,
        shell,
        pointer: (0, 0),
        held: None,
    };
    if let Err(code) = started {
        let text = tr(
            "Bash cannot start from /system/bin/bash",
            "Bash nie może wystartować z /system/bin/bash",
        );
        let mut line = libdelta_ui::Text::<128>::default();
        let _ = core::fmt::Write::write_fmt(&mut line, format_args!("{text} (error {code}).\n"));
        screen.write(line.as_bytes());
    }
    let mut bar = ScrollBar::default();
    let mut changed = true;
    let mut last_look = 0;
    loop {
        let mut quiet = true;
        if let Ok(msg) = port_recv_timeout(port, 1) {
            changed |= serve(&msg, screen, &mut terminal);
            quiet = false;
        }
        let now = uptime_ms();
        // Programs wait for each answer, and showing the window takes longer than writing: while
        // they write without a break, only some of the pictures are shown.
        if now == last_look || (!quiet && now - last_look < BUSY_LOOK_MS) {
            continue;
        }
        last_look = now;
        let width = window.canvas().width();
        let pointer = |x, _| match x < width - scroll::WIDTH {
            true => Pointer::Text,
            false => Pointer::Arrow,
        };
        while let Some(event) = window.event_over(0, pointer) {
            if matches!(event, Event::Close) {
                hang_up(&terminal);
                return Ok(());
            }
            let view = screen.view(window.canvas().width(), window.canvas().height());
            if let Some(first) = bar.react(&event, &view) {
                screen.scroll(view.first - first);
                changed = true;
            } else {
                changed |= react(event, screen, &mut terminal);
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
        if shell != 0 && try_wait_pid(shell).is_ok() {
            return Ok(());
        }
    }
}

/// Time between two looks at the window while a program writes without a break.
const BUSY_LOOK_MS: u64 = 30;

/// Variables of shells started from disk. `TERMCAP` describes what [`Screen`] understands.
const ENVIRONMENT: [&str; 4] = [
    "PATH=/system/bin:/user/bin",
    "TERM=xterm-256color",
    "TERMCAP=xterm-256color|Hollow Star terminal:am:bs:km:mi:ms:co#80:li#25:Co#256:\
     le=^H:nd=\\E[C:up=\\E[A:do=^J:cr=^M:ce=\\E[K:cb=\\E[1K:cd=\\E[J:cl=\\E[H\\E[2J:\
     cm=\\E[%i%d;%dH:ho=\\E[H:cs=\\E[%i%d;%dr:sr=\\EM:al=\\E[L:dl=\\E[M:AL=\\E[%dL:DL=\\E[%dM:\
     im=\\E[4h:ei=\\E[4l:IC=\\E[%d@:dc=\\E[P:DC=\\E[%dP:ec=\\E[%dX:\
     so=\\E[7m:se=\\E[27m:us=\\E[4m:ue=\\E[24m:md=\\E[1m:mh=\\E[2m:mr=\\E[7m:me=\\E[m:\
     vi=\\E[?25l:ve=\\E[?25h:ti=\\E[?1049h:te=\\E[?1049l:ks=\\E[?1h:ke=\\E[?1l:kb=\\177:\
     ku=\\EOA:kd=\\EOB:kr=\\EOC:kl=\\EOD:kh=\\EOH:@7=\\EOF:kD=\\E[3~:kP=\\E[5~:kN=\\E[6~:\
     k1=\\EOP:k2=\\EOQ:k3=\\EOR:k4=\\EOS:k5=\\E[15~:k6=\\E[17~:k7=\\E[18~:k8=\\E[19~:\
     k9=\\E[20~:k;=\\E[21~:F1=\\E[23~:F2=\\E[24~:",
    "LANG=C",
];

/// Starts Bash. With `program` (a file opened in Files), Bash runs it first and then stays.
fn start_bash(program: &str) -> Result<usize> {
    let file = libdelta::fs::read(BASH)?;
    let first: &[&str] = match program.is_empty() {
        true => &[BASH],
        // `$0` keeps spaces in the path.
        false => &[BASH, "-c", "\"$0\"; exec /system/bin/bash", program],
    };
    // Arguments, an empty one, variables, an empty one (see `START_INFO`).
    let mut info = [0; 1024];
    let mut len = 0;
    let home = libdelta::fs::home();
    let (mut home_line, mut place_line) = (Text::<32>::default(), Text::<32>::default());
    let _ = write!(home_line, "HOME={}", &*home);
    let _ = write!(place_line, "PWD={}", &*home);
    let account: [&str; 3] = ["", &home_line, &place_line];
    let parts = first
        .iter()
        .chain(&account)
        .chain(ENVIRONMENT.iter())
        .chain([&"SHELL=/system/bin/bash", &""]);
    for text in parts {
        let place = info.get_mut(len..len + text.len());
        place.ok_or(errno::EINVAL)?.copy_from_slice(text.as_bytes());
        len += text.len();
        *info.get_mut(len).ok_or(errno::EINVAL)? = 0;
        len += 1;
    }
    libdelta::spawn_elf_with("bash", &file, &info[..len])
}

fn resize(screen: &mut Screen, width: i32, height: i32) {
    let margins = 2 * MARGIN as i32;
    screen.resize(width - margins, height - margins);
}

/// Answers a program. Returns whether the picture changed.
fn serve(msg: &IpcMessage, screen: &mut Screen, terminal: &mut Terminal) -> bool {
    let answer = |data: &[u8]| {
        let mut reply = IpcMessage::from_bytes(MSG_UART_ACK, data);
        reply.flags = UART_ANSWER_EDITED;
        let _ = port_reply(msg, &reply);
    };
    match msg.tag {
        MSG_UART_WRITE => {
            screen.write(msg.payload());
            let mut reply = IpcMessage::new(MSG_UART_ACK);
            reply.len = msg.payload().len() as u32;
            let _ = port_reply(msg, &reply);
            let answer = screen.take_answer();
            if !answer.is_empty() {
                terminal.input.type_bytes(answer.as_bytes(), screen);
            }
            true
        }
        MSG_UART_READ => terminal.input.request(msg, screen),
        MSG_UART_MODE => {
            terminal.input.set_mode(msg.flags);
            answer(&[]);
            false
        }
        MSG_UART_SIZE => {
            let [columns, rows] = screen.size().map(|n| n as u16);
            let mut size = [0; 4];
            size[..2].copy_from_slice(&columns.to_le_bytes());
            size[2..].copy_from_slice(&rows.to_le_bytes());
            answer(&size);
            false
        }
        MSG_UART_FOREGROUND => {
            if msg.flags == 1 {
                let mut group = [0; 8];
                group.copy_from_slice(&msg.data[..8]);
                terminal.foreground = i64::from_le_bytes(group);
            }
            answer(&terminal.foreground.to_le_bytes());
            false
        }
        _ => {
            let _ = port_reply(msg, &IpcMessage::new(MSG_UART_ACK));
            false
        }
    }
}

/// Bytes that a key without a character types, as on a VT100.
fn key_bytes(key: KeyCode, ch: char) -> Option<&'static [u8]> {
    const CONTROL: [u8; 32] = {
        let mut all = [0; 32];
        let mut i = 0;
        while i < 32 {
            all[i] = i as u8;
            i += 1;
        }
        all
    };
    let control = |letter: u8| &CONTROL[usize::from(letter & 0x1F)..][..1];
    Some(match key {
        KeyCode::Enter => b"\r",
        KeyCode::Backspace => &[ERASE],
        KeyCode::Tab => b"\t",
        KeyCode::Esc => b"\x1b",
        KeyCode::Up => b"\x1b[A",
        KeyCode::Down => b"\x1b[B",
        KeyCode::Right => b"\x1b[C",
        KeyCode::Left => b"\x1b[D",
        KeyCode::Home => b"\x1b[H",
        KeyCode::End => b"\x1b[F",
        KeyCode::Delete => b"\x1b[3~",
        KeyCode::PageUp => b"\x1b[5~",
        KeyCode::PageDown => b"\x1b[6~",
        KeyCode::F1 => b"\x1bOP",
        KeyCode::F2 => b"\x1bOQ",
        KeyCode::Function => match ch as u32 {
            3 => b"\x1bOR",
            4 => b"\x1bOS",
            5 => b"\x1b[15~",
            6 => b"\x1b[17~",
            7 => b"\x1b[18~",
            8 => b"\x1b[19~",
            9 => b"\x1b[20~",
            10 => b"\x1b[21~",
            11 => b"\x1b[23~",
            12 => b"\x1b[24~",
            _ => return None,
        },
        KeyCode::Ctrl if ch.is_ascii() => control(ch as u8),
        KeyCode::CtrlA => control(b'a'),
        KeyCode::CtrlF => control(b'f'),
        KeyCode::CtrlN => control(b'n'),
        KeyCode::CtrlS => control(b's'),
        KeyCode::CtrlX => control(b'x'),
        KeyCode::CtrlY => control(b'y'),
        _ => return None,
    })
}

/// Ctrl+C, Ctrl+Z or Ctrl+\: a signal for the programs in the foreground, or a character for a
/// program that reads keys itself.
fn signal_key(letter: u8, screen: &mut Screen, terminal: &mut Terminal) -> bool {
    if !terminal.input.signals() {
        return terminal.input.type_bytes(&[letter & 0x1F], screen);
    }
    let number = match letter {
        b'c' => signal::INT,
        b'z' => signal::TSTP,
        _ => signal::QUIT,
    };
    // The signal first, so that a reader that learns about it finds its handler has run.
    send_foreground(terminal, number, true);
    let shown = [b'^', letter.to_ascii_uppercase()];
    terminal.input.interrupt(&shown, screen)
}

/// The terminal goes away: the shell and the program in the foreground end, also if they are
/// stopped. Bash tells its other jobs.
fn hang_up(terminal: &Terminal) {
    for group in [terminal.foreground, terminal.shell as i64] {
        if group > 0 {
            let _ = libdelta::send_signal(-(group as isize), signal::HUP);
            let _ = libdelta::send_signal(-(group as isize), signal::CONT);
        }
    }
}

/// Sends a signal to the foreground group. A shell that does not set one (the built-in one)
/// does not get it; the programs that it started do.
fn send_foreground(terminal: &Terminal, number: u32, or_children: bool) {
    let group = terminal.foreground;
    if group > 0 && libdelta::send_signal(-(group as isize), number).is_ok() {
        return;
    }
    if !or_children {
        return;
    }
    let mut list = [ProcessInfo::default(); 64];
    let count = libdelta::processes(&mut list).unwrap_or(0);
    let list = &list[..count];
    let mut family = [0; 64];
    family[0] = terminal.shell;
    let mut len = 1;
    // Children, grandchildren and so on of the shell.
    let mut grew = true;
    while grew {
        grew = false;
        for process in list {
            let (pid, parent) = (process.pid as usize, process.parent as usize);
            if len < family.len()
                && family[..len].contains(&parent)
                && !family[..len].contains(&pid)
            {
                family[len] = pid;
                len += 1;
                grew = true;
            }
        }
    }
    for pid in &family[1..len] {
        let _ = libdelta::send_signal(*pid as isize, number);
    }
}

/// Bit in the number of a button: the mouse moved.
const MOVED: u8 = 32;
const NO_BUTTON: u8 = 3;
const WHEEL_UP: u8 = 64;

/// Tells the program about the mouse as xterm does, if it wants that: `None` if not, else whether
/// the picture changed.
fn mouse(event: &Event, screen: &mut Screen, terminal: &mut Terminal) -> Option<bool> {
    let number = |buttons: u8| match buttons {
        _ if buttons & 1 != 0 => 0,
        _ if buttons & 2 != 0 => 2,
        _ => 1,
    };
    let (Event::Click { x, y, .. }
    | Event::Drag { x, y, .. }
    | Event::Hover { x, y }
    | Event::Release { x, y, .. }) = *event
    else {
        let Event::Scroll(steps) = *event else {
            return None;
        };
        if screen.mouse.follow == Follow::Nothing {
            return None;
        }
        let button = WHEEL_UP + u8::from(steps < 0);
        let mut changed = false;
        for _ in 0..steps.unsigned_abs() {
            changed |= report(button, true, screen, terminal);
        }
        return Some(changed);
    };
    let cell = |(x, y): (i32, i32)| {
        let [columns, rows] = screen.size().map(|n| n as i32);
        (
            ((x - MARGIN as i32).div_euclid(CHARACTER_WIDTH as i32)).clamp(0, columns - 1),
            ((y - MARGIN as i32).div_euclid(LINE_HEIGHT as i32)).clamp(0, rows - 1),
        )
    };
    let place = cell((x, y));
    let moved = place != core::mem::replace(&mut terminal.pointer, place);
    let follow = screen.mouse.follow;
    if follow == Follow::Nothing {
        terminal.held = None;
        return None;
    }
    let (button, down) = match *event {
        Event::Click { buttons, .. } => {
            terminal.held = Some(number(buttons));
            (number(buttons), true)
        }
        Event::Release { .. } => (terminal.held.take()?, false),
        _ => {
            let wanted = match terminal.held {
                Some(_) => Follow::Drags,
                None => Follow::Moves,
            };
            if !moved || follow < wanted {
                return Some(false);
            }
            (MOVED + terminal.held.unwrap_or(NO_BUTTON), true)
        }
    };
    Some(report(button, down, screen, terminal))
}

/// Types what `button` did, for programs.
fn report(button: u8, down: bool, screen: &mut Screen, terminal: &mut Terminal) -> bool {
    let (column, row) = terminal.pointer;
    let mut text = Text::<32>::default();
    if screen.mouse.decimal {
        let end = if down { 'M' } else { 'm' };
        let _ = write!(text, "\x1b[<{button};{};{}{end}", column + 1, row + 1);
        return terminal.input.type_bytes(text.as_bytes(), screen);
    }
    // One byte each, from the space on; which button went up is not told.
    let button = if down { button } else { NO_BUTTON };
    let byte = |n: i32| (n + 33).min(255) as u8;
    let bytes = [0x1b, b'[', b'M', button + 32, byte(column), byte(row)];
    terminal.input.type_bytes(&bytes, screen)
}

/// Returns whether the picture changed.
fn react(event: Event, screen: &mut Screen, terminal: &mut Terminal) -> bool {
    if let Some(changed) = mouse(&event, screen, terminal) {
        return changed;
    }
    match event {
        Event::Key(KeyCode::Char, ch) => {
            let mut bytes = [0; 4];
            let character = ch.encode_utf8(&mut bytes);
            return terminal.input.type_bytes(character.as_bytes(), screen);
        }
        // Copies the selected text; without one it stops the program in the foreground.
        Event::Key(KeyCode::CtrlC, _) => {
            let mut buffer = [0; CLIPBOARD_SIZE];
            let text = screen.selected_text(&mut buffer);
            if text.is_empty() {
                return signal_key(b'c', screen, terminal);
            }
            let _ = client::copy(text);
        }
        Event::Key(KeyCode::CtrlZ, _) => return signal_key(b'z', screen, terminal),
        Event::Key(KeyCode::Ctrl, '\\') => return signal_key(b'\\', screen, terminal),
        Event::Click { x, y, buttons: 1 } | Event::Drag { x, y, buttons: 1 } => {
            let margin = MARGIN as i32;
            let start = matches!(event, Event::Click { .. });
            screen.select(x - margin, y - margin, start);
            return true;
        }
        Event::Key(KeyCode::CtrlV, _) => {
            if let Ok(text) = client::paste(&mut [0; CLIPBOARD_SIZE]) {
                let marks = match screen.marks_paste {
                    true => ["\x1b[200~", "\x1b[201~"],
                    false => [""; 2],
                };
                let mut changed = terminal.input.type_bytes(marks[0].as_bytes(), screen);
                for byte in text.bytes() {
                    let byte = if byte == b'\n' { b'\r' } else { byte };
                    changed |= terminal.input.type_bytes(&[byte], screen);
                }
                return terminal.input.type_bytes(marks[1].as_bytes(), screen) || changed;
            }
        }
        Event::Resize { width, height } => {
            resize(screen, width, height);
            send_foreground(terminal, signal::WINCH, false);
            return true;
        }
        Event::Settings => return true,
        Event::Key(KeyCode::Function, SELECT_ALL) => {
            screen.select_all();
            return true;
        }
        // Forgets the older lines, and Bash clears the rest.
        Event::Key(KeyCode::Function, CLEAR) => {
            screen.write(b"\x1b[3J");
            terminal.input.type_bytes(b"\x0c", screen);
            return true;
        }
        Event::Key(key, ch) if key_bytes(key, ch).is_some() => {
            let bytes = match key_bytes(key, ch).unwrap_or_default() {
                [0x1b, b'[', key @ (b'A'..=b'D' | b'F' | b'H')] if screen.application_keys => {
                    &[0x1b, b'O', *key]
                }
                bytes => bytes,
            };
            return terminal.input.type_bytes(bytes, screen);
        }
        Event::Drop { path, .. } => return terminal.input.type_bytes(path.as_bytes(), screen),
        // Editors and similar move their own text.
        Event::Scroll(steps) if screen.is_full() => {
            let key = if steps > 0 {
                KeyCode::Up
            } else {
                KeyCode::Down
            };
            for _ in 0..3 * steps.unsigned_abs() {
                react(Event::Key(key, '\0'), screen, terminal);
            }
            return true;
        }
        Event::Scroll(steps) => {
            screen.scroll(i32::from(steps) * 3);
            return true;
        }
        _ => {}
    }
    false
}
