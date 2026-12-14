#![no_std]
#![no_main]

//! Three small 3D scenes drawn with libgl by the processor: a torus in the light, a moving
//! surface of waves and planets around a sun. [1] [2] [3] or [Tab] choose the scene.

use core::fmt::Write;

use libdelta::delta_abi::KeyCode;
use libdelta::{Result, Shm, println, uptime_ms};
use libdelta_ui::client::{Event, Window, pixels};
use libdelta_ui::i18n::tr;
use libdelta_ui::{BG, MUTED, Text, font};
use libgl::{DEPTH_TEST, Fixed, Gl, LIGHTING, Light, MatrixMode, Mode, ONE, Vertex, mul, sin_cos};

const WIDTH: i32 = 440;
const HEIGHT: i32 = 330;
const FOOT: i32 = 28;
const PICTURE: i32 = HEIGHT - FOOT;
const SPACE: u32 = 0x000D_111C;

/// Rings and segments of the torus and the spheres.
const AROUND: usize = 24;
const ACROSS: usize = 12;
const MESH: usize = (AROUND + 1) * (ACROSS + 1);
const MESH_INDICES: usize = AROUND * ACROSS * 6;
/// Points along each side of the surface of waves.
const GRID: usize = 22;
const GRID_INDICES: usize = (GRID - 1) * (GRID - 1) * 6;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scene {
    Torus,
    Waves,
    Planets,
}

impl Scene {
    fn name(self) -> &'static str {
        match self {
            Self::Torus => tr("Torus", "Torus"),
            Self::Waves => tr("Waves", "Fale"),
            Self::Planets => tr("Planets", "Planety"),
        }
    }

    fn next(self) -> Self {
        match self {
            Self::Torus => Self::Waves,
            Self::Waves => Self::Planets,
            Self::Planets => Self::Torus,
        }
    }
}

/// Angle in degrees as [`Fixed`] of step `i` out of `steps` around a circle.
fn angle(i: usize, steps: usize) -> Fixed {
    (i as i64 * 360 * i64::from(ONE) / steps as i64) as Fixed
}

/// Triangles between rings of `ACROSS + 1` points.
fn mesh_indices(indices: &mut [u16; MESH_INDICES]) {
    let mut at = 0;
    for i in 0..AROUND {
        for j in 0..ACROSS {
            let a = (i * (ACROSS + 1) + j) as u16;
            let b = a + (ACROSS + 1) as u16;
            for index in [a, b, a + 1, a + 1, b, b + 1] {
                indices[at] = index;
                at += 1;
            }
        }
    }
}

/// A torus with rings of radius `ring` around a circle of radius `middle`.
fn torus(vertices: &mut [Vertex; MESH], middle: Fixed, ring: Fixed) {
    for i in 0..=AROUND {
        let (sin_u, cos_u) = sin_cos(angle(i, AROUND));
        for j in 0..=ACROSS {
            let (sin_v, cos_v) = sin_cos(angle(j, ACROSS));
            let normal = [mul(cos_u, cos_v), mul(sin_u, cos_v), sin_v];
            let reach = middle + mul(ring, cos_v);
            vertices[i * (ACROSS + 1) + j] = Vertex {
                position: [mul(reach, cos_u), mul(reach, sin_u), mul(ring, sin_v)],
                normal,
                // Golden, a little lighter on every second ring.
                color: if i % 2 == 0 { 0xF4B41A } else { 0xFFC93C },
                texture: [0, 0],
            };
        }
    }
}

/// A sphere of radius [`ONE`], which the matrix makes as large as needed.
fn sphere(vertices: &mut [Vertex; MESH], color: u32) {
    for i in 0..=AROUND {
        let (sin_u, cos_u) = sin_cos(angle(i, AROUND));
        for j in 0..=ACROSS {
            // From the south pole to the north pole.
            let (sin_v, cos_v) = sin_cos(angle(j, 2 * ACROSS) - 90 * ONE);
            let point = [mul(cos_u, cos_v), sin_v, mul(sin_u, cos_v)];
            vertices[i * (ACROSS + 1) + j] = Vertex {
                position: point,
                normal: point,
                color,
                texture: [0, 0],
            };
        }
    }
}

/// The surface of waves at time `ms`: its height comes from two waves that cross.
fn waves(vertices: &mut [Vertex; GRID * GRID], ms: u64) {
    let time = (ms % 36_000) as i64 * i64::from(ONE) / 100;
    for row in 0..GRID {
        for column in 0..GRID {
            let (x, z) = (
                column as i64 - GRID as i64 / 2,
                row as i64 - GRID as i64 / 2,
            );
            let (sin_a, _) = sin_cos((x * 30 * i64::from(ONE) + time) as Fixed);
            let (sin_b, _) = sin_cos((z * 24 * i64::from(ONE) + time * 3 / 2) as Fixed);
            let height = (sin_a + sin_b) / 4;
            // Deep blue in the valleys, amber on the tops.
            let level = ((height + ONE / 2) * 255 / ONE).clamp(0, 255) as u32;
            let color = (level << 16) | ((80 + level * 2 / 3) << 8) | (200 - level * 3 / 4);
            vertices[row * GRID + column] = Vertex {
                position: [(x as Fixed) * ONE / 4, height, (z as Fixed) * ONE / 4],
                normal: [0, ONE, 0],
                color,
                texture: [0, 0],
            };
        }
    }
}

fn grid_indices(indices: &mut [u16; GRID_INDICES]) {
    let mut at = 0;
    for row in 0..GRID - 1 {
        for column in 0..GRID - 1 {
            let a = (row * GRID + column) as u16;
            let b = a + GRID as u16;
            for index in [a, b, a + 1, a + 1, b, b + 1] {
                indices[at] = index;
                at += 1;
            }
        }
    }
}

/// Degrees after `ms` milliseconds at `per_second` degrees a second.
fn turn(ms: u64, per_second: i64) -> Fixed {
    ((ms as i64 * per_second * i64::from(ONE) / 1000) % (360 * i64::from(ONE))) as Fixed
}

struct Meshes {
    torus: [Vertex; MESH],
    sun: [Vertex; MESH],
    planet: [Vertex; MESH],
    mesh_indices: [u16; MESH_INDICES],
    waves: [Vertex; GRID * GRID],
    grid_indices: [u16; GRID_INDICES],
}

fn draw(gl: &mut Gl, meshes: &mut Meshes, scene: Scene, ms: u64) {
    gl.clear_color(SPACE);
    gl.clear();
    gl.matrix_mode(MatrixMode::ModelView);
    gl.load_identity();
    gl.light(Light {
        direction: [-ONE, ONE, ONE],
        ambient: ONE / 4,
        diffuse: ONE * 3 / 4,
        specular: ONE / 2,
        shininess: 4,
    });
    match scene {
        Scene::Torus => {
            gl.enable(LIGHTING);
            gl.translatex(0, 0, -5 * ONE);
            gl.rotatex(turn(ms, 40), ONE, 0, 0);
            gl.rotatex(turn(ms, 65), 0, ONE, ONE / 3);
            gl.draw_elements(Mode::Triangles, &meshes.torus, &meshes.mesh_indices);
        }
        Scene::Waves => {
            gl.disable(LIGHTING);
            waves(&mut meshes.waves, ms);
            gl.translatex(0, -ONE / 2, -6 * ONE);
            gl.rotatex(28 * ONE, ONE, 0, 0);
            gl.rotatex(turn(ms, 12), 0, ONE, 0);
            gl.draw_elements(Mode::Triangles, &meshes.waves, &meshes.grid_indices);
        }
        Scene::Planets => {
            gl.translatex(0, 0, -9 * ONE);
            gl.rotatex(20 * ONE, ONE, 0, 0);
            // The sun gives the light, so it is not lit itself.
            gl.disable(LIGHTING);
            gl.push_matrix();
            gl.rotatex(turn(ms, 10), 0, ONE, 0);
            gl.draw_elements(Mode::Triangles, &meshes.sun, &meshes.mesh_indices);
            gl.pop_matrix();
            gl.enable(LIGHTING);
            for (distance, size, speed, tint) in [
                (2 * ONE, ONE / 4, 60, 0x5CE1E6),
                (3 * ONE, ONE * 2 / 5, 35, 0x3FB950),
                (4 * ONE, ONE / 3, 20, 0xC48CFF),
            ] {
                let (sin, cos) = sin_cos(turn(ms, speed));
                // The light comes from the sun, in the middle.
                gl.light(Light {
                    direction: [-cos, 0, sin],
                    ambient: ONE / 6,
                    diffuse: ONE,
                    specular: ONE / 3,
                    shininess: 3,
                });
                for vertex in &mut meshes.planet {
                    vertex.color = tint;
                }
                gl.push_matrix();
                gl.translatex(mul(distance, cos), 0, -mul(distance, sin));
                gl.scalex(size, size, size);
                gl.draw_elements(Mode::Triangles, &meshes.planet, &meshes.mesh_indices);
                gl.pop_matrix();
            }
        }
    }
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    match run() {
        Ok(()) => 0,
        Err(code) => {
            println!("Demo3D ended: error {code}");
            1
        }
    }
}

fn run() -> Result<()> {
    let mut meshes = Meshes {
        torus: [Vertex::default(); MESH],
        sun: [Vertex::default(); MESH],
        planet: [Vertex::default(); MESH],
        mesh_indices: [0; MESH_INDICES],
        waves: [Vertex::default(); GRID * GRID],
        grid_indices: [0; GRID_INDICES],
    };
    torus(&mut meshes.torus, ONE * 3 / 2, ONE / 2);
    sphere(&mut meshes.sun, 0xFFD166);
    sphere(&mut meshes.planet, 0x5CE1E6);
    mesh_indices(&mut meshes.mesh_indices);
    grid_indices(&mut meshes.grid_indices);

    let size = (WIDTH * PICTURE) as usize;
    let mut color = Shm::new(size * 4)?;
    let mut depth = Shm::new(size * 4)?;
    let title = tr("3D demos", "Dema 3D");
    let mut window = Window::game(title, WIDTH as usize, HEIGHT as usize)?;
    let start = uptime_ms();
    let mut scene = Scene::Torus;
    let (mut frames, mut since, mut rate) = (0u64, start, 0u64);
    loop {
        let ms = uptime_ms() - start;
        {
            let mut gl = Gl::new(
                &mut pixels(&mut color)[..size],
                &mut pixels(&mut depth)[..size],
                WIDTH as usize,
            );
            gl.enable(DEPTH_TEST);
            gl.matrix_mode(MatrixMode::Projection);
            gl.load_identity();
            gl.perspectivex(45 * ONE, WIDTH * ONE / PICTURE, ONE / 2, 50 * ONE);
            draw(&mut gl, &mut meshes, scene, ms);
        }
        frames += 1;
        let now = uptime_ms();
        if now - since >= 1000 {
            (rate, frames, since) = (frames * 1000 / (now - since), 0, now);
        }
        let mut canvas = window.canvas();
        canvas.fill(canvas.clip(), BG);
        canvas.image(0, 0, &pixels(&mut color)[..size], WIDTH as usize);
        let mut text = Text::<120>::default();
        let _ = write!(
            text,
            "{}  ·  {rate} {}  ·  [Tab] {}  [Esc] {}",
            scene.name(),
            tr("pictures/s", "klatek/s"),
            tr("Next", "Dalej"),
            tr("Close", "Zamknij")
        );
        canvas.text(&font::TEXT, 10, PICTURE + 7, &text, MUTED);
        window.present();
        match window.event(1) {
            Some(Event::Key(KeyCode::Esc, _)) => return Ok(()),
            Some(Event::Key(KeyCode::Tab, _) | Event::Click { .. }) => scene = scene.next(),
            Some(Event::Key(KeyCode::Char, '1')) => scene = Scene::Torus,
            Some(Event::Key(KeyCode::Char, '2')) => scene = Scene::Waves,
            Some(Event::Key(KeyCode::Char, '3')) => scene = Scene::Planets,
            _ => {}
        }
    }
}
