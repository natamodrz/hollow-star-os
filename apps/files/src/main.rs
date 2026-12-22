#![no_std]
#![no_main]

//! Files as icons: on the desktop behind all windows, and in windows of their own.

mod connect;
mod copy;
mod dialog;
mod items;
mod places;
mod spots;
mod view;
mod wallpaper;

use libdelta::delta_abi::{LAUNCH_COPY, LAUNCH_FACE, LAUNCH_INFO, LAUNCH_WALLPAPER};
use libdelta::{println, uptime_ms, yield_now};
use libdelta_ui::Rect;
use libdelta_ui::client::{Event, Window};
use view::View;

/// How often other programs' changes are looked for.
const REFRESH_MS: u64 = 1500;
/// Between two pictures of a moving wallpaper.
const MOVE_MS: u64 = 90;
const HIDDEN_MS: u64 = 1000;
/// Longest time between two pictures of a moving wallpaper on slow CPUs.
const SLOWEST_MS: u64 = 1000;
/// Maximum milliseconds spent on one wallpaper animation step before yielding to the next tick.
const STEP_BUDGET_MS: u64 = 35;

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
    if let Ok((_, path)) = &purpose
        && path.contains("://")
    {
        return usize::from(connect::run(path).is_err());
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
        let had_input = event.is_some();
        if let Some(event) = event {
            if let Event::Hover { x, y } = event {
                window.pointer = view.pointer(x, y);
            }
            view.react(event);
        }
        let now = uptime_ms();
        if had_input && view.movement.exists() {
            // Keep mouse and keyboard interaction completely smooth ahead of wallpaper frames.
            next_move = next_move.max(now + 200);
        }
        if now - refreshed >= REFRESH_MS {
            refreshed = now;
            view.refresh();
        }
        if view.movement.exists() && now >= next_move {
            let started = uptime_ms();
            let changes = view.movement.step(now);
            // Coalesce nearby dirty rects and paint them into the private backbuffer first so we
            // send only a few compositor IPCs instead of 16 back-to-back round-trips.
            let mut merged = [Rect::new(0, 0, 0, 0); 6];
            let mut count = 0usize;
            for area in changes.into_iter().filter(|area| !area.is_empty()) {
                let mut canvas = window.canvas();
                canvas.set_clip(area);
                view.draw(&mut canvas);
                let pad = Rect::new(area.x - 24, area.y - 24, area.w + 48, area.h + 48);
                if let Some(slot) = merged[..count]
                    .iter_mut()
                    .find(|r| !r.intersect(pad).is_empty())
                {
                    *slot = slot.union(area);
                } else if count < merged.len() {
                    merged[count] = area;
                    count += 1;
                } else {
                    merged[count - 1] = merged[count - 1].union(area);
                }
            }
            let mut visible = false;
            for area in &merged[..count] {
                visible |= window.present_part(*area);
                yield_now();
                if uptime_ms().saturating_sub(started) >= STEP_BUDGET_MS {
                    break;
                }
            }
            // Rests while hidden or busy. On slow CPUs cap wallpaper work to ~11% of CPU time
            // so windows, audio and mouse movement stay smooth.
            let spent = uptime_ms().saturating_sub(started);
            next_move = now
                + if visible {
                    MOVE_MS.max(spent * 8).min(SLOWEST_MS)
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
