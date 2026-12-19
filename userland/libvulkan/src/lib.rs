#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

//! A small part of Vulkan 1.0 that the processor draws with [`libgl`], so that programs written
//! for Vulkan run on every computer, also without a graphics card that knows Vulkan (TBA-23).
//!
//! The objects have the names of Vulkan without `Vk`, and the functions the names of the Vulkan
//! functions without `vk` (`vkCmdDraw` is [`CommandBuffer::cmd_draw`]). There is no heap: buffers
//! are borrowed slices, and a command buffer has room for a fixed number of commands.
//!
//! Differences from Vulkan, because there are no shaders on the processor:
//! - A pipeline chooses fixed steps instead of shaders: the topology, back face culling, the
//!   depth test, a light ([`Light`]) and a texture.
//! - Push constants are two matrices: the projection and the model view ([`PushConstants`]).
//! - The image of a render pass is given to [`Queue::submit`] ([`Framebuffer`]); a program with a
//!   window shows it like any other picture.

use libgl::{Gl, MatrixMode, Mode, Painter};

pub use libgl::{Fixed, Light, Matrix, ONE, Remote, Texture, Vertex, halve, mul, sin_cos};

/// `VK_API_VERSION_1_0`.
pub const API_VERSION_1_0: u32 = 1 << 22;
/// Commands that one command buffer can hold.
pub const COMMANDS: usize = 64;

/// `VkResult` without `VK_SUCCESS`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// `VK_ERROR_INCOMPATIBLE_DRIVER`: the program needs a newer Vulkan.
    IncompatibleDriver,
    /// `VK_ERROR_OUT_OF_HOST_MEMORY`: the command buffer is full.
    OutOfHostMemory,
    /// `VK_ERROR_INITIALIZATION_FAILED`: a queue or device that does not exist.
    InitializationFailed,
    /// A command outside its place: not recording, or drawing outside a render pass.
    InvalidUsage,
}

pub type Result<T> = core::result::Result<T, Error>;

#[derive(Debug, Clone, Copy)]
pub struct ApplicationInfo<'a> {
    pub application_name: &'a str,
    pub api_version: u32,
}

/// `VkInstance`.
#[derive(Debug, Clone, Copy)]
pub struct Instance {
    api_version: u32,
}

impl Instance {
    /// `vkCreateInstance`.
    pub fn create(info: &ApplicationInfo) -> Result<Self> {
        if info.api_version > API_VERSION_1_0 | 0xFFF {
            return Err(Error::IncompatibleDriver);
        }
        Ok(Self {
            api_version: API_VERSION_1_0,
        })
    }

    /// `vkEnumeratePhysicalDevices`: the processor, until drivers of graphics cards come.
    pub fn enumerate_physical_devices(&self) -> [PhysicalDevice; 1] {
        [PhysicalDevice {
            api_version: self.api_version,
        }]
    }
}

/// `VkPhysicalDeviceType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalDeviceType {
    IntegratedGpu,
    DiscreteGpu,
    Cpu,
}

#[derive(Debug, Clone, Copy)]
pub struct PhysicalDeviceProperties {
    pub api_version: u32,
    pub device_type: PhysicalDeviceType,
    pub device_name: &'static str,
}

/// `VkPhysicalDevice`.
#[derive(Debug, Clone, Copy)]
pub struct PhysicalDevice {
    api_version: u32,
}

impl PhysicalDevice {
    /// `vkGetPhysicalDeviceProperties`.
    pub fn properties(&self) -> PhysicalDeviceProperties {
        PhysicalDeviceProperties {
            api_version: self.api_version,
            device_type: PhysicalDeviceType::Cpu,
            device_name: "Hollow Star software renderer",
        }
    }

    /// `vkGetPhysicalDeviceQueueFamilyProperties`: one family with one graphics queue.
    pub fn queue_family_count(&self) -> u32 {
        1
    }

    /// `vkCreateDevice` with one queue of family 0.
    pub fn create_device(&self, queue_family: u32) -> Result<Device> {
        if queue_family != 0 {
            return Err(Error::InitializationFailed);
        }
        Ok(Device { _private: () })
    }
}

/// `VkDevice`.
#[derive(Debug)]
pub struct Device {
    _private: (),
}

impl Device {
    /// `vkGetDeviceQueue`.
    pub fn get_queue(&self, family: u32, index: u32) -> Result<Queue> {
        if family != 0 || index != 0 {
            return Err(Error::InitializationFailed);
        }
        Ok(Queue { submitted: 0 })
    }

    /// `vkCreateGraphicsPipelines` for one pipeline.
    pub fn create_graphics_pipeline<'a>(
        &self,
        info: &GraphicsPipelineCreateInfo<'a>,
    ) -> Pipeline<'a> {
        Pipeline { info: *info }
    }

    /// `vkAllocateCommandBuffers` for one buffer.
    pub fn allocate_command_buffer<'a>(&self) -> CommandBuffer<'a> {
        CommandBuffer {
            commands: [None; COMMANDS],
            count: 0,
            state: State::Initial,
        }
    }

    /// `vkDeviceWaitIdle`: everything is drawn when [`Queue::submit`] returns.
    pub fn wait_idle(&self) {}
}

/// `VkPrimitiveTopology`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrimitiveTopology {
    TriangleList,
    TriangleStrip,
    TriangleFan,
}

/// `VkCullModeFlags`. Front faces are counter-clockwise.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CullMode {
    None,
    Back,
}

/// What a pipeline does instead of shaders.
#[derive(Debug, Clone, Copy)]
pub struct GraphicsPipelineCreateInfo<'a> {
    pub topology: PrimitiveTopology,
    pub cull_mode: CullMode,
    pub depth_test: bool,
    /// Without a light the colors of the vertices are used as they are.
    pub light: Option<Light>,
    pub texture: Option<Texture<'a>>,
}

impl Default for GraphicsPipelineCreateInfo<'_> {
    fn default() -> Self {
        Self {
            topology: PrimitiveTopology::TriangleList,
            cull_mode: CullMode::Back,
            depth_test: true,
            light: None,
            texture: None,
        }
    }
}

/// `VkPipeline`.
#[derive(Debug, Clone, Copy)]
pub struct Pipeline<'a> {
    info: GraphicsPipelineCreateInfo<'a>,
}

/// What `vkCmdPushConstants` gives the vertex stage.
#[derive(Debug, Clone, Copy)]
pub struct PushConstants {
    pub projection: Matrix,
    pub model_view: Matrix,
}

/// The image and depth of a render pass: `VkFramebuffer` with its `VkImage`s.
pub struct Framebuffer<'a> {
    pub color: &'a mut [u32],
    pub depth: &'a mut [u32],
    pub width: usize,
    /// Another computer that may draw.
    pub remote: Option<&'a mut Remote<dyn Painter>>,
}

#[derive(Clone, Copy)]
enum Command<'a> {
    BeginRenderPass { clear: u32 },
    BindPipeline(Pipeline<'a>),
    BindVertexBuffer(&'a [Vertex]),
    BindIndexBuffer(&'a [u16]),
    PushConstants(PushConstants),
    Draw { count: u32, first: u32 },
    DrawIndexed { count: u32, first: u32 },
    EndRenderPass,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Initial,
    Recording,
    Executable,
}

/// `VkCommandBuffer`: up to [`COMMANDS`] commands that [`Queue::submit`] runs.
pub struct CommandBuffer<'a> {
    commands: [Option<Command<'a>>; COMMANDS],
    count: usize,
    state: State,
}

impl<'a> CommandBuffer<'a> {
    /// `vkBeginCommandBuffer`; also forgets earlier commands, like `vkResetCommandBuffer`.
    pub fn begin(&mut self) {
        self.count = 0;
        self.state = State::Recording;
    }

    /// `vkEndCommandBuffer`.
    pub fn end(&mut self) -> Result<()> {
        if self.state != State::Recording {
            return Err(Error::InvalidUsage);
        }
        self.state = State::Executable;
        Ok(())
    }

    fn record(&mut self, command: Command<'a>) -> Result<()> {
        if self.state != State::Recording {
            return Err(Error::InvalidUsage);
        }
        let slot = self
            .commands
            .get_mut(self.count)
            .ok_or(Error::OutOfHostMemory)?;
        *slot = Some(command);
        self.count += 1;
        Ok(())
    }

    /// `vkCmdBeginRenderPass` with one color attachment cleared to `0xRRGGBB`, and a depth
    /// attachment cleared to the far end.
    pub fn cmd_begin_render_pass(&mut self, clear: u32) -> Result<()> {
        self.record(Command::BeginRenderPass { clear })
    }

    pub fn cmd_end_render_pass(&mut self) -> Result<()> {
        self.record(Command::EndRenderPass)
    }

    pub fn cmd_bind_pipeline(&mut self, pipeline: &Pipeline<'a>) -> Result<()> {
        self.record(Command::BindPipeline(*pipeline))
    }

    pub fn cmd_bind_vertex_buffer(&mut self, buffer: &'a [Vertex]) -> Result<()> {
        self.record(Command::BindVertexBuffer(buffer))
    }

    /// `vkCmdBindIndexBuffer` with `VK_INDEX_TYPE_UINT16`.
    pub fn cmd_bind_index_buffer(&mut self, buffer: &'a [u16]) -> Result<()> {
        self.record(Command::BindIndexBuffer(buffer))
    }

    pub fn cmd_push_constants(&mut self, constants: &PushConstants) -> Result<()> {
        self.record(Command::PushConstants(*constants))
    }

    pub fn cmd_draw(&mut self, vertex_count: u32, first_vertex: u32) -> Result<()> {
        self.record(Command::Draw {
            count: vertex_count,
            first: first_vertex,
        })
    }

    pub fn cmd_draw_indexed(&mut self, index_count: u32, first_index: u32) -> Result<()> {
        self.record(Command::DrawIndexed {
            count: index_count,
            first: first_index,
        })
    }
}

/// `VkQueue`.
#[derive(Debug)]
pub struct Queue {
    submitted: u64,
}

/// What the commands of a render pass have bound.
#[derive(Default)]
struct Bound<'a> {
    pipeline: Option<Pipeline<'a>>,
    vertices: &'a [Vertex],
    indices: &'a [u16],
    constants: Option<PushConstants>,
}

impl Queue {
    /// `vkQueueSubmit` and `vkQueueWaitIdle`: runs the command buffers in order, drawing their
    /// render passes into `framebuffer`.
    pub fn submit(
        &mut self,
        buffers: &[&CommandBuffer],
        framebuffer: &mut Framebuffer,
    ) -> Result<()> {
        if buffers
            .iter()
            .any(|buffer| buffer.state != State::Executable)
        {
            return Err(Error::InvalidUsage);
        }
        for buffer in buffers {
            let mut gl: Option<Gl> = None;
            let mut bound = Bound::default();
            for command in buffer.commands[..buffer.count].iter().flatten() {
                match *command {
                    Command::BeginRenderPass { clear } => {
                        let mut new = Gl::new(
                            &mut *framebuffer.color,
                            &mut *framebuffer.depth,
                            framebuffer.width,
                        );
                        if let Some(remote) = &mut framebuffer.remote {
                            new.help(&mut **remote);
                        }
                        new.clear_color(clear);
                        new.clear();
                        gl = Some(new);
                    }
                    Command::EndRenderPass => {
                        if let Some(mut gl) = gl.take() {
                            gl.finish();
                        }
                    }
                    Command::BindPipeline(pipeline) => bound.pipeline = Some(pipeline),
                    Command::BindVertexBuffer(vertices) => bound.vertices = vertices,
                    Command::BindIndexBuffer(indices) => bound.indices = indices,
                    Command::PushConstants(constants) => bound.constants = Some(constants),
                    Command::Draw { count, first } => {
                        let gl = gl.as_mut().ok_or(Error::InvalidUsage)?;
                        let mode = prepare(gl, &bound)?;
                        let vertices = part(bound.vertices, first, count);
                        gl.draw_arrays(mode, vertices);
                    }
                    Command::DrawIndexed { count, first } => {
                        let gl = gl.as_mut().ok_or(Error::InvalidUsage)?;
                        let mode = prepare(gl, &bound)?;
                        let indices = part(bound.indices, first, count);
                        gl.draw_elements(mode, bound.vertices, indices);
                    }
                }
            }
            if gl.is_some() {
                return Err(Error::InvalidUsage);
            }
        }
        self.submitted += 1;
        Ok(())
    }

    /// Submissions so far.
    pub fn submitted(&self) -> u64 {
        self.submitted
    }
}

/// The items `first..first + count` that exist.
fn part<T>(items: &[T], first: u32, count: u32) -> &[T] {
    let start = (first as usize).min(items.len());
    let end = start.saturating_add(count as usize).min(items.len());
    &items[start..end]
}

/// Sets up `gl` for the bound pipeline and constants.
fn prepare<'g>(gl: &mut Gl<'g>, bound: &Bound<'g>) -> Result<Mode> {
    let pipeline = bound.pipeline.ok_or(Error::InvalidUsage)?.info;
    gl.disable(libgl::DEPTH_TEST | libgl::CULL_FACE | libgl::LIGHTING | libgl::TEXTURE_2D);
    let mut modes = 0;
    if pipeline.depth_test {
        modes |= libgl::DEPTH_TEST;
    }
    if pipeline.cull_mode == CullMode::Back {
        modes |= libgl::CULL_FACE;
    }
    if let Some(light) = pipeline.light {
        gl.light(light);
        modes |= libgl::LIGHTING;
    }
    if let Some(texture) = pipeline.texture {
        gl.bind_texture(texture);
        modes |= libgl::TEXTURE_2D;
    }
    gl.enable(modes);
    let constants = bound.constants.unwrap_or(PushConstants {
        projection: Matrix::IDENTITY,
        model_view: Matrix::IDENTITY,
    });
    gl.matrix_mode(MatrixMode::Projection);
    gl.load_identity();
    gl.mult_matrix(&constants.projection);
    gl.matrix_mode(MatrixMode::ModelView);
    gl.load_identity();
    gl.mult_matrix(&constants.model_view);
    Ok(match pipeline.topology {
        PrimitiveTopology::TriangleList => Mode::Triangles,
        PrimitiveTopology::TriangleStrip => Mode::TriangleStrip,
        PrimitiveTopology::TriangleFan => Mode::TriangleFan,
    })
}

#[cfg(test)]
mod tests;
