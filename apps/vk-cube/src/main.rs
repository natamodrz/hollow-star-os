#![no_std]
#![no_main]

//! A turning cube drawn with Vulkan (`userland/libvulkan`): the example of TBA-23. It goes through
//! the usual steps of a Vulkan program: instance, physical device, device, queue, pipeline,
//! command buffer, and a submit for every picture.

use core::fmt::Write;

use libdelta::delta_abi::KeyCode;
use libdelta::host3d::Host3dPainter;
use libdelta::{Result, Shm, println, uptime_ms};
use libdelta_ui::client::{Event, Window, pixels};
use libdelta_ui::i18n::tr;
use libdelta_ui::{BG, MUTED, Text, font};
use libvulkan::{
    API_VERSION_1_0, ApplicationInfo, CullMode, Framebuffer, GraphicsPipelineCreateInfo, Instance,
    Light, Matrix, ONE, PrimitiveTopology, PushConstants, Remote, Vertex,
};

const WIDTH: i32 = 420;
const HEIGHT: i32 = 340;
/// Height of the line of text under the picture.
const FOOT: i32 = 28;
const PICTURE: i32 = HEIGHT - FOOT;
/// The picture is drawn twice as large and halved, which smooths its edges.
const SCALE: i32 = 2;
const SPACE: u32 = 0x131926;
/// Gold, amber and slate blue sides.
const COLORS: [u32; 3] = [0xF4B41A, 0xFFD166, 0x5B7CFA];

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    match run() {
        Ok(()) => 0,
        Err(code) => {
            println!("VkCube ended: error {code}");
            1
        }
    }
}

fn run() -> Result<()> {
    let instance = Instance::create(&ApplicationInfo {
        application_name: "VkCube",
        api_version: API_VERSION_1_0,
    })
    .map_err(|_| -1isize)?;
    let [physical] = instance.enumerate_physical_devices();
    let device = physical.create_device(0).map_err(|_| -1isize)?;
    let mut queue = device.get_queue(0, 0).map_err(|_| -1isize)?;
    println!(
        "[vkcube] Vulkan device: {}",
        physical.properties().device_name
    );

    let vertices = cube();
    let indices = faces();
    let pipeline = device.create_graphics_pipeline(&GraphicsPipelineCreateInfo {
        topology: PrimitiveTopology::TriangleList,
        cull_mode: CullMode::Back,
        depth_test: true,
        light: Some(Light {
            direction: [-ONE, ONE, ONE],
            ambient: ONE / 3,
            diffuse: ONE * 3 / 4,
            specular: ONE / 3,
            shininess: 4,
        }),
        texture: None,
    });
    let large = (WIDTH * SCALE * PICTURE * SCALE) as usize;
    let mut color = Shm::new(large * 4)?;
    let mut depth = Shm::new(large * 4)?;
    let mut small = Shm::new((WIDTH * PICTURE * 4) as usize)?;

    let mut remote = Remote::new(Host3dPainter::New);
    let mut window = Window::open("VkCube", WIDTH as usize, HEIGHT as usize)?;
    let start = uptime_ms();
    let (mut frames, mut since, mut rate) = (0u64, start, 0u64);
    loop {
        let time = uptime_ms() - start;
        let angle = ((time as i64 * i64::from(ONE) * 45 / 1000) % (360 * i64::from(ONE))) as i32;
        let constants = PushConstants {
            projection: Matrix::perspective(45 * ONE, WIDTH * ONE / PICTURE, ONE, 50 * ONE),
            model_view: Matrix::moved(0, 0, -5 * ONE)
                .times(&Matrix::turned(angle / 2, [ONE, 0, 0]))
                .times(&Matrix::turned(angle, [0, ONE, ONE / 3])),
        };

        let mut commands = device.allocate_command_buffer();
        commands.begin();
        let recorded = commands
            .cmd_begin_render_pass(SPACE)
            .and_then(|()| commands.cmd_bind_pipeline(&pipeline))
            .and_then(|()| commands.cmd_bind_vertex_buffer(&vertices))
            .and_then(|()| commands.cmd_bind_index_buffer(&indices))
            .and_then(|()| commands.cmd_push_constants(&constants))
            .and_then(|()| commands.cmd_draw_indexed(indices.len() as u32, 0))
            .and_then(|()| commands.cmd_end_render_pass())
            .and_then(|()| commands.end());
        recorded.map_err(|_| -1isize)?;
        let mut framebuffer = Framebuffer {
            color: &mut pixels(&mut color)[..large],
            depth: &mut pixels(&mut depth)[..large],
            width: (WIDTH * SCALE) as usize,
            remote: Some(&mut remote),
        };
        queue
            .submit(&[&commands], &mut framebuffer)
            .map_err(|_| -1isize)?;
        libvulkan::halve(
            &pixels(&mut color)[..large],
            (WIDTH * SCALE) as usize,
            pixels(&mut small),
        );

        frames += 1;
        let now = uptime_ms();
        if now - since >= 1000 {
            rate = frames * 1000 / (now - since);
            frames = 0;
            since = now;
        }
        let mut canvas = window.canvas();
        canvas.fill(canvas.clip(), BG);
        canvas.image(0, 0, pixels(&mut small), WIDTH as usize);
        let mut text = Text::<96>::default();
        let _ = write!(
            text,
            "Vulkan 1.0 · {} · {rate} {}",
            match remote.works() {
                true => "GPU",
                false => tr("software", "programowo"),
            },
            tr("frames/s", "klatek/s")
        );
        canvas.text(&font::TEXT, 12, PICTURE + 6, &text, MUTED);
        window.present();
        if let Some(Event::Key(KeyCode::Esc, _)) = window.event(15) {
            device.wait_idle();
            return Ok(());
        }
    }
}

/// Four corners for each side, so that each side has its own normal and color.
fn cube() -> [Vertex; 24] {
    core::array::from_fn(|i| {
        let (face, corner) = (i / 4, i as i32 % 4);
        let (axis, side) = (face / 2, if face % 2 == 0 { 1 } else { -1 });
        let across = if corner & 2 == 0 { -1 } else { 1 };
        let up = if corner & 1 == 0 { 1 } else { -1 };
        let mut position = [0; 3];
        position[axis] = side * ONE;
        position[(axis + 1) % 3] = side * across * ONE;
        position[(axis + 2) % 3] = up * ONE;
        let mut normal = [0; 3];
        normal[axis] = side * ONE;
        Vertex {
            position,
            normal,
            color: COLORS[axis],
            texture: [0; 2],
        }
    })
}

/// Two triangles for each side, counter-clockwise from outside.
fn faces() -> [u16; 36] {
    core::array::from_fn(|i| {
        let face = (i / 6) as u16 * 4;
        face + [0, 1, 2, 2, 1, 3][i % 6]
    })
}
