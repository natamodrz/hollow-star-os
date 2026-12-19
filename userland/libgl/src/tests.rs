use super::*;

const SIZE: usize = 64;
const RED: u32 = 0xFF0000;

fn corner(x: i32, y: i32, z: i32, color: u32) -> Vertex {
    Vertex {
        position: [x, y, z].map(|part| part * ONE / 100),
        color,
        texture: [x, -y].map(|part| (part + 100) * ONE / 200),
        ..Vertex::default()
    }
}

fn square(z: i32, color: u32) -> [Vertex; 4] {
    [(-100, 100), (-100, -100), (100, 100), (100, -100)].map(|(x, y)| corner(x, y, z, color))
}

fn draw(scene: impl FnOnce(&mut Gl)) -> [u32; SIZE * SIZE] {
    let (mut color, mut depth) = ([0; SIZE * SIZE], [0; SIZE * SIZE]);
    let mut gl = Gl::new(&mut color, &mut depth, SIZE);
    gl.clear();
    gl.enable(DEPTH_TEST | CULL_FACE);
    scene(&mut gl);
    color
}

fn near(a: u32, b: u32) -> bool {
    [16, 8, 0]
        .iter()
        .all(|s| (a >> s & 255).abs_diff(b >> s & 255) <= 3)
}

#[test]
fn knows_sine_and_cosine() {
    for degree in -720..720 {
        let (sin, cos) = sin_cos(degree * ONE);
        let angle = f64::from(degree).to_radians();
        assert!(
            (f64::from(sin) - angle.sin() * 65536.0).abs() < 2.0,
            "{degree}"
        );
        assert!(
            (f64::from(cos) - angle.cos() * 65536.0).abs() < 2.0,
            "{degree}"
        );
    }
}

#[test]
fn squares_have_no_holes() {
    let picture = draw(|gl| gl.draw_arrays(Mode::TriangleStrip, &square(0, RED)));
    assert!(picture.iter().all(|pixel| near(*pixel, RED)));
    // Also when they are turned.
    let fan = [
        (0, 0),
        (100, 10),
        (90, 90),
        (10, 100),
        (-100, 0),
        (0, -100),
        (100, 10),
    ];
    let fan = fan.map(|(x, y)| corner(x, y, 0, RED));
    let picture = draw(|gl| gl.draw_arrays(Mode::TriangleFan, &fan));
    assert!(near(picture[SIZE * SIZE / 2 + SIZE / 2], RED));
}

#[test]
fn nearer_things_hide_others() {
    let picture = draw(|gl| {
        gl.draw_arrays(Mode::TriangleStrip, &square(-50, RED));
        gl.draw_arrays(Mode::TriangleStrip, &square(50, 0x00FF00));
    });
    assert!(picture.iter().all(|pixel| near(*pixel, RED)));
}

#[test]
fn backs_are_left_out() {
    let mut back = square(0, RED);
    back.swap(0, 2);
    back.swap(1, 3);
    let picture = draw(|gl| gl.draw_arrays(Mode::TriangleStrip, &back));
    assert!(picture.iter().all(|pixel| *pixel == 0));
}

#[test]
fn things_around_the_viewer_are_cut_off() {
    // A floor that starts behind the viewer.
    let floor = [(-900, -900), (900, -900), (-900, 900), (900, 900)];
    let floor = floor.map(|(x, z)| corner(x, -50, -z, RED));
    let picture = draw(|gl| {
        gl.disable(CULL_FACE);
        gl.matrix_mode(MatrixMode::Projection);
        gl.perspectivex(60 * ONE, ONE, ONE / 10, 100 * ONE);
        gl.draw_arrays(Mode::TriangleStrip, &floor);
    });
    let (upper, lower) = picture.split_at(SIZE * SIZE / 2);
    assert!(upper.iter().all(|pixel| *pixel == 0));
    assert!(lower[4 * SIZE..].iter().all(|pixel| near(*pixel, RED)));
}

#[test]
fn textures_are_the_right_way_up() {
    static PIXELS: [u32; 4] = [RED, 0x00FF00, 0x0000FF, 0xFFFFFF];
    let picture = draw(|gl| {
        gl.enable(TEXTURE_2D);
        gl.bind_texture(Texture::new(&PIXELS, 2).unwrap());
        gl.draw_arrays(Mode::TriangleStrip, &square(0, 0xFFFFFF));
    });
    let quarter = SIZE / 4;
    let at = |x: usize, y: usize| picture[y * quarter * SIZE + x * quarter];
    assert!(
        [at(1, 1), at(3, 1), at(1, 3), at(3, 3)]
            .iter()
            .zip(PIXELS)
            .all(|(a, b)| {
                [16, 8, 0]
                    .iter()
                    .all(|s| (a >> s & 255).abs_diff(b >> s & 255) < 24)
            })
    );
}

#[test]
fn light_comes_from_one_side() {
    let picture = |normal| {
        draw(|gl| {
            gl.enable(LIGHTING);
            let square = square(0, 0x808080).map(|vertex| Vertex { normal, ..vertex });
            gl.draw_arrays(Mode::TriangleStrip, &square);
        })[0]
    };
    assert!(picture([0, 0, 5 * ONE]) > 2 * picture([ONE, 0, 0]));
}

/// Keeps the commands, and fails when it has no room for one.
struct Notes {
    words: Vec<u32>,
    room: usize,
}

impl Painter for Notes {
    fn room(&mut self, _: usize) -> Option<bool> {
        (self.room > 0).then_some(self.words.is_empty())
    }
    fn command(&mut self, kind: u32, words: usize) -> Option<&mut [u32]> {
        self.room = self.room.checked_sub(words)?;
        self.words.push((words as u32) << 8 | kind);
        let start = self.words.len();
        self.words.resize(start + words, 7);
        Some(&mut self.words[start..])
    }
    fn picture(&mut self, pixels: usize) -> Option<&[u32]> {
        self.words = vec![0xFF12_3456; pixels];
        Some(&self.words)
    }
}

#[test]
fn another_computer_draws() {
    use delta_abi::host_3d as away;
    let (mut color, mut depth) = ([0; SIZE * SIZE], [0; SIZE * SIZE]);
    let mut remote = Remote::new(Notes {
        words: Vec::new(),
        room: 10_000,
    });
    let pixels = [RED; 16];
    let mut gl = Gl::new(&mut color, &mut depth, SIZE);
    gl.help(&mut remote);
    gl.clear();
    gl.enable(DEPTH_TEST | TEXTURE_2D);
    gl.bind_texture(Texture::new(&pixels, 4).unwrap());
    gl.draw_elements(Mode::TriangleStrip, &square(0, RED), &[0, 1, 2]);
    gl.draw_elements(Mode::TriangleStrip, &square(0, RED), &[0, 1, 2]);

    let words = &remote.painter().words;
    let (mut at, mut kinds) = (0, Vec::new());
    while at < words.len() {
        kinds.push(words[at] & 255);
        at += 1 + (words[at] >> 8) as usize;
    }
    let (texture, draw) = ([away::TEXTURE, away::TEXELS], away::DRAW);
    let all = [
        away::TARGET,
        away::CLEAR,
        texture[0],
        texture[1],
        draw,
        draw,
    ];
    assert_eq!((at, kinds), (words.len(), all.to_vec()));
    let last = &words[words.len() - away::draw::WORDS - 4 * 6 - 2..];
    assert_eq!(last[away::draw::COUNT], 3);
    assert_eq!(last[away::draw::WORDS + 3], 0xFF00_00FF);
    assert_eq!(last[last.len() - 2..], [1 << 16, 2]);

    let mut gl = Gl::new(&mut color, &mut depth, SIZE);
    gl.help(&mut remote);
    gl.clear();
    gl.finish();
    assert!(remote.works());
    assert!(color.iter().all(|pixel| *pixel == 0x12_3456));
}

#[test]
fn draws_itself_when_the_other_computer_fails() {
    let (mut color, mut depth) = ([0; SIZE * SIZE], [0; SIZE * SIZE]);
    let mut remote = Remote::new(Notes {
        words: Vec::new(),
        room: 0,
    });
    let mut gl = Gl::new(&mut color, &mut depth, SIZE);
    gl.help(&mut remote);
    gl.clear();
    gl.draw_arrays(Mode::TriangleStrip, &square(0, RED));
    gl.finish();
    assert!(!remote.works());
    assert!(color.iter().all(|pixel| near(*pixel, RED)));
}
