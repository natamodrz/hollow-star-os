#![no_std]
#![no_main]

//! Files as icons: on the desktop behind all windows, and in windows of their own.

mod items;
mod places;
mod view;

use libdelta::{println, uptime_ms};
use libdelta_ui::client::{Event, Window};
use view::View;

/// How often other programs' changes are looked for.
const REFRESH_MS: u64 = 1500;

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    let opened = Window::argument().and_then(|path| match &*path {
        "desktop" => Ok((Window::background()?, None)),
        path => Ok((
            Window::resizable("Files", 710, 400)?,
            Some(if path.is_empty() { "/" } else { path }.into()),
        )),
    });
    let (mut window, path) = match opened {
        Ok(opened) => opened,
        Err(code) => {
            println!("No window: error {code}");
            return 1;
        }
    };
    window.set_menus(view::menus);
    let mut canvas = window.canvas();
    let mut view = View::new(canvas.width(), canvas.height(), path);
    view.draw(&mut canvas);
    window.present();
    let mut refreshed = uptime_ms();
    loop {
        let event = window.event(250);
        if let Some(event) = event {
            if let Event::Hover { x, y } = event {
                window.pointer = view.pointer(x, y);
            }
            view.react(event);
        }
        let now = uptime_ms();
        if now - refreshed >= REFRESH_MS {
            refreshed = now;
            view.refresh();
        }
        let changed = view.take_change();
        if !changed.is_empty() {
            let mut canvas = window.canvas();
            canvas.set_clip(changed);
            view.draw(&mut canvas);
            window.present_part(changed);
        }
    }
}
