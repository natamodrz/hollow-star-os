//! Application lifecycle for Neutron: resizable window, topbar menus, transitions, and dialogs.

use libdelta::delta_abi::KeyCode;
use libdelta::{Result, uptime_ms};
use libdelta_ui::client::{Event, MenuBar, Pointer, Window};
use libdelta_ui::i18n::tr;
use libdelta_ui::{Rect, Text};

use crate::layout::Tree;
use crate::render;

/// Events delivered to a [`NeutronApp`] callback.
#[derive(Clone, Copy, Debug)]
pub enum AppEvent {
    Action(u32),
    Key(KeyCode, char),
    Resize(i32, i32),
    Settings,
}

/// Modal dialog state owned by [`NeutronApp`].
#[derive(Clone, Copy)]
pub struct Dialog {
    pub title: Text<48>,
    pub body: Text<160>,
}

/// High-level resizable window host for a Neutron application.
pub struct NeutronApp<const N: usize> {
    window: Window,
    tree: Tree<N>,
    hovered: Option<usize>,
    hover_start: u64,
    dialog: Option<Dialog>,
    dialog_ok: Rect,
}

impl<const N: usize> NeutronApp<N> {
    /// Opens a resizable window for a Neutron application (minimum size = `width` × `height`).
    pub fn open(title: &str, width: usize, height: usize) -> Result<Self> {
        let window = Window::growable(title, width, height)?;
        Ok(Self {
            window,
            tree: Tree::new(),
            hovered: None,
            hover_start: 0,
            dialog: None,
            dialog_ok: Rect::new(0, 0, 0, 0),
        })
    }

    /// Registers top-bar menus for this application.
    pub fn set_menus(&mut self, build: fn(&mut MenuBar)) {
        self.window.set_menus(build);
    }

    /// Shows a modal dialog box until the user clicks OK or presses Esc/Enter.
    pub fn show_dialog(&mut self, title: &str, body: &str) {
        self.dialog = Some(Dialog {
            title: Text::from(title),
            body: Text::from(body),
        });
    }

    /// Runs the Neutron event loop until `on_event` returns `false` or the window closes.
    pub fn run<S, FBuild, FEvent>(
        &mut self,
        state: &mut S,
        mut build: FBuild,
        mut on_event: FEvent,
    ) -> Result<()>
    where
        FBuild: FnMut(&S, &mut Tree<N>),
        FEvent: FnMut(&mut Self, &mut S, AppEvent) -> bool,
    {
        loop {
            let (w, h) = {
                let c = self.window.canvas();
                (c.width(), c.height())
            };
            let viewport = Rect::new(0, 0, w, h);
            self.tree.clear();
            build(state, &mut self.tree);
            self.tree.layout(viewport);

            let (alpha, animating) = self.hover_alpha();
            {
                let mut canvas = self.window.canvas();
                render::draw(&mut canvas, &self.tree, self.hovered, alpha);
                if let Some(dlg) = self.dialog {
                    let ok = tr("OK", "OK");
                    self.dialog_ok =
                        render::draw_dialog(&mut canvas, viewport, &dlg.title, &dlg.body, ok);
                }
            }
            self.window.present();

            let timeout = if animating { 16 } else { 60_000 };
            let Some(ev) = self.window.event(timeout) else {
                continue;
            };
            match ev {
                Event::Resize { width, height } => {
                    if !on_event(self, state, AppEvent::Resize(width, height)) {
                        return Ok(());
                    }
                }
                Event::Hover { x, y } => {
                    let next = if self.dialog.is_some() {
                        None
                    } else {
                        self.tree.hit(x, y)
                    };
                    if next != self.hovered {
                        self.hovered = next;
                        self.hover_start = uptime_ms();
                    }
                    let over_btn =
                        next.is_some() || (self.dialog.is_some() && self.dialog_ok.contains(x, y));
                    self.window.pointer = Pointer::hand(over_btn);
                }
                Event::Click { x, y, buttons } if buttons & 1 != 0 => {
                    if self.dialog.is_some() {
                        if self.dialog_ok.contains(x, y) {
                            self.dialog = None;
                        }
                        continue;
                    }
                    if let Some(idx) = self.tree.hit(x, y)
                        && let Some(action) = self.tree.get(idx).and_then(|n| n.action())
                        && !on_event(self, state, AppEvent::Action(action))
                    {
                        return Ok(());
                    }
                }
                Event::Key(KeyCode::Esc | KeyCode::Enter, _) if self.dialog.is_some() => {
                    self.dialog = None;
                }
                Event::Key(KeyCode::Settings, _) if !on_event(self, state, AppEvent::Settings) => {
                    return Ok(());
                }
                Event::Key(kind, ch)
                    if kind != KeyCode::Settings
                        && !on_event(self, state, AppEvent::Key(kind, ch)) =>
                {
                    return Ok(());
                }
                _ => {}
            }
        }
    }

    fn hover_alpha(&self) -> (u8, bool) {
        let Some(idx) = self.hovered else {
            return (0, false);
        };
        let ms = self.tree.get(idx).map_or(0, |n| n.style.transition_ms) as u64;
        if ms == 0 {
            return (255, false);
        }
        let elapsed = uptime_ms().saturating_sub(self.hover_start);
        if elapsed >= ms {
            (255, false)
        } else {
            (((elapsed * 255) / ms) as u8, true)
        }
    }
}
