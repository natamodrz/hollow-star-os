//! The clipboard (`wl_data_device`) and the selected text (`zwp_primary_selection_device_v1`).
//! The clipboard is the one of the desktop, which has only text. The selected text stays here.

use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;

use libdelta::println;

use crate::client::{Client, DISPLAY, INVALID_METHOD, INVALID_OBJECT, Object, Refusal};
use crate::sys::{self, Io, Owned};
use crate::wire::Reader;
use crate::{Place, Server, screen};

/// Names of text, the best one first.
pub const TEXTS: [&str; 5] = [
    "text/plain;charset=utf-8",
    "UTF8_STRING",
    "text/plain",
    "TEXT",
    "STRING",
];
/// Longest text that is passed on.
const LONGEST: usize = 1024 * 1024;

/// Which of both is meant.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Clipboard,
    Selected,
}

/// Text on its way through a pipe.
pub struct Transfer {
    pub fd: Owned,
    text: Vec<u8>,
    way: Way,
}

enum Way {
    /// From the program that has copied it.
    In(Kind),
    /// To a program, which has so many bytes already.
    Out(usize),
}

impl Transfer {
    pub fn writes(&self) -> bool {
        matches!(self.way, Way::Out(_))
    }

    /// Returns whether it is over.
    fn go_on(&mut self) -> bool {
        match &mut self.way {
            Way::In(_) => {
                let mut part = [0; 4096];
                let count = sys::read_some(&self.fd, &mut part);
                self.text.extend_from_slice(&part[..count]);
                count == 0 || self.text.len() > LONGEST
            }
            Way::Out(done) => match sys::write_some(&self.fd, &self.text[*done..]) {
                Io::Done(count) => {
                    *done += count;
                    *done >= self.text.len()
                }
                Io::Later => false,
                Io::End => true,
            },
        }
    }
}

impl Server {
    /// A program has copied something, or takes it back with source 0.
    pub fn set_selection(&mut self, client: usize, kind: Kind, source: u32) {
        let old = self.sources.iter().position(|(k, _)| *k == kind);
        if let Some(old) = old {
            let (_, old) = self.sources.remove(old);
            if old
                != (Place {
                    client,
                    surface: source,
                })
                && let Some(client) = &mut self.clients[old.client]
                && matches!(client.get(old.surface), Some(Object::Source(..)))
            {
                client.event(old.surface, cancelled(kind));
            }
        }
        let Some(client_data) = &mut self.clients[client] else {
            return;
        };
        let Some(Object::Source(_, names)) = client_data.get(source) else {
            return;
        };
        let best = TEXTS
            .iter()
            .find(|text| names.iter().any(|name| name == *text));
        self.sources.push((
            kind,
            Place {
                client,
                surface: source,
            },
        ));
        // Pictures and the like stay in the program.
        let Some(name) = best else {
            return;
        };
        let Some((from, to)) = sys::new_pipe() else {
            return;
        };
        let to = Rc::new(to);
        client_data.pass_shared(&to);
        client_data.event(source, send(kind)).text(name);
        self.transfers.push(Transfer {
            fd: from,
            text: Vec::new(),
            way: Way::In(kind),
        });
    }

    /// Goes on with the transfer at this place in the list. Returns whether it is over.
    pub fn transfer(&mut self, index: usize) -> bool {
        if !self.transfers[index].go_on() {
            return false;
        }
        let Way::In(kind) = self.transfers[index].way else {
            return true;
        };
        let text = core::mem::take(&mut self.transfers[index].text);
        let text = String::from_utf8_lossy(&text);
        match kind {
            Kind::Selected => {
                self.selected = text.into_owned();
                self.offer(Kind::Selected);
            }
            Kind::Clipboard => {
                if let Err(code) = screen::copy(&text) {
                    println!(
                        "[wayland] The clipboard refuses {} bytes: {code}",
                        text.len()
                    );
                }
                self.offer(Kind::Clipboard);
            }
        }
        true
    }

    fn text(&self, kind: Kind) -> String {
        match kind {
            Kind::Clipboard => screen::paste().unwrap_or_default(),
            Kind::Selected => self.selected.clone(),
        }
    }

    /// Tells the program with the keyboard that there is text.
    pub fn offer(&mut self, kind: Kind) {
        let Some(focus) = self.focus else {
            return;
        };
        let any = !self.text(kind).is_empty();
        if let Some(client) = &mut self.clients[focus.client] {
            let is = |o: &Object| matches!(o, Object::DataDevice(k) if *k == kind);
            for device in client.all(is) {
                client.offer(device, kind, any);
            }
        }
    }

    /// A program wants the text.
    pub fn send_text(&mut self, kind: Kind, to: Owned) {
        let text = self.text(kind).into_bytes();
        if !text.is_empty() {
            to.never_wait();
            let way = Way::Out(0);
            self.transfers.push(Transfer { fd: to, text, way });
        }
    }
}

/// Numbers of the events that differ: both protocols are the same otherwise.
fn send(kind: Kind) -> u16 {
    match kind {
        Kind::Clipboard => 1,
        Kind::Selected => 0,
    }
}

fn cancelled(kind: Kind) -> u16 {
    send(kind) + 1
}

/// What the server has to do after a request.
pub enum Then {
    Nothing,
    Select(Kind, u32),
    Send(Kind, Owned),
    /// A new device hears what there is.
    Tell(Kind),
}

impl Client {
    fn offer(&mut self, device: u32, kind: Kind, any: bool) {
        let selection = match kind {
            Kind::Clipboard => 5,
            Kind::Selected => 1,
        };
        let offer = if any {
            self.add_own(Object::Offer(kind))
        } else {
            None
        };
        if let Some(offer) = offer {
            self.event(device, 0).uint(offer);
            for name in TEXTS {
                self.event(offer, 0).text(name);
            }
        }
        self.event(device, selection).uint(offer.unwrap_or(0));
    }

    /// Requests of the objects of this file.
    pub fn clipboard(&mut self, id: u32, code: u16, args: &mut Reader) -> Result<Then, Refusal> {
        let wrong = (DISPLAY, INVALID_METHOD, "wrong arguments");
        let unknown = Err((id, INVALID_METHOD, "unknown request"));
        match self.get_mut(id) {
            Some(Object::DataManager(kind)) => {
                let kind = *kind;
                match code {
                    0 => {
                        let new = args.uint().ok_or(wrong)?;
                        self.add(new, Object::Source(kind, Vec::new()))?;
                    }
                    1 => {
                        let new = args.uint().ok_or(wrong)?;
                        self.add(new, Object::DataDevice(kind))?;
                        return Ok(Then::Tell(kind));
                    }
                    2 if kind == Kind::Selected => self.remove(id),
                    _ => return unknown,
                }
            }
            Some(Object::Source(_, names)) => match code {
                0 => {
                    let name = args.text().ok_or(wrong)?;
                    if names.len() < 64 {
                        names.push(name.into());
                    }
                }
                1 => self.remove(id),
                // Actions for dragging.
                2 => {}
                _ => return unknown,
            },
            Some(Object::DataDevice(kind)) => {
                let kind = *kind;
                match (kind, code) {
                    (Kind::Clipboard, 1) | (Kind::Selected, 0) => {
                        let source = args.uint().ok_or(wrong)?;
                        if source != 0 && !matches!(self.get(source), Some(Object::Source(..))) {
                            return Err((DISPLAY, INVALID_OBJECT, "no source"));
                        }
                        return Ok(Then::Select(kind, source));
                    }
                    (Kind::Clipboard, 2) | (Kind::Selected, 1) => self.remove(id),
                    // Nothing can be dragged out of a window yet.
                    (Kind::Clipboard, 0) => {
                        let source = args.uint().ok_or(wrong)?;
                        if matches!(self.get(source), Some(Object::Source(..))) {
                            self.event(source, cancelled(kind));
                        }
                    }
                    _ => return unknown,
                }
            }
            Some(Object::Offer(kind)) => {
                let kind = *kind;
                match (kind, code) {
                    (Kind::Clipboard, 1) | (Kind::Selected, 0) => {
                        let fd = self.fds.pop_front();
                        return Ok(Then::Send(kind, fd.ok_or(wrong)?));
                    }
                    (Kind::Clipboard, 2) | (Kind::Selected, 1) => self.remove(id),
                    (Kind::Clipboard, 0 | 3 | 4) => {}
                    _ => return unknown,
                }
            }
            _ => return unknown,
        }
        Ok(Then::Nothing)
    }
}
