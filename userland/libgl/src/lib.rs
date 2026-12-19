#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

//! Draws 3D pictures with the functions of OpenGL ES 1.0 for whole numbers (`glRotatex` and so on).
//! The processor does all the work, without a heap and without floating point, unless [`Remote`]
//! finds another computer that draws.
//!
//! [`Gl`] keeps what OpenGL calls its state. Its functions have the names of OpenGL without `gl`.

mod fill;
mod matrix;
mod remote;

pub use delta_abi::host_3d::Painter;
pub use matrix::{Fixed, Matrix, ONE, div, mul, sin_cos};
pub use remote::Remote;

use fill::{Corner, Target};

/// Parts that [`Gl::enable`] turns on.
pub const DEPTH_TEST: u32 = 1;
/// Leaves out triangles whose corners are seen clockwise.
pub const CULL_FACE: u32 = 2;
pub const LIGHTING: u32 = 4;
pub const TEXTURE_2D: u32 = 8;

const STACK: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatrixMode {
    ModelView,
    Projection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Triangles,
    TriangleStrip,
    TriangleFan,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Vertex {
    pub position: [Fixed; 3],
    /// Only used for light. Its length does not matter.
    pub normal: [Fixed; 3],
    /// `0xRRGGBB`.
    pub color: u32,
    /// [`ONE`] is the width of the texture, which repeats.
    pub texture: [Fixed; 2],
}

/// Square picture whose width is a power of two.
#[derive(Debug, Clone, Copy)]
pub struct Texture<'a> {
    pixels: &'a [u32],
    bits: u32,
}

impl<'a> Texture<'a> {
    pub fn new(pixels: &'a [u32], width: usize) -> Option<Self> {
        let fits = width.is_power_of_two() && pixels.len() >= width * width;
        fits.then_some(Self {
            pixels,
            bits: width.trailing_zeros(),
        })
    }
}

/// Light from far away. 65536 is full brightness.
#[derive(Debug, Clone, Copy)]
pub struct Light {
    /// From the things to the light, as the viewer sees it.
    pub direction: [Fixed; 3],
    pub ambient: Fixed,
    pub diffuse: Fixed,
    pub specular: Fixed,
    /// The bright spot gets half as wide with every two steps.
    pub shininess: u32,
}

pub struct Gl<'a> {
    target: Target<'a>,
    modes: u32,
    clear: u32,
    mode: MatrixMode,
    projection: Matrix,
    views: [Matrix; STACK],
    view: usize,
    light: Light,
    texture: Option<Texture<'a>>,
    remote: Option<&'a mut Remote<dyn Painter>>,
    /// Whether `remote` draws since the last [`Self::clear`].
    away: bool,
}

impl<'a> Gl<'a> {
    /// Draws to `color`. `depth` needs the same size.
    pub fn new(color: &'a mut [u32], depth: &'a mut [u32], width: usize) -> Self {
        let pixels = color.len().min(depth.len());
        Self {
            target: Target {
                color,
                depth,
                width: width as i32,
                height: (pixels / width.max(1)) as i32,
            },
            modes: 0,
            clear: 0,
            mode: MatrixMode::ModelView,
            projection: Matrix::IDENTITY,
            views: [Matrix::IDENTITY; STACK],
            view: 0,
            light: Light {
                direction: [0, 0, ONE],
                ambient: ONE / 5,
                diffuse: ONE,
                specular: 0,
                shininess: 4,
            },
            texture: None,
            remote: None,
            away: false,
        }
    }

    /// Lets another computer draw, if there is one, from the next [`Self::clear`] on. Call
    /// [`Self::finish`] at the end of the picture.
    pub fn help(&mut self, remote: &'a mut Remote<dyn Painter>) {
        self.remote = Some(remote);
    }

    /// Puts what another computer has drawn into the picture.
    pub fn finish(&mut self) {
        if let Some(remote) = &mut self.remote
            && core::mem::take(&mut self.away)
        {
            remote.finish(self.target.color);
        }
    }

    pub fn enable(&mut self, modes: u32) {
        self.modes |= modes;
    }

    pub fn disable(&mut self, modes: u32) {
        self.modes &= !modes;
    }

    pub fn clear_color(&mut self, color: u32) {
        self.clear = color;
    }

    /// Clears the picture and the depth.
    pub fn clear(&mut self) {
        if let Some(remote) = &mut self.remote {
            let size = [self.target.width, self.target.height].map(|side| side as usize);
            self.away = remote.begin(size[0], size[1], self.clear);
            if self.away {
                return;
            }
        }
        self.target.color.fill(self.clear);
        self.target.depth.fill(u32::MAX);
    }

    pub fn bind_texture(&mut self, texture: Texture<'a>) {
        self.texture = Some(texture);
    }

    pub fn light(&mut self, light: Light) {
        self.light = light;
    }

    pub fn matrix_mode(&mut self, mode: MatrixMode) {
        self.mode = mode;
    }

    fn matrix(&mut self) -> &mut Matrix {
        match self.mode {
            MatrixMode::ModelView => &mut self.views[self.view],
            MatrixMode::Projection => &mut self.projection,
        }
    }

    pub fn load_identity(&mut self) {
        *self.matrix() = Matrix::IDENTITY;
    }

    pub fn mult_matrix(&mut self, matrix: &Matrix) {
        *self.matrix() = self.matrix().times(matrix);
    }

    /// Keeps the matrix for things until [`Self::pop_matrix`].
    pub fn push_matrix(&mut self) {
        let next = (self.view + 1).min(STACK - 1);
        self.views[next] = self.views[self.view];
        self.view = next;
    }

    pub fn pop_matrix(&mut self) {
        self.view = self.view.saturating_sub(1);
    }

    pub fn translatex(&mut self, x: Fixed, y: Fixed, z: Fixed) {
        self.mult_matrix(&Matrix::moved(x, y, z));
    }

    pub fn scalex(&mut self, x: Fixed, y: Fixed, z: Fixed) {
        self.mult_matrix(&Matrix::scaled(x, y, z));
    }

    /// Turns by degrees around an axis.
    pub fn rotatex(&mut self, angle: Fixed, x: Fixed, y: Fixed, z: Fixed) {
        self.mult_matrix(&Matrix::turned(angle, [x, y, z]));
    }

    /// `gluPerspective`: the angle from the top to the bottom, and width / height.
    pub fn perspectivex(&mut self, angle: Fixed, aspect: Fixed, near: Fixed, far: Fixed) {
        self.mult_matrix(&Matrix::perspective(angle, aspect, near, far));
    }

    pub fn draw_arrays(&mut self, mode: Mode, vertices: &[Vertex]) {
        if !self.draw_away(mode, vertices, None) {
            self.draw(mode, vertices.len(), |i| vertices.get(i));
        }
    }

    pub fn draw_elements(&mut self, mode: Mode, vertices: &[Vertex], indices: &[u16]) {
        if !self.draw_away(mode, vertices, Some(indices)) {
            self.draw(mode, indices.len(), |i| {
                vertices.get(usize::from(*indices.get(i)?))
            });
        }
    }

    /// Returns false if the processor must draw this.
    fn draw_away(&mut self, mode: Mode, vertices: &[Vertex], indices: Option<&[u16]>) -> bool {
        if !self.away {
            return false;
        }
        let Some(remote) = self.remote.take() else {
            return false;
        };
        let view = self.views[self.view];
        let both = self.projection.times(&view);
        let texture = self.texture.filter(|_| self.modes & TEXTURE_2D != 0);
        let words = vertices.iter().map(|vertex| {
            let [r, g, b] = match self.modes & LIGHTING {
                0 => [16, 8, 0].map(|shift| vertex.color >> shift & 255),
                _ => self.lit(&view, vertex).map(|part| (part >> 16) as u32),
            };
            let ([x, y, z], [u, v]) = (vertex.position, vertex.texture);
            let color = 0xFF00_0000 | b << 16 | g << 8 | r;
            [x as u32, y as u32, z as u32, color, u as u32, v as u32]
        });
        self.away = remote
            .draw(mode, self.modes, texture, &both, indices, words)
            .is_some();
        self.remote = Some(remote);
        self.away
    }

    fn draw<'v>(&mut self, mode: Mode, count: usize, vertex: impl Fn(usize) -> Option<&'v Vertex>) {
        let view = self.views[self.view];
        let both = self.projection.times(&view);
        let texture = self.texture.filter(|_| self.modes & TEXTURE_2D != 0);
        let mut corners = [Corner::default(); 3];
        for i in 0..count {
            let Some(vertex) = vertex(i) else { return };
            let [x, y, z] = vertex.position;
            let place = both.transform([x, y, z, ONE]);
            let color = match self.modes & LIGHTING {
                0 => [16, 8, 0].map(|shift| ((vertex.color >> shift & 255) << 16) as i32),
                _ => self.lit(&view, vertex),
            };
            let corner = Corner::new(place, color, vertex.texture);
            let backwards = match mode {
                Mode::Triangles => {
                    corners[i % 3] = corner;
                    if i % 3 != 2 {
                        continue;
                    }
                    false
                }
                Mode::TriangleStrip => {
                    corners.rotate_left(1);
                    corners[2] = corner;
                    i % 2 == 1
                }
                Mode::TriangleFan => {
                    let place = if i == 0 { 0 } else { 2 };
                    corners[1] = corners[2];
                    corners[place] = corner;
                    false
                }
            };
            if i < 2 {
                continue;
            }
            let [a, b, c] = corners;
            let triangle = if backwards { [b, a, c] } else { [a, b, c] };
            self.target.triangle(&triangle, self.modes, texture);
        }
    }

    /// Color of a vertex in the light.
    fn lit(&self, view: &Matrix, vertex: &Vertex) -> [Fixed; 3] {
        let light = &self.light;
        let normal = matrix::unit(view.turn(vertex.normal));
        let direction = matrix::unit(light.direction);
        let diffuse = mul(light.diffuse, matrix::dot(normal, direction).max(0));
        // The viewer is far away too.
        let half = matrix::unit([direction[0], direction[1], direction[2] + ONE]);
        let mut shine = matrix::dot(normal, half).clamp(0, ONE);
        if light.specular > 0 {
            for _ in 0..light.shininess {
                shine = mul(shine, shine);
            }
        }
        let shine = mul(light.specular, shine) * 255;
        [16, 8, 0].map(|shift| {
            let part = (vertex.color >> shift & 255) as i32;
            (part * (light.ambient + diffuse).min(2 * ONE) + shine).clamp(0, 255 * ONE)
        })
    }
}

/// Makes a picture half as wide and high, which smooths its edges.
pub fn halve(source: &[u32], width: usize, target: &mut [u32]) {
    let rows = source.chunks_exact(2 * width.max(1));
    for (rows, target) in rows.zip(target.chunks_exact_mut((width / 2).max(1))) {
        let (upper, lower) = rows.split_at(width);
        let pairs = upper
            .as_chunks::<2>()
            .0
            .iter()
            .zip(lower.as_chunks::<2>().0);
        for (([a, b], [c, d]), pixel) in pairs.zip(target) {
            let sum = |mask: u32| (a & mask) + (b & mask) + (c & mask) + (d & mask);
            *pixel = (sum(0xFF_00FF) >> 2 & 0xFF_00FF) | (sum(0x00_FF00) >> 2 & 0x00_FF00);
        }
    }
}

#[cfg(test)]
mod tests;
