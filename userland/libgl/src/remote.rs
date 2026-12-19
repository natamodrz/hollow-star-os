//! Drawing by the computer that runs this virtual machine, with the commands of [`host_3d`].

use delta_abi::host_3d::{CLEAR, DRAW, Painter, TARGET, TEXELS, TEXTURE, draw};

use crate::matrix::Fixed;
use crate::{CULL_FACE, DEPTH_TEST, Matrix, Mode, Texture};

const TEXTURES: usize = 16;
/// Words of a vertex: place, color, and place in the texture.
pub const VERTEX: usize = 6;

/// Keep this from picture to picture and give it to [`crate::Gl::help`].
pub struct Remote<P: ?Sized> {
    size: [usize; 2],
    /// Sums of the pixels that are there, and the place for the next ones.
    textures: [Option<u64>; TEXTURES],
    next: usize,
    works: bool,
    painter: P,
}

impl<P: Painter> Remote<P> {
    pub const fn new(painter: P) -> Self {
        Self {
            size: [0; 2],
            textures: [None; TEXTURES],
            next: 0,
            works: false,
            painter,
        }
    }
}

impl<P: Painter + ?Sized> Remote<P> {
    /// Whether the last picture was drawn there.
    pub fn works(&self) -> bool {
        self.works
    }

    #[cfg(test)]
    pub(crate) fn painter(&self) -> &P {
        &self.painter
    }

    fn send(&mut self, kind: u32, words: &[u32]) -> Option<()> {
        let room = self.painter.command(kind, words.len())?;
        room.copy_from_slice(words);
        Some(())
    }

    /// Returns whether it draws this picture.
    pub(crate) fn begin(&mut self, width: usize, height: usize, color: u32) -> bool {
        self.works = self.start(width, height, color).is_some();
        self.works
    }

    fn start(&mut self, width: usize, height: usize, color: u32) -> Option<()> {
        if width == 0 || height == 0 {
            return None;
        }
        if self.painter.room(width * height)? {
            self.size = [0; 2];
            self.textures = [None; TEXTURES];
        }
        let [w, h] = [width, height].map(|side| side as u32);
        if self.size != [width, height] {
            self.send(TARGET, &[w, h])?;
            self.size = [width, height];
        }
        self.send(CLEAR, &[3, color, 1f32.to_bits(), 0, 0, w, h])
    }

    /// Copies the finished picture.
    pub(crate) fn finish(&mut self, color: &mut [u32]) {
        let picture = self.painter.picture(self.size[0] * self.size[1]);
        self.works = picture.is_some();
        for (pixel, new) in color.iter_mut().zip(picture.unwrap_or_default()) {
            *pixel = new & 0xFF_FFFF;
        }
    }

    /// Number of a texture, which goes there if it is new.
    fn texture(&mut self, texture: Texture) -> Option<u32> {
        let width = 1 << texture.bits;
        let pixels = &texture.pixels[..width * width];
        let start = 0xCBF2_9CE4_8422_2325 ^ width as u64;
        let sum = pixels.iter().fold(start, |sum, pixel| {
            (sum ^ u64::from(*pixel)).wrapping_mul(0x100_0000_01B3)
        });
        let known = self.textures.iter().position(|old| *old == Some(sum));
        if let Some(known) = known {
            return Some(known as u32);
        }
        let number = self.next;
        self.next = (number + 1) % TEXTURES;
        self.textures[number] = None;
        let width = width as u32;
        self.send(TEXTURE, &[number as u32, width, width])?;
        // Parts, because a command has a limit.
        let rows = (0x1_0000 >> texture.bits).max(1);
        for (i, part) in pixels.chunks(rows << texture.bits).enumerate() {
            let words = self.painter.command(TEXELS, 3 + part.len())?;
            let count = part.len() >> texture.bits;
            words[..3].copy_from_slice(&[number as u32, (i * rows) as u32, count as u32]);
            words[3..].copy_from_slice(part);
        }
        self.textures[number] = Some(sum);
        Some(number as u32)
    }

    /// Returns `None` if it does not work any more.
    pub(crate) fn draw(
        &mut self,
        mode: Mode,
        modes: u32,
        texture: Option<Texture>,
        matrix: &Matrix,
        indices: Option<&[u16]>,
        vertices: impl ExactSizeIterator<Item = [u32; VERTEX]>,
    ) -> Option<()> {
        let count = indices.map_or(vertices.len(), <[u16]>::len);
        if count == 0 || vertices.len() == 0 {
            return Some(());
        }
        let texture = match texture {
            Some(texture) => Some(self.texture(texture)?),
            None => None,
        };
        let at = draw::WORDS + vertices.len() * VERTEX;
        let more = indices.map_or(0, |indices| indices.len().div_ceil(2));
        let [width, height] = self.size.map(|side| side as u32);
        let w = self.painter.command(DRAW, at + more)?;
        w[..draw::WORDS].fill(0);
        w[draw::MODE] = match mode {
            Mode::Triangles => 4,
            Mode::TriangleStrip => 5,
            Mode::TriangleFan => 6,
        };
        w[draw::COUNT] = count as u32;
        if indices.is_some() {
            w[draw::INDEX_SIZE] = 2;
            w[draw::INDEX_FROM] = draw::INLINE;
            w[draw::INDEX_AT] = at as u32 * 4;
        }
        const FIXED: u32 = 0x140C;
        const BYTES: u32 = 0x1401;
        let first = draw::WORDS as u32 * 4;
        for (i, (offset, kind, parts)) in [(0, FIXED, 3), (16, FIXED, 2), (12, BYTES, 4)]
            .into_iter()
            .enumerate()
        {
            let place = draw::PLACES + i * 5;
            let words = [draw::INLINE, first + offset, VERTEX as u32 * 4, kind, parts];
            w[place..place + 5].copy_from_slice(&words);
        }
        w[draw::FLAGS] = draw::RED | draw::GREEN | draw::BLUE | draw::DEPTH_WRITE;
        if modes & DEPTH_TEST != 0 {
            w[draw::FLAGS] |= draw::DEPTH_TEST;
        }
        if modes & CULL_FACE != 0 {
            w[draw::FLAGS] |= draw::CULLS;
        }
        if let Some(texture) = texture {
            w[draw::FLAGS] |= draw::TEXTURED;
            w[draw::TEXTURE] = texture;
        }
        // Names of OpenGL: less, back, counter-clockwise and repeat.
        w[draw::DEPTH_FUNCTION] = 0x201;
        w[draw::CULL] = 0x405;
        w[draw::FRONT] = 0x901;
        w[draw::WRAP..draw::WRAP + 2].fill(0x2901);
        w[draw::SMOOTH] = 1;
        w[draw::VIEW + 2] = width;
        w[draw::VIEW + 3] = height;
        let one = 1f32.to_bits();
        w[draw::DEPTHS + 1] = one;
        for (r, row) in matrix.0.iter().enumerate() {
            for (c, part) in row.iter().enumerate() {
                w[draw::MATRIX + c * 4 + r] = number(*part);
            }
        }
        w[draw::TEXTURE_MATRIX] = one;
        w[draw::TEXTURE_MATRIX + 4] = one;
        let places = w[draw::WORDS..at].as_chunks_mut::<VERTEX>().0;
        for (place, vertex) in places.iter_mut().zip(vertices) {
            *place = vertex;
        }
        let pairs = indices.unwrap_or_default().chunks(2);
        for (word, pair) in w[at..].iter_mut().zip(pairs) {
            let second = pair.get(1).copied().unwrap_or(0);
            *word = u32::from(second) << 16 | u32::from(pair[0]);
        }
        Some(())
    }
}

fn number(value: Fixed) -> u32 {
    (value as f32 / 65536.0).to_bits()
}
