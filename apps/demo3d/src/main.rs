#![no_std]
#![no_main]

//! Three small 3D scenes drawn with libgl by the processor (or the graphics
//! processor of the computer of a virtual machine): a torus in the light, a moving
//! surface of waves and planets around a sun. [1] [2] [3] or [Tab] choose the scene.

use core::fmt::Write;

use libdelta::delta_abi::{
    FB_FLIP_3D, FbPacket, GPU3D_FLAG_CLEAR, GPU3D_FLAG_VIEWPORT_NDC, GPU3D_MAGIC,
    GPU3D_VERTEX_OFFSET, Gpu3dHeader, KeyCode, MSG_FB_GET_INFO, MSG_FB_GPU_3D_DRAW, SVC_FB,
    pack_msg, unpack_msg,
};
use libdelta::host3d::Host3dPainter;
use libdelta::{Result, Shm, port_call, println, service_lookup, uptime_ms};
use libdelta_ui::client::{Event, Window, pixels};
use libdelta_ui::i18n::tr;
use libdelta_ui::{BG, MUTED, Rect, Text, font};
use libgl::{
    DEPTH_TEST, Fixed, Gl, LIGHTING, Light, MatrixMode, Mode, ONE, Remote, Vertex, mul, sin_cos,
};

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
    GpuTriangle,
}

impl Scene {
    fn name(self) -> &'static str {
        match self {
            Self::Torus => tr("Torus", "Torus"),
            Self::Waves => tr("Waves", "Fale"),
            Self::Planets => tr("Planets", "Planety"),
            Self::GpuTriangle => tr("GPU 3D", "GPU 3D"),
        }
    }

    fn next(self) -> Self {
        match self {
            Self::Torus => Self::Waves,
            Self::Waves => Self::Planets,
            Self::Planets => Self::GpuTriangle,
            Self::GpuTriangle => Self::Torus,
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
        Scene::GpuTriangle => {
            gl.disable(LIGHTING);
            gl.translatex(0, 0, -4 * ONE);
            gl.rotatex(turn(ms, 45), 0, 0, ONE);
            let tri = [
                Vertex {
                    position: [0, ONE, 0],
                    normal: [0, 0, ONE],
                    color: 0xF4B41A,
                    texture: [0, 0],
                },
                Vertex {
                    position: [-ONE, -ONE * 3 / 4, 0],
                    normal: [0, 0, ONE],
                    color: 0xFFD166,
                    texture: [0, 0],
                },
                Vertex {
                    position: [ONE, -ONE * 3 / 4, 0],
                    normal: [0, 0, ONE],
                    color: 0x5CE1E6,
                    texture: [0, 0],
                },
            ];
            gl.draw_elements(Mode::Triangles, &tri, &[0, 1, 2]);
        }
    }
}

fn has_gpu_3d() -> Option<usize> {
    let port = service_lookup(SVC_FB).ok()?;
    let reply = port_call(port, &pack_msg(MSG_FB_GET_INFO, &FbPacket::empty())).ok()?;
    let info: FbPacket = unpack_msg(&reply)?;
    (info.hw_active == FB_FLIP_3D).then_some(port)
}

/// Renders a rotating golden triangle on the Haswell `RCS0` 3D engine via `MSG_FB_GPU_3D_DRAW`.
fn draw_gpu_triangle(port: usize, gpu_shm: &mut Shm, out: &mut [u32], ms: u64) -> bool {
    let (sin_f, cos_f) = sin_cos(turn(ms, 45));
    let s = sin_f as f32 / ONE as f32;
    let c = cos_f as f32 / ONE as f32;
    let rot = |x: f32, y: f32| -> [f32; 2] { [x * c - y * s, x * s + y * c] };
    let color = [0.96_f32, 0.71, 0.10, 1.0];
    let p0 = rot(0.0, 0.7);
    let p1 = rot(-0.65, -0.55);
    let p2 = rot(0.65, -0.55);
    let verts: [[f32; 8]; 3] = [
        [
            p0[0], p0[1], 0.5, 1.0, color[0], color[1], color[2], color[3],
        ],
        [
            p1[0], p1[1], 0.5, 1.0, color[0], color[1], color[2], color[3],
        ],
        [
            p2[0], p2[1], 0.5, 1.0, color[0], color[1], color[2], color[3],
        ],
    ];
    let header = Gpu3dHeader {
        magic: GPU3D_MAGIC,
        width: WIDTH as u32,
        height: PICTURE as u32,
        vertex_count: 3,
        topology: 4, // TriList
        flags: GPU3D_FLAG_VIEWPORT_NDC | GPU3D_FLAG_CLEAR,
        clear_color: SPACE,
        solid_rgba: color,
    };
    let vert_bytes = 3 * 32;
    let pixels_off = (GPU3D_VERTEX_OFFSET + vert_bytes).next_multiple_of(64);
    let pixels_bytes = out.len() * 4;
    if gpu_shm.len() < pixels_off + pixels_bytes {
        return false;
    }
    // SAFETY: `gpu_shm` is sized to hold `Gpu3dHeader`, 3 vertices, and `out.len() * 4` pixels.
    unsafe {
        core::ptr::write_unaligned(gpu_shm.as_mut_ptr() as *mut Gpu3dHeader, header);
        core::ptr::copy_nonoverlapping(
            verts.as_ptr() as *const u8,
            gpu_shm.as_mut_ptr().add(GPU3D_VERTEX_OFFSET),
            vert_bytes,
        );
    }
    let mut req = FbPacket::empty();
    req.shm_id = gpu_shm.id() as u64;
    let Ok(reply) = port_call(port, &pack_msg(MSG_FB_GPU_3D_DRAW, &req)) else {
        return false;
    };
    let Some(ack) = unpack_msg::<FbPacket>(&reply) else {
        return false;
    };
    if ack.status != 0 {
        return false;
    }
    // SAFETY: `out` has `pixels_bytes` writable bytes and `gpu_shm` holds the rendered pixels.
    unsafe {
        core::ptr::copy_nonoverlapping(
            gpu_shm.as_ptr().add(pixels_off),
            out.as_mut_ptr() as *mut u8,
            pixels_bytes,
        );
    }
    true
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
    let mut remote = Remote::new(Host3dPainter::New);
    let gpu_port = has_gpu_3d();
    let mut gpu_shm = gpu_port.and_then(|port| {
        let shm = Shm::new(256 + size * 4).ok()?;
        shm.allow(port).ok()?;
        Some(shm)
    });
    let title = tr("3D demos", "Dema 3D");
    let mut window = Window::game(title, WIDTH as usize, HEIGHT as usize)?;
    let start = uptime_ms();
    let mut scene = Scene::Torus;
    let (mut frames, mut since, mut rate) = (0u64, start, 0u64);
    let mut bar_dirty = true;
    loop {
        let ms = uptime_ms() - start;
        let gpu_drew = if scene == Scene::GpuTriangle
            && let (Some(port), Some(shm)) = (gpu_port, gpu_shm.as_mut())
        {
            draw_gpu_triangle(port, shm, &mut pixels(&mut color)[..size], ms)
        } else {
            false
        };
        if !gpu_drew {
            let mut gl = Gl::new(
                &mut pixels(&mut color)[..size],
                &mut pixels(&mut depth)[..size],
                WIDTH as usize,
            );
            gl.help(&mut remote);
            gl.enable(DEPTH_TEST);
            gl.matrix_mode(MatrixMode::Projection);
            gl.load_identity();
            gl.perspectivex(45 * ONE, WIDTH * ONE / PICTURE, ONE / 2, 50 * ONE);
            draw(&mut gl, &mut meshes, scene, ms);
            gl.finish();
        }
        frames += 1;
        let now = uptime_ms();
        if now - since >= 1000 {
            (rate, frames, since) = (frames * 1000 / (now - since), 0, now);
            bar_dirty = true;
        }
        let mut canvas = window.canvas();
        canvas.image(0, 0, &pixels(&mut color)[..size], WIDTH as usize);
        if bar_dirty {
            canvas.fill(Rect::new(0, PICTURE, WIDTH, FOOT), BG);
            let mut text = Text::<120>::default();
            let backend = if remote.works() {
                "GPU"
            } else if gpu_port.is_some() {
                "GPU RCS0"
            } else {
                "CPU"
            };
            let _ = write!(
                text,
                "{} ({backend})  ·  {rate} {}  ·  [Tab] {}  [Esc] {}",
                scene.name(),
                tr("fps", "kl./s"),
                tr("Next", "Dalej"),
                tr("Close", "Zamknij")
            );
            canvas.text(&font::TEXT, 10, PICTURE + 7, &text, MUTED);
            bar_dirty = false;
            window.present();
        } else {
            window.present_part(Rect::new(0, 0, WIDTH, PICTURE));
        }
        match window.event(0) {
            Some(Event::Key(KeyCode::Esc, _)) => return Ok(()),
            Some(Event::Key(KeyCode::Tab, _) | Event::Click { .. }) => {
                scene = scene.next();
                bar_dirty = true;
            }
            Some(Event::Key(KeyCode::Char, '1')) => {
                scene = Scene::Torus;
                bar_dirty = true;
            }
            Some(Event::Key(KeyCode::Char, '2')) => {
                scene = Scene::Waves;
                bar_dirty = true;
            }
            Some(Event::Key(KeyCode::Char, '3')) => {
                scene = Scene::Planets;
                bar_dirty = true;
            }
            Some(Event::Key(KeyCode::Char, '4')) => {
                scene = Scene::GpuTriangle;
                bar_dirty = true;
            }
            _ => {}
        }
    }
}
