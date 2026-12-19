//! Turns things in three dimensions and measures how fast they are drawn.

use core::fmt::Write;

use libdelta::host3d::Host3dPainter;
use libdelta::{Result, Shm, uptime_ms};
use libdelta_ui::client::{Event, pixels};
use libdelta_ui::i18n::tr;
use libdelta_ui::{ACCENT_AMBER, BORDER, Canvas, MUTED, Rect, TEXT, Text, font};
use libgl::{Gl, Light, MatrixMode, Mode, ONE, Remote, Texture, Vertex, mul, sin_cos};

use crate::{EDGE, Labels, Page};

const SIDE: i32 = 190;
/// Largest picture.
const WIDTH: i32 = 560;
const HEIGHT: i32 = 400;
const SPACE: u32 = 0x0B1020;
const TEXTURE: usize = 64;
/// Parts of the ring, and of the circle that makes it.
const AROUND: i32 = 48;
const ACROSS: i32 = 24;
/// Cubes in each direction.
const CUBES: i32 = 5;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scene {
    Cube,
    Ring,
    Cubes,
}

pub struct Space {
    color: Shm,
    depth: Shm,
    /// With smooth edges.
    small: Shm,
    texture: Shm,
    scene: Scene,
    remote: Remote<Host3dPainter>,
    smooth: bool,
    /// Degrees that the user has turned it by, and where the pointer was.
    turned: (i32, i32),
    held: Option<(i32, i32)>,
    start: u64,
    shown: u64,
    since: u64,
    rate: u64,
}

impl Space {
    pub fn new() -> Result<Self> {
        let bytes = (WIDTH * HEIGHT * 4) as usize;
        let mut texture = Shm::new(TEXTURE * TEXTURE * 4)?;
        for (i, pixel) in pixels(&mut texture).iter_mut().enumerate() {
            let (x, y) = (i % TEXTURE, i / TEXTURE);
            let edge = [x, y].iter().any(|part| !(4..TEXTURE - 4).contains(part));
            *pixel = match (x / 8 + y / 8) % 2 {
                _ if edge => 0xFFD166,
                0 => 0xF4F6FF,
                _ => 0x5B7CFA,
            };
        }
        Ok(Self {
            color: Shm::new(4 * bytes)?,
            depth: Shm::new(4 * bytes)?,
            small: Shm::new(bytes)?,
            texture,
            remote: Remote::new(Host3dPainter::New),
            scene: Scene::Cube,
            smooth: true,
            turned: (0, 0),
            held: None,
            start: uptime_ms(),
            shown: 0,
            since: 0,
            rate: 0,
        })
    }

    fn render(&mut self, width: i32, height: i32) {
        let scale = if self.smooth { 2 } else { 1 };
        let count = (width * height * scale * scale) as usize;
        let color = &mut pixels(&mut self.color)[..count];
        let depth = &mut pixels(&mut self.depth)[..count];
        let mut gl = Gl::new(color, depth, (width * scale) as usize);
        gl.help(&mut self.remote);
        gl.clear_color(SPACE);
        gl.clear();
        gl.enable(libgl::DEPTH_TEST | libgl::CULL_FACE | libgl::LIGHTING);
        gl.light(Light {
            direction: [-ONE, ONE, ONE],
            ambient: ONE / 4,
            diffuse: ONE * 3 / 4,
            specular: if self.scene == Scene::Ring {
                ONE / 2
            } else {
                0
            },
            shininess: 4,
        });
        gl.matrix_mode(MatrixMode::Projection);
        gl.perspectivex(45 * ONE, width * ONE / height, ONE, 50 * ONE);
        gl.matrix_mode(MatrixMode::ModelView);
        gl.translatex(0, 0, -5 * ONE);
        gl.rotatex(self.turned.1 * ONE, ONE, 0, 0);
        gl.rotatex(self.turned.0 * ONE, 0, ONE, 0);
        let time = (uptime_ms().saturating_sub(self.start) % 72_000) as i64;
        // Forty degrees in a second.
        let angle = ((time * i64::from(ONE) * 40 / 1000) % (360 * i64::from(ONE))) as i32;
        gl.rotatex(angle, ONE / 3, ONE, 0);
        match self.scene {
            Scene::Cube => {
                if let Some(texture) = Texture::new(pixels(&mut self.texture), TEXTURE) {
                    gl.enable(libgl::TEXTURE_2D);
                    gl.bind_texture(texture);
                }
                cube(&mut gl, ONE, [0xFFFFFF; 3]);
            }
            Scene::Ring => ring(&mut gl),
            Scene::Cubes => {
                for i in 0..CUBES.pow(3) {
                    let place = [i % CUBES, i / CUBES % CUBES, i / CUBES / CUBES];
                    let [x, y, z] = place.map(|part| (part - CUBES / 2) * ONE / 2);
                    let [r, g, b] = place.map(|part| 70 + part as u32 * 45);
                    gl.push_matrix();
                    gl.translatex(x, y, z);
                    gl.rotatex(angle, 0, ONE, ONE);
                    cube(&mut gl, ONE / 7, [r << 16 | g << 8 | b; 3]);
                    gl.pop_matrix();
                }
            }
        }
        gl.finish();
        if self.smooth {
            let small = pixels(&mut self.small);
            libgl::halve(&pixels(&mut self.color)[..count], 2 * width as usize, small);
        }
    }

    fn triangles(&self) -> i32 {
        match self.scene {
            Scene::Cube => 12,
            Scene::Ring => AROUND * ACROSS * 2,
            Scene::Cubes => CUBES.pow(3) * 12,
        }
    }
}

/// `size` is half of its width. Opposite sides have the same color.
fn cube(gl: &mut Gl, size: i32, colors: [u32; 3]) {
    for (axis, color) in colors.into_iter().enumerate() {
        for side in [1, -1] {
            let corner = |across: i32, up: i32| {
                let mut position = [0; 3];
                position[axis] = side * size;
                position[(axis + 1) % 3] = side * across * size;
                position[(axis + 2) % 3] = up * size;
                let mut normal = [0; 3];
                normal[axis] = side * ONE;
                Vertex {
                    position,
                    normal,
                    color,
                    texture: [(1 + across) * ONE / 2, (1 - up) * ONE / 2],
                }
            };
            let corners = [corner(-1, 1), corner(-1, -1), corner(1, 1), corner(1, -1)];
            gl.draw_arrays(Mode::TriangleStrip, &corners);
        }
    }
}

fn ring(gl: &mut Gl) {
    for part in 0..AROUND {
        let strip: [Vertex; 2 * (ACROSS as usize + 1)] = core::array::from_fn(|i| {
            let around = sin_cos((part + i as i32 % 2) * 360 * ONE / AROUND);
            let across = sin_cos(i as i32 / 2 * 360 * ONE / ACROSS);
            let radius = ONE * 13 / 10 + across.1 / 2;
            Vertex {
                position: [mul(radius, around.1), mul(radius, around.0), across.0 / 2],
                normal: [mul(across.1, around.1), mul(across.1, around.0), across.0],
                color: 0xF4B41A,
                texture: [0; 2],
            }
        });
        gl.draw_arrays(Mode::TriangleStrip, &strip);
    }
}

impl Page for Space {
    fn buttons(&self) -> Labels {
        tr(
            ["Cube", "Ring", "125 cubes", "Smooth edges"],
            ["Kostka", "Pierścień", "125 kostek", "Gładkie krawędzie"],
        )
    }

    fn press(&mut self, button: usize) {
        match button {
            0 => self.scene = Scene::Cube,
            1 => self.scene = Scene::Ring,
            2 => self.scene = Scene::Cubes,
            _ => self.smooth = !self.smooth,
        }
        (self.shown, self.since) = (0, uptime_ms());
    }

    fn wait_ms(&self) -> u32 {
        0
    }

    fn event(&mut self, event: &Event) {
        match *event {
            Event::Click { x, y, .. } => self.held = Some((x, y)),
            Event::Drag { x, y, .. } => {
                if let Some((old_x, old_y)) = self.held.replace((x, y)) {
                    self.turned.0 = (self.turned.0 + (x - old_x) / 2) % 360;
                    self.turned.1 = (self.turned.1 + (y - old_y) / 2) % 360;
                }
            }
            Event::Release { .. } => self.held = None,
            _ => {}
        }
    }

    fn draw(&mut self, canvas: &mut Canvas, area: Rect) {
        let now = uptime_ms();
        if now - self.since >= 1000 {
            self.rate = self.shown * 1000 / (now - self.since);
            (self.shown, self.since) = (0, now);
        }
        self.shown += 1;
        let width = (area.w - SIDE - EDGE).clamp(64, WIDTH);
        let height = area.h.clamp(64, HEIGHT);
        self.render(width, height);
        let result = match self.smooth {
            true => &mut self.small,
            false => &mut self.color,
        };
        let picture = Rect::new(area.x, area.y, width, height);
        canvas.glass(picture, 12, &pixels(result)[..(width * height) as usize]);
        canvas.outline(picture, 12, BORDER);

        let x = area.x + area.w - SIDE;
        canvas.text(&font::BOLD, x, area.y, "OpenGL ES", ACCENT_AMBER);
        let lines = [
            (self.rate, tr("pictures per second", "obrazów na sekundę")),
            (self.triangles() as u64, tr("triangles", "trójkątów")),
        ];
        for (i, (number, label)) in (0..).zip(lines) {
            let mut text = Text::<64>::default();
            let _ = write!(text, "{number} {label}");
            canvas.text(&font::TEXT, x, area.y + 24 + i * 20, &text, TEXT);
        }
        let hint = tr("Drag it to turn it.", "Przeciągnij, aby obrócić.");
        canvas.text(&font::TEXT, x, area.y + 76, hint, MUTED);
        let source = tr("Drawn by the processor.", "Rysuje procesor.");
        canvas.text(&font::TEXT, x, area.y + 96, source, MUTED);
    }
}
