#![no_std]
#![no_main]

//! Desktop server (`svc.desktop`): shows the windows of all programs, and passes keyboard and
//! pointer events on to them.

mod queue;
mod screen;
mod shell;
mod window;

use libdelta::delta_abi::{
    DESKTOP_POLL_WAIT, DesktopPacket, IpcMessage, KbdPacket, KeyCode, MSG_DESKTOP_ACK,
    MSG_DESKTOP_CONNECT, MSG_DESKTOP_EXIT_TO_SHELL, MSG_DESKTOP_LAUNCH, MSG_DESKTOP_POLL_KEY,
    MSG_DESKTOP_POWER, MSG_DESKTOP_PRESENT, MSG_DESKTOP_REFRESH_CFG, MSG_KBD_POINTER, MSG_KBD_READ,
    POINTER_FLAG_REPORT, POWER_CMD_REBOOT, PointerPacket, SVC_DESKTOP, SVC_KBD, errno, pack_msg,
    pointer_btn, unpack_msg,
};
use libdelta::{
    Result, Shm, port_call, port_create, port_recv_timeout, port_reply, println, reboot,
    service_lookup, service_register, spawn_elf, try_wait_pid, uptime_ms,
};
use libdelta_ui::Rect;
use queue::Event;
use screen::Screen;
use window::{Part, TITLE_HEIGHT, Window};

const MAX_WINDOWS: usize = 12;
const MAX_CHILDREN: usize = 16;
/// How often programs that ended are looked for.
const CLEANUP_MS: u64 = 500;

static TERMINAL: &[u8] = include_bytes!(env!("PROGRAM_TERMINAL"));
static SYSTEM: &[u8] = include_bytes!(env!("PROGRAM_SYSTEM"));

/// Start menu. The last entry restarts the computer.
const ENTRIES: [shell::Entry; 3] = [
    shell::Entry {
        icon: "▣",
        name: "Terminal",
        description: "Files, programs and commands",
    },
    shell::Entry {
        icon: "ⓘ",
        name: "System",
        description: "Computer, memory and disks",
    },
    shell::Entry {
        icon: "⏻",
        name: "Restart",
        description: "Restart the computer",
    },
];

/// What happens while the left button is held.
#[derive(Clone, Copy)]
enum Grab {
    None,
    /// Moves the top window, held at this point.
    Move(i32, i32),
    /// The top window gets the movements.
    Content,
}

struct Desktop {
    screen: Screen,
    /// From the lowest to the top one.
    windows: [Option<Window>; MAX_WINDOWS],
    last_number: u32,
    children: [Option<usize>; MAX_CHILDREN],
    running: bool,
    /// Selected entry of the open Start menu.
    menu: Option<usize>,
    help: bool,
    /// Position, once the pointer has moved.
    pointer: Option<(i32, i32)>,
    buttons: u8,
    grab: Grab,
    /// Title button under the pointer.
    hovered: Option<(u64, Part)>,
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    serve().map_or(1, |()| 0)
}

fn serve() -> Result<()> {
    let port = port_create(16)?;
    service_register(SVC_DESKTOP, port)?;
    let mut desktop = Desktop {
        screen: Screen::open()?,
        windows: [const { None }; MAX_WINDOWS],
        last_number: 0,
        children: [None; MAX_CHILDREN],
        running: false,
        menu: None,
        help: false,
        pointer: None,
        buttons: 0,
        grab: Grab::None,
        hovered: None,
    };
    let area = desktop.screen.area;
    println!("[screen] Desktop with {}x{} pixels", area.w, area.h);
    desktop.screen.change(area);
    // `init` takes our first answer as a sign that the screen driver has its memory too.
    desktop.draw();
    let (mut last_frame, mut last_cleanup) = (0, 0);
    loop {
        if let Ok(msg) = port_recv_timeout(port, 1) {
            desktop.request(&msg);
        }
        let now = uptime_ms();
        if now == last_frame {
            continue;
        }
        last_frame = now;
        if desktop.running {
            desktop.read_input();
        }
        if now - last_cleanup >= CLEANUP_MS {
            last_cleanup = now;
            desktop.cleanup();
        }
        desktop.draw();
        for window in desktop.windows.iter_mut().flatten() {
            window.answer_reader(now);
            if let Some(request) = window.presenter.take() {
                answer(&request, Ok(DesktopPacket::empty()));
            }
        }
    }
}

fn answer(request: &IpcMessage, result: Result<DesktopPacket>) {
    let packet = result.unwrap_or_else(|code| {
        let mut packet = DesktopPacket::empty();
        packet.status = code as i32;
        packet
    });
    let _ = port_reply(request, &pack_msg(MSG_DESKTOP_ACK, &packet));
}

impl Desktop {
    fn request(&mut self, msg: &IpcMessage) {
        let packet = unpack_msg::<DesktopPacket>(msg).unwrap_or(DesktopPacket::empty());
        let sender = msg.sender_pid;
        let result = match msg.tag {
            MSG_DESKTOP_CONNECT => self.connect(sender, &packet),
            MSG_DESKTOP_PRESENT | MSG_DESKTOP_POLL_KEY => {
                let screen = &mut self.screen;
                let mut windows = self.windows.iter_mut().flatten();
                match windows.find(|w| w.pid == sender) {
                    Some(window) if msg.tag == MSG_DESKTOP_PRESENT => {
                        let Rect { x, y, w, h } = window.content;
                        let whole = !core::mem::replace(&mut window.ready, true);
                        let changed = match packet.damage() {
                            Some((left, top, width, height)) if !whole => {
                                let [left, top, width, height] =
                                    [left, top, width, height].map(|v| v.min(1 << 16) as i32);
                                Rect::new(x + left, y + top, width, height)
                                    .intersect(Rect::new(x, y, w, h))
                            }
                            _ => Rect::new(x, y, w, h),
                        };
                        if whole {
                            screen.change(screen.area);
                        } else if window.visible() {
                            screen.change(changed);
                        }
                        window.presenter = Some(*msg);
                        return;
                    }
                    Some(window) => {
                        let wait = if msg.flags & DESKTOP_POLL_WAIT != 0 {
                            packet.arg
                        } else {
                            0
                        };
                        let now = uptime_ms();
                        window.read(*msg, now + wait);
                        return window.answer_reader(now);
                    }
                    None => Err(errno::ENOENT),
                }
            }
            MSG_DESKTOP_EXIT_TO_SHELL => {
                self.remove(sender);
                Ok(DesktopPacket::empty())
            }
            MSG_DESKTOP_LAUNCH => self.launch(packet.text_str()),
            MSG_DESKTOP_POWER if packet.arg == POWER_CMD_REBOOT as u64 => {
                reboot().map(|_| DesktopPacket::empty())
            }
            MSG_DESKTOP_REFRESH_CFG => {
                self.running = true;
                self.screen.change(self.screen.area);
                Ok(DesktopPacket::empty())
            }
            _ => Err(errno::ENOSYS),
        };
        answer(msg, result);
    }

    /// The first request tells the size of a window, and the second one brings its picture.
    fn connect(&mut self, pid: u64, request: &DesktopPacket) -> Result<DesktopPacket> {
        let screen = self.screen.area;
        let room = Rect::new(
            1,
            TITLE_HEIGHT,
            screen.w - 2,
            screen.h - TITLE_HEIGHT - shell::TASKBAR_HEIGHT - 1,
        );
        let mut reply = DesktopPacket::empty();
        let fit = |wanted: u32, most: i32| match wanted {
            0 => most,
            wanted => wanted.min(most as u32) as i32,
        };
        let (w, h) = (fit(request.width, room.w), fit(request.height, room.h));
        (reply.width, reply.height) = (w as u32, h as u32);
        if request.shm_id == 0 {
            return Ok(reply);
        }
        let frame = Shm::open(request.shm_id as usize)?;
        if frame.len() < (w * h * 4) as usize {
            return Err(errno::EINVAL);
        }
        self.remove(pid);
        self.last_number += 1;
        let free = self.windows.iter_mut().find(|w| w.is_none());
        let free = free.ok_or(errno::ENOMEM)?;
        // New windows do not hide each other completely.
        let shift = (self.last_number as i32 % 6 - 3) * 22;
        let place = |start: i32, room: i32, size: i32| {
            start + ((room - size) / 2 + shift).clamp(0, (room - size).max(0))
        };
        let content = Rect::new(place(room.x, room.w, w), place(room.y, room.h, h), w, h);
        *free = Some(Window::new(pid, self.last_number, request, frame, content));
        Ok(reply)
    }

    fn launch(&mut self, name: &str) -> Result<DesktopPacket> {
        let program = match name {
            "Terminal" => TERMINAL,
            "System" => SYSTEM,
            _ => return Err(errno::ENOENT),
        };
        let free = self.children.iter_mut().find(|c| c.is_none());
        *free.ok_or(errno::ENOMEM)? = Some(spawn_elf(name, program)?);
        Ok(DesktopPacket::empty())
    }

    fn remove(&mut self, pid: u64) {
        let found = self.windows.iter().flatten().position(|w| w.pid == pid);
        if let Some(i) = found {
            self.windows[i] = None;
            self.windows[i..].rotate_left(1);
            self.grab = Grab::None;
            self.screen.change(self.screen.area);
        }
    }

    /// Forgets programs that ended without closing their window.
    fn cleanup(&mut self) {
        let ended = |pid| !matches!(try_wait_pid(pid), Err(errno::EAGAIN | errno::EPERM));
        for i in 0..MAX_CHILDREN {
            if let Some(pid) = self.children[i]
                && ended(pid)
            {
                self.children[i] = None;
                self.remove(pid as u64);
            }
        }
        for i in (0..MAX_WINDOWS).rev() {
            if let Some(pid) = self.windows[i].as_ref().map(|w| w.pid)
                && !self.children.contains(&Some(pid as usize))
                && ended(pid as usize)
            {
                self.remove(pid);
            }
        }
    }

    /// Top window that can be seen.
    fn focus(&self) -> Option<usize> {
        let visible = |w: &Option<Window>| w.as_ref().is_some_and(Window::visible);
        self.windows.iter().rposition(visible)
    }

    fn focused(&mut self) -> Option<&mut Window> {
        let index = self.focus()?;
        self.windows[index].as_mut()
    }

    /// Shows window `index` above all others.
    fn raise(&mut self, index: usize) {
        if let Some(window) = &mut self.windows[index] {
            window.minimized = false;
        }
        let count = self.windows.iter().flatten().count();
        self.windows[index..count].rotate_left(1);
        self.screen.change(self.screen.area);
    }

    /// Number of taskbar buttons, and the window behind button `position`.
    fn task(&self, position: usize) -> (usize, Option<usize>) {
        let mut numbers = [u32::MAX; MAX_WINDOWS];
        let mut count = 0;
        for window in self.windows.iter().flatten() {
            if window.ready && !window.closing {
                numbers[count] = window.number;
                count += 1;
            }
        }
        numbers.sort_unstable();
        let number = numbers.get(position).copied().unwrap_or(u32::MAX);
        let find = |w: &Option<Window>| w.as_ref().is_some_and(|w| w.number == number);
        (count, self.windows.iter().position(find))
    }

    fn set_menu(&mut self, selected: Option<usize>) {
        self.menu = selected;
        let menu = shell::menu_area(self.screen.area, ENTRIES.len());
        self.screen.change(menu);
        self.screen.change(shell::taskbar_area(self.screen.area));
    }

    fn set_help(&mut self, open: bool) {
        self.help = open;
        self.screen.change(shell::help_area(self.screen.area));
    }

    fn choose(&mut self, entry: usize) {
        self.set_menu(None);
        let name = ENTRIES[entry].name;
        let result = if name == "Restart" {
            reboot().map(drop)
        } else {
            self.launch(name).map(drop)
        };
        if let Err(code) = result {
            println!("[screen] {name} did not start: error {code}");
        }
    }

    fn read_input(&mut self) {
        let Ok(input) = service_lookup(SVC_KBD) else {
            return;
        };
        while let Ok(reply) = port_call(input, &IpcMessage::new(MSG_KBD_READ))
            && let Some(key) = unpack_msg::<KbdPacket>(&reply)
            && key.kind != 0
        {
            self.key(KeyCode::from_u8(key.kind), key.ch);
        }
        while let Ok(reply) = port_call(input, &IpcMessage::new(MSG_KBD_POINTER))
            && let Some(report) = unpack_msg::<PointerPacket>(&reply)
            && report.flags & POINTER_FLAG_REPORT != 0
        {
            self.move_pointer(&report);
        }
    }

    fn key(&mut self, key: KeyCode, ch: u8) {
        if self.help {
            return self.set_help(false);
        }
        match key {
            KeyCode::F1 => return self.set_help(true),
            KeyCode::Super => return self.set_menu(self.menu.is_none().then_some(0)),
            _ => {}
        }
        if let Some(selected) = self.menu {
            let last = ENTRIES.len() - 1;
            match key {
                KeyCode::Up => self.set_menu(Some(selected.checked_sub(1).unwrap_or(last))),
                KeyCode::Down | KeyCode::Tab => {
                    self.set_menu(Some(if selected == last { 0 } else { selected + 1 }));
                }
                KeyCode::Enter => self.choose(selected),
                KeyCode::Esc => self.set_menu(None),
                _ => {}
            }
            return;
        }
        match key {
            // The lowest window comes up, so repeating it shows all of them.
            KeyCode::AltTab => {
                let open = |w: &Option<Window>| w.as_ref().is_some_and(|w| w.ready && !w.closing);
                if let Some(lowest) = self.windows.iter().position(open) {
                    self.raise(lowest);
                }
            }
            KeyCode::CtrlQ => self.close_focused(),
            _ => match self.focused() {
                Some(window) => window.send(Event::key(key, ch)),
                None if matches!(key, KeyCode::Enter | KeyCode::Esc) => self.set_menu(Some(0)),
                None => {}
            },
        }
    }

    fn close_focused(&mut self) {
        if let Some(window) = self.focused() {
            window.close();
            self.screen.change(self.screen.area);
        }
    }

    fn move_pointer(&mut self, report: &PointerPacket) {
        let screen = self.screen.area;
        let (old_x, old_y) = self.pointer.unwrap_or((screen.w / 2, screen.h / 2));
        let x = (old_x + i32::from(report.x)).clamp(0, screen.w - 1);
        let y = (old_y + i32::from(report.y)).clamp(0, screen.h - 1);
        if self.pointer != Some((x, y)) {
            self.screen.change(shell::pointer_area(old_x, old_y));
            self.screen.change(shell::pointer_area(x, y));
            self.pointer = Some((x, y));
        }
        let pressed = report.buttons & !self.buttons;
        let released = self.buttons & !report.buttons;
        self.buttons = report.buttons;

        match self.grab {
            Grab::Move(from_x, from_y) => self.drag(x - from_x, y - from_y),
            Grab::Content if (x, y) != (old_x, old_y) => {
                self.send_pointer(KeyCode::PointerDrag, report.buttons, x, y);
            }
            _ => {}
        }
        if released != 0 {
            if matches!(self.grab, Grab::Content) {
                self.send_pointer(KeyCode::PointerRelease, released, x, y);
            }
            self.grab = Grab::None;
        }
        if pressed != 0 {
            self.press(pressed, x, y);
        }
        if report.wheel != 0
            && let Some(index) = self.window_at(x, y)
            && let Some(window) = &mut self.windows[index]
        {
            window.send(Event::key(KeyCode::Scroll, report.wheel as u8));
        }
        self.hover(x, y);
    }

    /// Moves the top window so that its title bar starts here.
    fn drag(&mut self, x: i32, y: i32) {
        let screen = self.screen.area;
        let Some(window) = self.focused() else { return };
        let old = window.outer();
        window.content.x = x.clamp(80 - old.w, screen.w - 80) + 1;
        let lowest = screen.h - shell::TASKBAR_HEIGHT - TITLE_HEIGHT;
        window.content.y = y.clamp(0, lowest) + TITLE_HEIGHT;
        let new = window.outer();
        if old != new {
            let both = old.union(new).grow(window::SHADOW + 2);
            self.screen.change(both);
        }
    }

    fn send_pointer(&mut self, kind: KeyCode, buttons: u8, x: i32, y: i32) {
        if let Some(window) = self.focused() {
            let (x, y) = (x - window.content.x, y - window.content.y);
            let ch = buttons;
            window.send(Event { kind, ch, x, y });
        }
    }

    fn window_at(&self, x: i32, y: i32) -> Option<usize> {
        let hit = |w: &Option<Window>| {
            w.as_ref()
                .is_some_and(|w| w.visible() && w.part(x, y).is_some())
        };
        self.windows.iter().rposition(hit)
    }

    fn press(&mut self, buttons: u8, x: i32, y: i32) {
        let screen = self.screen.area;
        if self.help {
            return self.set_help(false);
        }
        if self.menu.is_some() {
            let menu = shell::menu_area(screen, ENTRIES.len());
            let hit = (0..ENTRIES.len()).find(|i| shell::menu_row(menu, *i).contains(x, y));
            return match hit {
                Some(entry) => self.choose(entry),
                None if menu.contains(x, y) => {}
                None => self.set_menu(None),
            };
        }
        if shell::taskbar_area(screen).contains(x, y) {
            let (count, _) = self.task(0);
            if shell::start_button(screen).contains(x, y) {
                self.set_menu(Some(0));
            } else if shell::help_button(screen).contains(x, y) {
                self.set_help(true);
            } else if let Some(position) =
                (0..count).find(|i| shell::task_button(screen, *i, count).contains(x, y))
                && let Some(index) = self.task(position).1
            {
                if self.focus() == Some(index) {
                    self.minimize(index);
                } else {
                    self.raise(index);
                }
            }
            return;
        }
        let Some(index) = self.window_at(x, y) else {
            return;
        };
        if self.focus() != Some(index) {
            self.raise(index);
        }
        let Some(index) = self.focus() else { return };
        let Some(window) = &mut self.windows[index] else {
            return;
        };
        match window.part(x, y) {
            Some(Part::Content) => {
                self.grab = Grab::Content;
                self.send_pointer(KeyCode::PointerClick, buttons, x, y);
            }
            _ if buttons & pointer_btn::LEFT == 0 => {}
            Some(Part::Title) => {
                let outer = window.outer();
                self.grab = Grab::Move(x - outer.x, y - outer.y);
            }
            Some(Part::Minimize) => self.minimize(index),
            Some(Part::Close) => self.close_focused(),
            None => {}
        }
    }

    fn minimize(&mut self, index: usize) {
        if let Some(window) = &mut self.windows[index] {
            window.minimized = true;
            self.screen.change(self.screen.area);
        }
    }

    /// Highlights what a click would choose.
    fn hover(&mut self, x: i32, y: i32) {
        if self.menu.is_some() {
            let menu = shell::menu_area(self.screen.area, ENTRIES.len());
            let hit = (0..ENTRIES.len()).find(|i| shell::menu_row(menu, *i).contains(x, y));
            if hit.is_some() && hit != self.menu {
                self.set_menu(hit);
            }
        }
        let window = self.window_at(x, y).and_then(|i| self.windows[i].as_ref());
        let hovered = window.and_then(|w| match w.part(x, y)? {
            part @ (Part::Close | Part::Minimize) => Some((w.pid, part)),
            _ => None,
        });
        if hovered != self.hovered {
            for pid in [hovered, self.hovered].into_iter().flatten().map(|h| h.0) {
                let mut windows = self.windows.iter().flatten();
                if let Some(window) = windows.find(|w| w.pid == pid) {
                    let outer = window.outer();
                    let title = Rect::new(outer.x, outer.y, outer.w, TITLE_HEIGHT);
                    self.screen.change(title);
                }
            }
            self.hovered = hovered;
        }
    }

    fn draw(&mut self) {
        for area in self.screen.take_changes() {
            if !area.is_empty() {
                self.draw_area(area);
                self.screen.show(area);
            }
        }
    }

    fn draw_area(&mut self, area: Rect) {
        let screen = self.screen.area;
        let focus = self.focus();
        // Nothing below a window that covers everything can be seen.
        let covers = |w: &Option<Window>| {
            w.as_ref()
                .is_some_and(|w| w.visible() && w.content.intersect(area) == area)
        };
        let lowest = self.windows.iter().rposition(covers);
        let (count, _) = self.task(0);
        let tasks: [Option<usize>; MAX_WINDOWS] = core::array::from_fn(|i| self.task(i).1);

        let mut canvas = self.screen.canvas();
        canvas.set_clip(area);
        if lowest.is_none() {
            let hint = match (self.running, count) {
                (false, _) => "Starting…",
                (true, 0) => "Press the Windows key or Enter to open Start",
                _ => "",
            };
            shell::wallpaper(&mut canvas, screen, hint);
        }
        let windows = self.windows.iter_mut().enumerate();
        for (i, window) in windows.skip(lowest.unwrap_or(0)) {
            let Some(window) = window.as_mut().filter(|w| w.visible()) else {
                continue;
            };
            let hovered = self.hovered.filter(|h| h.0 == window.pid).map(|h| h.1);
            window.draw(&mut canvas, focus == Some(i), hovered);
        }
        if !self.running {
            return;
        }
        let taskbar = shell::taskbar_area(screen);
        if !taskbar.intersect(area).is_empty() {
            shell::taskbar(&mut canvas, screen, self.menu.is_some());
            for (i, index) in tasks.into_iter().take(count).enumerate() {
                if let Some(window) = index.and_then(|i| self.windows[i].as_ref()) {
                    let button = shell::task_button(screen, i, count);
                    let focused = focus == index;
                    let minimized = window.minimized;
                    shell::task(&mut canvas, button, window.title(), focused, minimized);
                }
            }
        }
        if let Some(selected) = self.menu {
            shell::menu(&mut canvas, screen, &ENTRIES, selected);
        }
        if self.help {
            shell::help(&mut canvas, screen);
        }
        if let Some((x, y)) = self.pointer {
            shell::pointer(&mut canvas, x, y);
        }
    }
}
