#![no_std]
#![no_main]

//! Files as icons: on the desktop behind all windows, and in windows of their own.

mod copy;
mod dialog;
mod items;
mod places;
mod spots;
mod view;
mod wallpaper;

use libdelta::delta_abi::{LAUNCH_COPY, LAUNCH_FACE, LAUNCH_INFO, LAUNCH_WALLPAPER};
use libdelta::{println, uptime_ms};
use libdelta_ui::client::{Event, Window};
use view::View;

/// How often other programs' changes are looked for.
const REFRESH_MS: u64 = 1500;
/// Between two pictures of a moving wallpaper.
const MOVE_MS: u64 = 80;
const HIDDEN_MS: u64 = 1000;
/// Longest time between two pictures of a moving wallpaper.
const SLOWEST_MS: u64 = 400;
/// The same for the rays of the Aurora, whose steps would be seen.
const RAYS_MS: u64 = 160;

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    let purpose = Window::purpose();
    if let Ok((launch, text)) = &purpose
        && launch & 0xFFFF_FFFF == LAUNCH_COPY
    {
        return usize::from(copy::run(text).is_err());
    }
    if let Ok((launch @ (LAUNCH_WALLPAPER | LAUNCH_FACE), text)) = &purpose {
        return usize::from(wallpaper::run(text, *launch == LAUNCH_FACE).is_err());
    }
    if let Ok((launch, text)) = &purpose
        && launch & 0xFFFF_FFFF >= LAUNCH_INFO
    {
        return usize::from(dialog::run(*launch, text).is_err());
    }
    let opened = purpose.and_then(|(_, path)| match &*path {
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
    let mut next_move = 0_u64;
    loop {
        let wait = if view.movement.exists() {
            next_move.saturating_sub(uptime_ms()).clamp(1, 250)
        } else {
            250
        };
        let event = window.event(wait as u32);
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
        if view.movement.exists() && now >= next_move {
            let started = uptime_ms();
            let changes = view.movement.step(now);
            let mut visible = false;
            for area in changes.into_iter().filter(|area| !area.is_empty()) {
                let mut canvas = window.canvas();
                canvas.set_clip(area);
                view.draw(&mut canvas);
                visible |= window.present_part(area);
            }
            // Rests while windows hide it. On slow computers the dots move less often, so that
            // they take at most a fifth of the time and windows stay smooth.
            let spent = uptime_ms() - started;
            next_move = now
                + if visible {
                    let slowest = match view.movement.rays() {
                        Some(_) => RAYS_MS,
                        None => SLOWEST_MS,
                    };
                    MOVE_MS.max(spent * 5).min(slowest).max(spent * 2)
                } else {
                    HIDDEN_MS
                };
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
