//! Grows a world from a seed, builds a castle, a village and a lighthouse in it, and packs it: the file has
//! the seed and what was built, and the rest of the world grows again from the seed.
//!
//!     rattle-anything run --release examples/world/main.rs                  # packs, unpacks, compares
//!     rattle-anything run --release examples/world/main.rs world.bin        # also writes world.bin, unpacked,
//!                                                                           # and world.bin.packed
//!     rattle-anything run --release examples/world/main.rs --ppm 90 > world.ppm
//!
//! `world.rt` is the port in ../ports/world-rt. Rattle proved that `unpack` gives back whatever `pack` was
//! given. This file isn't proved: it builds in the world and draws it. `--ppm N` writes N pictures of the
//! coast while the land rises and somebody builds there, and to stderr what the world so far packs to.

mod world;

use std::io::Write;
use std::time::Instant;

const SEED: u64 = 8;
/// Heights on each side of the world, and the height of the sea.
const SIDE: usize = 2048;
const SEA: u8 = 118;
/// The part that the pictures show.
const VIEW: usize = 288;
const LEFT: usize = 1008;
const TOP: usize = 576;

/// A height that somebody sets, where and to what.
type Edit = (usize, usize, u8);

fn grow() -> Vec<u8> {
    let mut heights = Vec::with_capacity(SIDE * SIDE);
    for y in 0..SIDE {
        for x in 0..SIDE {
            heights.push(world::ground(SEED, x as u64, y as u64));
        }
    }
    heights
}

struct Builder<'a> {
    land: &'a [u8],
    heights: Vec<u8>,
    edits: Vec<Edit>,
}

impl Builder<'_> {
    /// The land's height at a place in the view, whatever stands there.
    fn at(&self, x: i32, y: i32) -> i32 {
        self.land[(TOP as i32 + y) as usize * SIDE + (LEFT as i32 + x) as usize] as i32
    }

    fn set(&mut self, x: i32, y: i32, height: i32) {
        let (x, y) = ((LEFT as i32 + x) as usize, (TOP as i32 + y) as usize);
        let height = height.clamp(0, 255) as u8;
        self.heights[y * SIDE + x] = height;
        self.edits.push((x, y, height));
    }

    /// A box around a middle, `a` to each side one way and `b` the other.
    fn block(&mut self, x: i32, y: i32, a: i32, b: i32, height: i32) {
        for dy in -b..b + 1 {
            for dx in -a..a + 1 {
                self.set(x + dx, y + dy, height);
            }
        }
    }

    /// A square tower with battlements.
    fn tower(&mut self, x: i32, y: i32, r: i32, height: i32) {
        self.block(x, y, r, r, height);
        for k in -r..r + 1 {
            if (k + r) % 2 == 0 {
                for (dx, dy) in [(k, -r), (k, r), (-r, k), (r, k)] {
                    self.set(x + dx, y + dy, height + 3);
                }
            }
        }
    }

    fn castle(&mut self, x: i32, y: i32) {
        let floor = self.at(x, y) + 2;
        let r = 21;
        self.block(x, y, r, r, floor);
        for k in -r..r + 1 {
            for deep in 0..3 {
                let top = floor + if deep == 0 && k % 3 == 0 { 15 } else { 12 };
                for (dx, dy) in [(k, deep - r), (k, r - deep), (deep - r, k), (r - deep, k)] {
                    // The gate is in the wall towards the sea.
                    if !(dy > r - 3 && k.abs() < 3 && dx == k) {
                        self.set(x + dx, y + dy, top);
                    }
                }
            }
        }
        for (dx, dy) in [(-r, -r), (r, -r), (-r, r), (r, r)] {
            self.tower(x + dx, y + dy, 4, floor + 24);
        }
        self.tower(x - 3, y - 4, 8, floor + 30);
        self.tower(x - 8, y - 9, 3, floor + 44);
    }

    fn house(&mut self, x: i32, y: i32, along: bool) {
        let floor = self.at(x, y);
        for dy in -4..5i32 {
            for dx in -4..5i32 {
                let (length, width) = if along { (dx, dy) } else { (dy, dx) };
                if length.abs() <= 4 && width.abs() <= 3 {
                    self.set(x + dx, y + dy, floor + 6 + 2 * (3 - width.abs()));
                }
            }
        }
    }

    /// A road from place to place, no steeper than two blocks a step. Over water it is a bridge.
    fn road(&mut self, places: &[(i32, i32)], start: i32) {
        let mut height = start;
        for leg in places.windows(2) {
            let ((x0, y0), (x1, y1)) = (leg[0], leg[1]);
            let steps = (x1 - x0).abs().max((y1 - y0).abs());
            for k in 0..steps {
                let (x, y) = (x0 + (x1 - x0) * k / steps, y0 + (y1 - y0) * k / steps);
                let ground = self.at(x, y).max(SEA as i32 + 4);
                height += (ground - height).clamp(-2, 2);
                self.block(x, y, 1, 1, height);
            }
        }
    }

    fn lighthouse(&mut self, x: i32, y: i32) {
        for (r, height) in [(11, 3), (9, 7), (7, 10), (4, 34), (5, 38), (3, 48), (1, 54)] {
            for dy in -r..r + 1i32 {
                for dx in -r..r + 1i32 {
                    if dx * dx + dy * dy <= r * r + 1 {
                        self.set(x + dx, y + dy, SEA as i32 + height);
                    }
                }
            }
        }
    }
}

fn build(land: &[u8]) -> Builder<'_> {
    let mut b = Builder { land, heights: land.to_vec(), edits: Vec::new() };
    let castle = (92, 84);
    b.castle(castle.0, castle.1);
    let gate = b.at(castle.0, castle.1) + 2;
    let road = [(92, 106), (92, 122), (128, 134), (112, 158), (150, 164), (152, 192), (222, 206)];
    b.road(&road, gate);
    for (k, (x, y)) in [(110, 142), (142, 144), (138, 172), (124, 170), (164, 176), (166, 160), (100, 152), (148, 130), (110, 176)].into_iter().enumerate() {
        b.house(x, y, k % 2 == 0);
    }
    b.lighthouse(230, 207);
    b
}

/// The view from the south-east and above: a column of blocks for each height, the far ones first.
/// `risen` of 256 parts of the land are out of the sea.
fn picture(heights: &[u8], land: &[u8], risen: i32) -> Vec<u8> {
    let (w, h) = (VIEW * 4, VIEW * 2 + 150);
    let mut image = vec![[15u8, 17, 30]; w * h];
    let mut shade = vec![0i32; VIEW * VIEW];
    let height = |x: usize, y: usize| heights[(TOP + y) * SIDE + LEFT + x] as i32 * risen / 256;
    for y in 0..VIEW {
        for x in 0..VIEW {
            let real = height(x, y);
            let top = real.max(SEA as i32);
            let built = heights[(TOP + y) * SIDE + LEFT + x] != land[(TOP + y) * SIDE + LEFT + x];
            // The light comes from the left, and falls two blocks a step.
            let dark = if x > 0 { shade[y * VIEW + x - 1] - 2 } else { 0 };
            shade[y * VIEW + x] = dark.max(top);
            let colour = colour(real, built);
            let slope = if x > 0 { top - height(x - 1, y).max(SEA as i32) } else { 0 };
            let light = if real <= SEA as i32 { 100 } else { 100 - 7 * slope.clamp(-3, 3) };
            let light = if dark > top { light * 62 / 100 } else { light };
            let sx = (VIEW + x - y) * 2 - 2;
            let sy = (x + y) as i32 + 230 - top;
            for py in sy.max(0)..((x + y) as i32 + 232 - SEA as i32 + 24).min(h as i32) {
                for px in 0..4 {
                    let side = if py < sy + 2 { light } else if px < 2 { light * 82 / 100 } else { light * 58 / 100 };
                    image[py as usize * w + sx + px] = colour.map(|c| (c * side / 100).min(255) as u8);
                }
            }
        }
    }
    let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
    for pixel in image {
        out.extend_from_slice(&pixel);
    }
    out
}

fn colour(height: i32, built: bool) -> [i32; 3] {
    let sea = SEA as i32;
    let bands = [
        (0, [14, 40, 92]),
        (sea - 30, [28, 84, 150]),
        (sea, [74, 158, 200]),
        (sea + 1, [228, 208, 152]),
        (sea + 5, [214, 192, 132]),
        (sea + 6, [118, 176, 82]),
        (sea + 32, [62, 122, 60]),
        (sea + 40, [104, 110, 92]),
        (sea + 72, [146, 140, 134]),
        (sea + 78, [238, 242, 248]),
        (256, [255, 255, 255]),
    ];
    if built {
        return [255, 170, 92];
    }
    for pair in bands.windows(2) {
        let ((low, a), (high, b)) = (pair[0], pair[1]);
        if height < high {
            return std::array::from_fn(|k| a[k] + (b[k] - a[k]) * (height - low) / (high - low));
        }
    }
    [255, 255, 255]
}

fn pictures(land: &[u8], edits: &[Edit], count: usize) {
    let mut out = std::io::stdout().lock();
    let mut heights = land.to_vec();
    let rising = count / 3;
    let mut done = 0;
    for n in 0..count {
        let risen = if n < rising { 256 * n / rising } else { 256 };
        let upto = if n < rising { 0 } else { edits.len() * (n + 1 - rising) / (count - rising) };
        for &(x, y, height) in &edits[done..upto] {
            heights[y * SIDE + x] = height;
        }
        done = upto;
        eprintln!("{}", world::pack(&heights, SEED, SIDE as u32).len());
        if out.write_all(&picture(&heights, land, risen as i32)).is_err() {
            return;
        }
    }
}

fn save(name: &str, bytes: &[u8]) {
    if let Err(problem) = std::fs::write(name, bytes) {
        eprintln!("{name}: {problem}");
        std::process::exit(1);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let start = Instant::now();
    let land = grow();
    let growing = start.elapsed().as_secs_f64();
    let Builder { heights, edits, .. } = build(&land);
    if args.first().map(String::as_str) == Some("--ppm") {
        let count = args.get(1).and_then(|n| n.parse().ok()).unwrap_or(90);
        pictures(&land, &edits, count);
        return;
    }

    let start = Instant::now();
    let packed = world::pack(&heights, SEED, SIDE as u32);
    let packing = start.elapsed().as_secs_f64();
    let start = Instant::now();
    let again = world::unpack(&packed, heights.len());
    let unpacking = start.elapsed().as_secs_f64();
    let built = heights.iter().zip(&land).filter(|(a, b)| a != b).count();
    println!("{SIDE} by {SIDE} heights, {} bytes: grown from the seed {SEED} in {growing:.2} s", heights.len());
    println!("untouched, it packs to {} bytes", world::pack(&land, SEED, SIDE as u32).len());
    println!("with {built} heights built on, to {} bytes, in {packing:.2} s", packed.len());
    println!("unpacked in {unpacking:.2} s");
    // The proof says so for every world; here is one to see.
    let same = again.as_ref() == Some(&heights);
    println!("the world that came back is {}", if same { "the same" } else { "DIFFERENT" });
    if let Some(name) = args.first() {
        save(name, &heights);
        save(&format!("{name}.packed"), &packed);
    }
    if !same {
        std::process::exit(1);
    }
}
