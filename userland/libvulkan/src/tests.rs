use super::*;

const SIZE: usize = 32;

fn device() -> Device {
    let instance = Instance::create(&ApplicationInfo {
        application_name: "test",
        api_version: API_VERSION_1_0,
    })
    .unwrap();
    let [physical] = instance.enumerate_physical_devices();
    assert_eq!(physical.properties().device_type, PhysicalDeviceType::Cpu);
    physical.create_device(0).unwrap()
}

fn vertex(x: Fixed, y: Fixed, color: u32) -> Vertex {
    Vertex {
        position: [x, y, 0],
        color,
        ..Vertex::default()
    }
}

#[test]
fn draws_a_triangle_into_the_framebuffer() {
    let device = device();
    let mut queue = device.get_queue(0, 0).unwrap();
    let pipeline = device.create_graphics_pipeline(&GraphicsPipelineCreateInfo {
        cull_mode: CullMode::None,
        ..Default::default()
    });
    let triangle = [
        vertex(-ONE, -ONE, 0xFF0000),
        vertex(ONE, -ONE, 0xFF0000),
        vertex(0, ONE, 0xFF0000),
    ];
    let mut commands = device.allocate_command_buffer();
    commands.begin();
    commands.cmd_begin_render_pass(0x000010).unwrap();
    commands.cmd_bind_pipeline(&pipeline).unwrap();
    commands.cmd_bind_vertex_buffer(&triangle).unwrap();
    commands.cmd_draw(3, 0).unwrap();
    commands.cmd_end_render_pass().unwrap();
    commands.end().unwrap();
    let (mut color, mut depth) = ([0u32; SIZE * SIZE], [0u32; SIZE * SIZE]);
    let mut framebuffer = Framebuffer {
        color: &mut color,
        depth: &mut depth,
        width: SIZE,
        remote: None,
    };
    queue.submit(&[&commands], &mut framebuffer).unwrap();
    assert_eq!(color[0], 0x000010);
    assert!(color[SIZE / 2 * SIZE + SIZE / 2] >> 16 > 0x80);
    assert_eq!(queue.submitted(), 1);
}

#[test]
fn refuses_commands_in_the_wrong_place() {
    let device = device();
    let mut queue = device.get_queue(0, 0).unwrap();
    assert!(device.get_queue(1, 0).is_err());
    let mut commands = device.allocate_command_buffer();
    assert_eq!(commands.cmd_draw(3, 0), Err(Error::InvalidUsage));
    commands.begin();
    commands.cmd_draw(3, 0).unwrap();
    let (mut color, mut depth) = ([0u32; 16], [0u32; 16]);
    let mut framebuffer = Framebuffer {
        color: &mut color,
        depth: &mut depth,
        width: 4,
        remote: None,
    };
    // Not ended yet.
    assert_eq!(
        queue.submit(&[&commands], &mut framebuffer),
        Err(Error::InvalidUsage)
    );
    commands.end().unwrap();
    // Drawing outside a render pass.
    assert_eq!(
        queue.submit(&[&commands], &mut framebuffer),
        Err(Error::InvalidUsage)
    );
    commands.begin();
    for _ in 0..COMMANDS {
        commands.cmd_end_render_pass().unwrap();
    }
    assert_eq!(commands.cmd_end_render_pass(), Err(Error::OutOfHostMemory));
}

#[test]
fn needs_vulkan_1_0() {
    let newer = ApplicationInfo {
        application_name: "new",
        api_version: 1 << 22 | 3 << 12,
    };
    assert_eq!(
        Instance::create(&newer).err(),
        Some(Error::IncompatibleDriver)
    );
}
