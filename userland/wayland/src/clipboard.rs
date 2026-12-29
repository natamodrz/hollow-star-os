//! The clipboard (`wl_data_device`), selected text (`zwp_primary_selection_device_v1`),
//! binary image clipboard (`image/png`, `image/bmp`, `image/jpeg`), and drag-and-drop between
//! Wayland clients (`wl_data_device.start_drag`).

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
/// Supported image MIME types on the clipboard, best first.
pub const IMAGES: [&str; 3] = ["image/png", "image/bmp", "image/jpeg"];
/// Longest text that is passed on.
const LONGEST_TEXT: usize = 1024 * 1024;
/// Longest image that is kept on the clipboard (4 MiB).
const LONGEST_IMAGE: usize = 4 * 1024 * 1024;

/// Which selection is meant.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Clipboard,
    Selected,
}

/// Whether a `wl_data_offer` belongs to a selection or an active drag-and-drop session.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum OfferKind {
    Selection(Kind),
    Drag,
}

/// Active drag-and-drop session between Wayland clients.
pub struct Drag {
    pub origin_client: usize,
    pub source: u32,
    pub actions: u32,
    pub mimes: Vec<String>,
    pub target: Option<Place>,
    pub offer: Option<u32>,
    pub accepted: Option<String>,
    pub chosen_action: u32,
    pub dropped: bool,
}

/// Data on its way through a pipe.
pub struct Transfer {
    pub fd: Owned,
    data: Vec<u8>,
    way: Way,
}

enum Way {
    /// Text from the program that has copied it.
    In(Kind),
    /// Binary image from the program that has copied it.
    InImage(String),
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
            Way::In(_) | Way::InImage(_) => {
                let limit = match self.way {
                    Way::InImage(_) => LONGEST_IMAGE,
                    _ => LONGEST_TEXT,
                };
                let mut part = [0; 4096];
                let count = sys::read_some(&self.fd, &mut part);
                self.data.extend_from_slice(&part[..count]);
                count == 0 || self.data.len() > limit
            }
            Way::Out(done) => match sys::write_some(&self.fd, &self.data[*done..]) {
                Io::Done(count) => {
                    *done += count;
                    *done >= self.data.len()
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
        let Some(Object::Source(_, names, _)) = client_data.get(source) else {
            return;
        };
        let best_text = TEXTS
            .iter()
            .find(|text| names.iter().any(|name| name == *text))
            .copied();
        let best_image = if kind == Kind::Clipboard {
            IMAGES
                .iter()
                .find(|img| names.iter().any(|name| name == *img))
                .copied()
        } else {
            None
        };
        self.sources.push((
            kind,
            Place {
                client,
                surface: source,
            },
        ));
        if kind == Kind::Clipboard && best_image.is_none() {
            self.clip_image = None;
            if let Some(x) = &mut self.x11 {
                x.set_image(None);
            }
        }
        if let Some(name) = best_text
            && let Some((from, to)) = sys::new_pipe()
        {
            let to = Rc::new(to);
            client_data.pass_shared(&to);
            client_data.event(source, send(kind)).text(name);
            self.transfers.push(Transfer {
                fd: from,
                data: Vec::new(),
                way: Way::In(kind),
            });
        }
        if let Some(mime) = best_image
            && let Some((from, to)) = sys::new_pipe()
        {
            let to = Rc::new(to);
            client_data.pass_shared(&to);
            client_data.event(source, send(kind)).text(mime);
            self.transfers.push(Transfer {
                fd: from,
                data: Vec::new(),
                way: Way::InImage(mime.into()),
            });
        }
    }

    /// Goes on with the transfer at this place in the list. Returns whether it is over.
    pub fn transfer(&mut self, index: usize) -> bool {
        if !self.transfers[index].go_on() {
            return false;
        }
        let data = core::mem::take(&mut self.transfers[index].data);
        match &self.transfers[index].way {
            Way::Out(_) => return true,
            Way::In(kind) => {
                let kind = *kind;
                let text = String::from_utf8_lossy(&data);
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
            }
            Way::InImage(mime) => {
                if !data.is_empty() && data.len() <= LONGEST_IMAGE {
                    let mime = mime.clone();
                    if mime == "image/png"
                        && let Some(x) = &mut self.x11
                    {
                        x.set_image(Some(data.clone()));
                    }
                    self.clip_image = Some((mime, data));
                    self.offer(Kind::Clipboard);
                }
            }
        }
        true
    }

    /// Stores a PNG image copied from an X11 client and advertises it to focused Wayland clients.
    pub fn set_clipboard_image(&mut self, mime: &str, bytes: Vec<u8>) {
        if bytes.is_empty() || bytes.len() > LONGEST_IMAGE {
            return;
        }
        self.clip_image = Some((mime.into(), bytes));
        self.offer(Kind::Clipboard);
    }

    fn text(&self, kind: Kind) -> String {
        match kind {
            Kind::Clipboard => screen::paste().unwrap_or_default(),
            Kind::Selected => self.selected.clone(),
        }
    }

    /// Tells the program with the keyboard that there is text or an image.
    pub fn offer(&mut self, kind: Kind) {
        let Some(focus) = self.focus else {
            return;
        };
        let has_text = !self.text(kind).is_empty();
        let image_mime = if kind == Kind::Clipboard {
            self.clip_image.as_ref().map(|(m, _)| m.as_str())
        } else {
            None
        };
        if let Some(client) = &mut self.clients[focus.client] {
            let is = |o: &Object| matches!(o, Object::DataDevice(k) if *k == kind);
            for device in client.all(is) {
                client.offer(device, kind, has_text, image_mime);
            }
        }
    }

    /// A program wants the clipboard data for `mime`.
    pub fn send_data(&mut self, kind: Kind, mime: &str, to: Owned) {
        let data = if kind == Kind::Clipboard
            && let Some((img_mime, bytes)) = &self.clip_image
            && img_mime == mime
        {
            bytes.clone()
        } else {
            self.text(kind).into_bytes()
        };
        if !data.is_empty() {
            to.never_wait();
            let way = Way::Out(0);
            self.transfers.push(Transfer { fd: to, data, way });
        }
    }

    // Drag and drop (`wl_data_device.start_drag`).

    pub fn start_drag(&mut self, client: usize, source: u32, _origin: u32, icon: u32) {
        self.drag_cancel();
        if source == 0 {
            return;
        }
        let Some(client_data) = &mut self.clients[client] else {
            return;
        };
        let Some(Object::Source(_, mimes, actions)) = client_data.get(source) else {
            return;
        };
        let mimes = mimes.clone();
        let actions = if *actions == 0 { 1 } else { *actions };
        if icon != 0
            && let Some(surface) = client_data.surface(icon)
            && surface.role == crate::surface::Role::None
        {
            surface.role = crate::surface::Role::DragIcon;
        }
        let drag = Drag {
            origin_client: client,
            source,
            actions,
            mimes,
            target: None,
            offer: None,
            accepted: None,
            chosen_action: 0,
            dropped: false,
        };
        self.drag = Some(drag);
        if let Some(under) = self.pointer {
            let (x, y) = self.at;
            self.drag_motion(under, x, y);
        }
    }

    /// Routes pointer motion during an active drag-and-drop session.
    pub fn drag_motion(&mut self, under: Place, x: i32, y: i32) {
        let Some(drag) = &self.drag else {
            return;
        };
        if drag.dropped {
            return;
        }
        let same = drag.target == Some(under);
        if same {
            let time = libdelta::uptime_ms() as u32;
            if let Some(client) = &mut self.clients[under.client] {
                let is = |o: &Object| matches!(o, Object::DataDevice(Kind::Clipboard));
                for device in client.all(is) {
                    client.event(device, 3).uint(time).fixed(x).fixed(y);
                }
            }
            return;
        }
        self.drag_leave();
        let serial = self.next_serial();
        let (mimes, actions) = match &self.drag {
            Some(drag) => (drag.mimes.clone(), drag.actions),
            None => return,
        };
        let mut new_offer = None;
        if let Some(client) = &mut self.clients[under.client] {
            let is = |o: &Object| matches!(o, Object::DataDevice(Kind::Clipboard));
            let devices = client.all(is);
            if let Some(&device) = devices.first()
                && let Some(offer) = client.add_own(Object::Offer(OfferKind::Drag))
            {
                client.event(device, 0).uint(offer);
                for mime in &mimes {
                    client.event(offer, 0).text(mime);
                }
                // `wl_data_offer.source_actions` (v3)
                client.event(offer, 1).uint(actions);
                client
                    .event(device, 1)
                    .uint(serial)
                    .uint(under.surface)
                    .fixed(x)
                    .fixed(y)
                    .uint(offer);
                new_offer = Some(offer);
            }
        }
        if let Some(drag) = &mut self.drag {
            drag.target = Some(under);
            drag.offer = new_offer;
            drag.accepted = None;
            drag.chosen_action = 0;
        }
    }

    /// Sends `wl_data_device.leave` to the current drag target, if any.
    pub fn drag_leave(&mut self) {
        let Some(drag) = &mut self.drag else {
            return;
        };
        let target = drag.target.take();
        drag.offer = None;
        drag.accepted = None;
        drag.chosen_action = 0;
        if let Some(target) = target
            && let Some(client) = &mut self.clients[target.client]
        {
            let is = |o: &Object| matches!(o, Object::DataDevice(Kind::Clipboard));
            for device in client.all(is) {
                client.event(device, 2);
            }
        }
    }

    /// Target accepted or rejected a MIME type (`wl_data_offer.accept`).
    pub fn drag_accept(&mut self, client: usize, mime: Option<String>) {
        let Some(drag) = &mut self.drag else {
            return;
        };
        if drag.target.is_none_or(|t| t.client != client) {
            return;
        }
        drag.accepted = mime.clone();
        let (origin, source) = (drag.origin_client, drag.source);
        if let Some(src_client) = &mut self.clients[origin]
            && matches!(src_client.get(source), Some(Object::Source(..)))
        {
            let ev = src_client.event(source, 0);
            match &mime {
                Some(m) => drop(ev.text(m)),
                None => drop(ev.uint(0)),
            }
        }
    }

    /// Target set preferred DnD actions (`wl_data_offer.set_actions`).
    pub fn drag_actions(&mut self, client: usize, dnd_actions: u32, preferred: u32) {
        let Some(drag) = &mut self.drag else {
            return;
        };
        if drag.target.is_none_or(|t| t.client != client) {
            return;
        }
        let common = drag.actions & dnd_actions;
        let chosen = if common & preferred != 0 {
            preferred
        } else if common & 1 != 0 {
            1 // copy
        } else if common & 2 != 0 {
            2 // move
        } else if common & 4 != 0 {
            4 // ask
        } else {
            0
        };
        drag.chosen_action = chosen;
        let (origin, source, offer) = (drag.origin_client, drag.source, drag.offer);
        if let Some(tgt_client) = &mut self.clients[client]
            && let Some(offer) = offer
        {
            tgt_client.event(offer, 2).uint(chosen);
        }
        if let Some(src_client) = &mut self.clients[origin]
            && matches!(src_client.get(source), Some(Object::Source(..)))
        {
            src_client.event(source, 5).uint(chosen);
        }
    }

    /// Pointer button released during a drag: drop if accepted, otherwise cancel.
    pub fn drag_drop(&mut self) {
        let Some(drag) = &mut self.drag else {
            return;
        };
        if drag.dropped {
            return;
        }
        let ok = drag.target.is_some()
            && drag.accepted.is_some()
            && (drag.chosen_action != 0 || drag.actions != 0);
        if !ok {
            self.drag_cancel();
            return;
        }
        drag.dropped = true;
        let target = drag.target.unwrap();
        let (origin, source) = (drag.origin_client, drag.source);
        if let Some(tgt_client) = &mut self.clients[target.client] {
            let is = |o: &Object| matches!(o, Object::DataDevice(Kind::Clipboard));
            for device in tgt_client.all(is) {
                tgt_client.event(device, 4);
            }
        }
        if let Some(src_client) = &mut self.clients[origin]
            && matches!(src_client.get(source), Some(Object::Source(..)))
        {
            // `wl_data_source.dnd_drop_performed` (v3)
            src_client.event(source, 3);
        }
    }

    /// Target calls `wl_data_offer.receive` on a drag offer: pass `fd` straight to the source.
    pub fn drag_receive(&mut self, client: usize, mime: &str, fd: Owned) {
        let Some(drag) = &self.drag else {
            return;
        };
        if drag.target.is_none_or(|t| t.client != client) {
            return;
        }
        let (origin, source) = (drag.origin_client, drag.source);
        if let Some(src_client) = &mut self.clients[origin]
            && matches!(src_client.get(source), Some(Object::Source(..)))
        {
            let fd = Rc::new(fd);
            src_client.pass_shared(&fd);
            src_client.event(source, 1).text(mime);
        }
    }

    /// Target calls `wl_data_offer.finish`: notify source and end drag.
    pub fn drag_finish(&mut self, client: usize) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        if drag.target.is_none_or(|t| t.client != client) {
            self.drag = Some(drag);
            return;
        }
        if let Some(src_client) = &mut self.clients[drag.origin_client]
            && matches!(src_client.get(drag.source), Some(Object::Source(..)))
        {
            // `wl_data_source.dnd_finished` (v3)
            src_client.event(drag.source, 4);
        }
    }

    /// Target destroyed the drag offer before calling `finish`.
    pub fn drag_offer_destroyed(&mut self, client: usize, offer: u32) {
        if self
            .drag
            .as_ref()
            .is_some_and(|d| d.target.is_some_and(|t| t.client == client) && d.offer == Some(offer))
        {
            self.drag_cancel();
        }
    }

    /// Cancels an active drag-and-drop session cleanly.
    pub fn drag_cancel(&mut self) {
        self.drag_leave();
        let Some(drag) = self.drag.take() else {
            return;
        };
        if let Some(src_client) = &mut self.clients[drag.origin_client]
            && matches!(src_client.get(drag.source), Some(Object::Source(..)))
        {
            src_client.event(drag.source, cancelled(Kind::Clipboard));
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
    Send(Kind, String, Owned),
    /// A new device hears what there is.
    Tell(Kind),
    StartDrag(u32, u32, u32),
    DragAccept(Option<String>),
    DragActions(u32, u32),
    DragReceive(String, Owned),
    DragFinish,
    DragOfferDestroyed(u32),
}

impl Client {
    fn offer(&mut self, device: u32, kind: Kind, has_text: bool, image_mime: Option<&str>) {
        let selection = match kind {
            Kind::Clipboard => 5,
            Kind::Selected => 1,
        };
        let any = has_text || image_mime.is_some();
        let offer = if any {
            self.add_own(Object::Offer(OfferKind::Selection(kind)))
        } else {
            None
        };
        if let Some(offer) = offer {
            self.event(device, 0).uint(offer);
            if has_text {
                for name in TEXTS {
                    self.event(offer, 0).text(name);
                }
            }
            if let Some(mime) = image_mime {
                self.event(offer, 0).text(mime);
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
                        self.add(new, Object::Source(kind, Vec::new(), 0))?;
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
            Some(Object::Source(_, names, actions)) => match code {
                0 => {
                    let name = args.text().ok_or(wrong)?;
                    if names.len() < 64 {
                        names.push(name.into());
                    }
                }
                1 => self.remove(id),
                2 => {
                    *actions = args.uint().ok_or(wrong)?;
                }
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
                    (Kind::Clipboard, 0) => {
                        let source = args.uint().ok_or(wrong)?;
                        let origin = args.uint().ok_or(wrong)?;
                        let icon = args.uint().ok_or(wrong)?;
                        let _serial = args.uint().ok_or(wrong)?;
                        if source != 0 && !matches!(self.get(source), Some(Object::Source(..))) {
                            return Err((DISPLAY, INVALID_OBJECT, "no source"));
                        }
                        return Ok(Then::StartDrag(source, origin, icon));
                    }
                    _ => return unknown,
                }
            }
            Some(Object::Offer(offer_kind)) => {
                let offer_kind = *offer_kind;
                match (offer_kind, code) {
                    (OfferKind::Selection(kind), 1) if kind == Kind::Clipboard => {
                        let mime = String::from(args.text().ok_or(wrong)?);
                        let fd = self.fds.pop_front().ok_or(wrong)?;
                        return Ok(Then::Send(kind, mime, fd));
                    }
                    (OfferKind::Selection(Kind::Selected), 0) => {
                        let mime = String::from(args.text().ok_or(wrong)?);
                        let fd = self.fds.pop_front().ok_or(wrong)?;
                        return Ok(Then::Send(Kind::Selected, mime, fd));
                    }
                    (OfferKind::Selection(Kind::Clipboard), 2)
                    | (OfferKind::Selection(Kind::Selected), 1) => self.remove(id),
                    (OfferKind::Selection(Kind::Clipboard), 0 | 3 | 4) => {}
                    (OfferKind::Drag, 0) => {
                        let _serial = args.uint().ok_or(wrong)?;
                        let mime = args.text().filter(|m| !m.is_empty()).map(String::from);
                        return Ok(Then::DragAccept(mime));
                    }
                    (OfferKind::Drag, 1) => {
                        let mime = String::from(args.text().ok_or(wrong)?);
                        let fd = self.fds.pop_front().ok_or(wrong)?;
                        return Ok(Then::DragReceive(mime, fd));
                    }
                    (OfferKind::Drag, 2) => {
                        self.remove(id);
                        return Ok(Then::DragOfferDestroyed(id));
                    }
                    (OfferKind::Drag, 3) => return Ok(Then::DragFinish),
                    (OfferKind::Drag, 4) => {
                        let dnd = args.uint().ok_or(wrong)?;
                        let pref = args.uint().ok_or(wrong)?;
                        return Ok(Then::DragActions(dnd, pref));
                    }
                    _ => return unknown,
                }
            }
            _ => return unknown,
        }
        Ok(Then::Nothing)
    }
}
