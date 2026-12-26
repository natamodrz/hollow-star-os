//! The question whether an application may use the network. It needs no password: it is about a
//! program that already works for the account, but no other program can answer it.

use guardian_core::firewall::{self, RULES, RULES_MAX, Rule, Rules};
use guardian_core::signed::FOLDER;
use guardian_core::{Buffer, command};
use libdelta::delta_abi::{
    APP_NAME, IpcMessage, KeyCode, MSG_NET_RULE, SVC_NET, errno, pointer_btn,
};
use libdelta::{
    Result, fs, port_call, println, process_app, process_user, service_lookup, uptime_ms,
};
use libdelta_ui::client::{Event, Pointer, Window};
use libdelta_ui::i18n::tr;
use libdelta_ui::{Align, Canvas, MUTED, PANEL, Rect, TEXT, font, icons};

use crate::question::{BUTTON, Button, DEAF_MS, EDGE, ICON, LOOK_MS, WIDTH, button};
use crate::{Server, text_of};

const HEIGHT: i32 = 176;

struct Question<'a> {
    /// Its name and where it is.
    title: &'a str,
    place: &'a str,
    /// The answer that Enter gives.
    allow: bool,
}

impl Server {
    /// The network server asks for the application of process `pid`. If there is no answer, it asks
    /// again as long as the program waits.
    pub fn network(&mut self, pid: usize) {
        if self.asks {
            return;
        }
        let Ok(user) = process_user(pid) else { return };
        // Only the one who sits at the computer is asked, and only for programs of their own.
        let Some(session) = fs::session().filter(|now| user != 0 && now.user == user) else {
            return;
        };
        let mut name = [0; APP_NAME];
        let len = process_app(pid, &mut name).unwrap_or(0);
        let app = text_of(&name[..len]);
        if !firewall::is_app(app) {
            return;
        }
        // The rules may be newer than the question.
        let file = fs::read(RULES);
        let rules = Rules(file.as_deref().map_or("", text_of));
        let known = match rules.of(app) {
            Rule::Allow => Some(true),
            Rule::Block => Some(false),
            Rule::Ask => None,
        };
        let may = known.or_else(|| {
            self.asks = true;
            let answer = self.ask_network(app, pid, user);
            self.asks = false;
            println!("[guard]  network for {app}: {}", word(answer));
            let may = answer?;
            // Others answer for themselves, until the next start or change of the rules.
            if session.admin
                && let Err(code) = remember(app, may)
            {
                println!("[guard]  the rule was not saved: error {code}");
            }
            Some(may)
        });
        if let Some(may) = may {
            let mut answer = IpcMessage::from_bytes(MSG_NET_RULE, app.as_bytes());
            answer.flags = may.into();
            let _ = service_lookup(SVC_NET).and_then(|port| port_call(port, &answer));
        }
    }

    /// `None` if nobody answered.
    fn ask_network(&mut self, app: &str, pid: usize, user: u32) -> Option<bool> {
        libdelta_ui::settings::load();
        // Nothing in the name may look like something else.
        let mut title = Buffer::<256>::default();
        let mut place = Buffer::<512>::default();
        command::show(firewall::title(app), &mut title).ok()?;
        command::show(app, &mut place).ok()?;
        let mut question = Question {
            title: title.as_str(),
            place: place.as_str(),
            allow: false,
        };
        let mut window = Window::guardian(WIDTH as usize, HEIGHT as usize, user).ok()?;
        question.show(&mut window);
        let opened = uptime_ms();
        loop {
            if process_user(pid) != Ok(user) {
                return None;
            }
            let [block, allow] = buttons();
            let over = |x, y| Pointer::hand(block.contains(x, y) || allow.contains(x, y));
            if let Some(event) = window.event_over(LOOK_MS, over) {
                let early = uptime_ms() - opened < DEAF_MS;
                match event {
                    Event::Close => return None,
                    _ if early => {}
                    Event::Key(KeyCode::Esc, _) => return Some(false),
                    Event::Key(KeyCode::Enter, _) => return Some(question.allow),
                    Event::Key(KeyCode::Tab | KeyCode::Left | KeyCode::Right, _) => {
                        question.allow = !question.allow;
                    }
                    Event::Click { x, y, buttons }
                        if buttons & pointer_btn::LEFT != 0
                            && (allow.contains(x, y) || block.contains(x, y)) =>
                    {
                        return Some(allow.contains(x, y));
                    }
                    _ => {}
                }
                question.show(&mut window);
            }
            self.next(1);
        }
    }
}

impl Question<'_> {
    fn show(&self, window: &mut Window) {
        self.draw(&mut window.canvas());
        window.present();
    }

    fn draw(&self, canvas: &mut Canvas) {
        canvas.fill(canvas.clip(), PANEL);
        canvas.icon(&icons::GUARDIAN, EDGE, 8, ICON);
        let x = EDGE + ICON + 14;
        let title = tr("Allow the network?", "Zezwolić na sieć?");
        canvas.text(&font::TITLE, x, 12, title, TEXT);
        let text = tr(
            "This program wants to use the internet and your network.",
            "Ten program chce korzystać z internetu i Twojej sieci.",
        );
        canvas.text(&font::TEXT, x, 42, text, MUTED);
        let place = Rect::new(EDGE, 74, WIDTH - 2 * EDGE, 20);
        canvas.text_wrapped(&font::BOLD, place, self.title, TEXT, Align::Left);
        if self.place != self.title {
            let place = Rect::new(EDGE, 96, WIDTH - 2 * EDGE, 20);
            canvas.text_wrapped(&font::TEXT, place, self.place, MUTED, Align::Left);
        }
        let [block, allow] = buttons();
        let texts = [tr("Block", "Zablokuj"), tr("Allow", "Zezwól")];
        button(canvas, block, texts[0], Button::Plain, !self.allow);
        button(canvas, allow, texts[1], Button::Main, self.allow);
    }
}

/// Block and Allow.
fn buttons() -> [Rect; 2] {
    let (width, height) = BUTTON;
    let right = WIDTH - EDGE - width;
    [right - width - 10, right].map(|x| Rect::new(x, HEIGHT - EDGE - height, width, height))
}

fn remember(app: &str, may: bool) -> Result<()> {
    // They may have changed while the question was open.
    let file = match fs::read(RULES) {
        Err(code) if code != errno::ENOENT => return Err(code),
        file => file,
    };
    let rules = Rules(file.as_deref().map_or("", text_of));
    let mut text = Buffer::<RULES_MAX>::default();
    rules
        .with(app, Some(may), &mut text)
        .map_err(|_| errno::ENOMEM)?;
    let _ = fs::make_dir(FOLDER);
    fs::write(RULES, text.as_bytes())
}

/// For the system log.
fn word(answer: Option<bool>) -> &'static str {
    match answer {
        Some(true) => "allowed",
        Some(false) => "blocked",
        None => "not answered",
    }
}
