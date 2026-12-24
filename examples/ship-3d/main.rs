//! A swarm in a tunnel, each ship with a pilot who wants to crash. `../ship` is the flat one.
//!
//!     rattle-anything run --release examples/ship-3d/main.rs               # 2 million moves, and counts the crashes
//!     rattle-anything run --release examples/ship-3d/main.rs --ppm 40 100 > ship-3d.ppm
//!
//! `guard.rt` is the port in ../ports/ship-3d-rt. Rattle proved that a ship that it steers never touches rock,
//! whatever the cave and whatever the pilot does. This file isn't proved: it digs the tunnel, has the pilots
//! choose, looks for crashes with a check of its own, and draws. `--ppm A B` writes pictures of A ticks without
//! the guard and B with it, four for each, and to stderr how many ships have crashed by then. A third number N
//! draws only every Nth picture.
//!
//! What the walls are made of is what the guard looks at: each cube is a cell. A ship is drawn inside its 5 cells
//! on each side, and lights up green when the guard holds its pilot back. The ships fly through one another.

mod guard;

use std::io::Write;
use std::ops::{Add, Mul, Sub};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

const WIDTH: usize = 128;
const HEIGHT: usize = 96;
const DEPTH: usize = 1100;
/// The size of a picture.
const ACROSS: usize = 1280;
const DOWN: usize = 720;
/// How many pictures a tick has.
const STEPS: usize = 4;
/// How many ships a picture has.
const DRAWN: usize = 120;
/// How far one sees.
const SIGHT: f32 = 210.0;

#[derive(Clone, Copy)]
struct V(f32, f32, f32);

impl Add for V {
    type Output = V;
    fn add(self, o: V) -> V {
        V(self.0 + o.0, self.1 + o.1, self.2 + o.2)
    }
}

impl Sub for V {
    type Output = V;
    fn sub(self, o: V) -> V {
        V(self.0 - o.0, self.1 - o.1, self.2 - o.2)
    }
}

impl Mul<f32> for V {
    type Output = V;
    fn mul(self, k: f32) -> V {
        V(self.0 * k, self.1 * k, self.2 * k)
    }
}

impl V {
    fn dot(self, o: V) -> f32 {
        self.0 * o.0 + self.1 * o.1 + self.2 * o.2
    }
    fn cross(self, o: V) -> V {
        V(self.1 * o.2 - self.2 * o.1, self.2 * o.0 - self.0 * o.2, self.0 * o.1 - self.1 * o.0)
    }
    fn length(self) -> f32 {
        self.dot(self).sqrt()
    }
    fn unit(self) -> V {
        self * (1.0 / self.length().max(1e-6))
    }
    /// Colours, one part at a time.
    fn times(self, o: V) -> V {
        V(self.0 * o.0, self.1 * o.1, self.2 * o.2)
    }
}

fn mix(a: V, b: V, t: f32) -> V {
    a * (1.0 - t) + b * t
}

fn smooth(low: f32, high: f32, x: f32) -> f32 {
    let t = ((x - low) / (high - low)).max(0.0).min(1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A number from 0 to 1 that depends on nothing but the three.
fn chance(x: i32, y: i32, z: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8DA6_B343) ^ (y as u32).wrapping_mul(0xD816_3841) ^ (z as u32).wrapping_mul(0xCB1A_B31F);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    (h ^ (h >> 15)) as f32 / 4_294_967_296.0
}

/// The same, without steps.
fn noise(p: V) -> f32 {
    let (x, y, z) = (p.0.floor(), p.1.floor(), p.2.floor());
    let (a, b, c) = (smooth(0.0, 1.0, p.0 - x), smooth(0.0, 1.0, p.1 - y), smooth(0.0, 1.0, p.2 - z));
    let (x, y, z) = (x as i32, y as i32, z as i32);
    let mut sum = 0.0;
    for k in 0..8 {
        let (i, j, l) = (k & 1, k >> 1 & 1, k >> 2);
        let part = (if i == 1 { a } else { 1.0 - a }) * (if j == 1 { b } else { 1.0 - b }) * (if l == 1 { c } else { 1.0 - c });
        sum += part * chance(x + i, y + j, z + l);
    }
    sum
}

struct Dice(u64);

impl Dice {
    /// A number below `n`.
    fn roll(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 16) % n as u64) as usize
    }
}

/// The middle of the tunnel.
fn middle(z: f32) -> (f32, f32) {
    let calm = smooth(20.0, 160.0, z);
    let x = 64.0 + calm * (24.0 * (z * 0.0171).sin() + 9.0 * (z * 0.041 + 1.0).sin());
    let y = 48.0 + calm * (15.0 * (z * 0.0213 + 2.0).sin() + 6.0 * (z * 0.053).sin());
    (x, y)
}

fn dig() -> Vec<u8> {
    let mut cave = vec![1u8; WIDTH * HEIGHT * DEPTH];
    for z in 4..DEPTH - 4 {
        let (mx, my) = middle(z as f32);
        let wide = 19.0 + 4.0 * (z as f32 * 0.031).sin();
        for y in 3..HEIGHT - 3 {
            for x in 3..WIDTH - 3 {
                let (dx, dy) = (x as f32 - mx, (y as f32 - my) * 1.15);
                let far = (dx * dx + dy * dy).sqrt();
                if far > wide + 9.0 {
                    continue;
                }
                let p = V(x as f32, y as f32, z as f32);
                let rough = 13.0 * (noise(p * 0.085) - 0.5) + 5.0 * (noise(p * 0.21) - 0.5);
                cave[(z * HEIGHT + y) * WIDTH + x] = (far > wide + rough) as u8;
            }
        }
    }
    // Columns across the tunnel.
    let mut z = 118;
    while z < DEPTH - 30 {
        let (mx, my) = middle(z as f32);
        let turn = chance(z as i32, 1, 7) * 3.14;
        let off = (chance(z as i32, 2, 7) - 0.5) * 22.0;
        let thick = 2.2 + 2.0 * chance(z as i32, 3, 7);
        for l in z - 6..z + 7 {
            for y in 3..HEIGHT - 3 {
                for x in 3..WIDTH - 3 {
                    let (dx, dy) = (x as f32 - mx, y as f32 - my);
                    let across = dx * turn.cos() + dy * turn.sin() - off;
                    let along = dy * turn.cos() - dx * turn.sin();
                    let dz = l as f32 - z as f32;
                    let grows = thick + along * along * 0.006 + 2.0 * (noise(V(x as f32, y as f32, l as f32) * 0.3) - 0.5);
                    if across * across + dz * dz < grows * grows {
                        cave[(l * HEIGHT + y) * WIDTH + x] = 1;
                    }
                }
            }
        }
        z += 34 + (chance(z as i32, 4, 7) * 30.0) as usize;
    }
    cave
}

type Place = (u32, u32, u32);

fn rock(cave: &[u8], x: i64, y: i64, z: i64) -> bool {
    x < 0
        || y < 0
        || z < 0
        || x >= WIDTH as i64
        || y >= HEIGHT as i64
        || z >= DEPTH as i64
        || cave[(z as usize * HEIGHT + y as usize) * WIDTH + x as usize] != 0
}

/// Whether a ship that goes from one place to another touches rock: a check of this file's own.
fn hits(cave: &[u8], from: Place, to: (i64, i64, i64)) -> bool {
    let (ax, ay, az) = (from.0 as i64, from.1 as i64, from.2 as i64);
    for z in az.min(to.2) - 2..az.max(to.2) + 3 {
        for y in ay.min(to.1) - 2..ay.max(to.1) + 3 {
            for x in ax.min(to.0) - 2..ax.max(to.0) + 3 {
                if rock(cave, x, y, z) {
                    return true;
                }
            }
        }
    }
    false
}

#[derive(Clone, Copy)]
struct Ship {
    was: Place,
    now: Place,
    /// The piece of rock that the pilot steers at.
    aim: Place,
    /// How many ticks the pilot still steers at it.
    keen: usize,
    /// How many ticks ago it crashed.
    wreck: Option<usize>,
    /// Whether the guard held the pilot back.
    held: bool,
    /// Where it points.
    nose: V,
}

struct Scene<'a> {
    cave: &'a [u8],
    ships: Vec<Ship>,
    dice: Dice,
    guarded: bool,
    crashes: usize,
}

impl Scene<'_> {
    fn new(cave: &[u8], count: usize, guarded: bool) -> Scene<'_> {
        let mut dice = Dice(0x5EED_CA5E);
        let mut ships = Vec::with_capacity(count);
        while ships.len() < count {
            let now = (dice.roll(WIDTH) as u32, dice.roll(HEIGHT) as u32, (10 + dice.roll(80)) as u32);
            if !hits(cave, now, (now.0 as i64, now.1 as i64, now.2 as i64)) {
                ships.push(Ship { was: now, now, aim: now, keen: 0, wreck: None, held: false, nose: V(0.0, 0.0, 1.0) });
            }
        }
        Scene { cave, ships, dice, guarded, crashes: 0 }
    }

    /// One tick: each pilot pushes towards some rock further on, as hard as the ship can.
    fn tick(&mut self) {
        for k in 0..self.ships.len() {
            let mut ship = self.ships[k];
            if let Some(age) = ship.wreck {
                self.ships[k].wreck = Some(age + 1);
                continue;
            }
            if ship.keen == 0 || ship.was == ship.now || ship.aim.2 <= ship.now.2 + 4 {
                loop {
                    let z = (ship.now.2 as usize + 40 + self.dice.roll(130)).min(DEPTH - 1);
                    let (x, y) = (self.dice.roll(WIDTH), self.dice.roll(HEIGHT));
                    let (mx, my) = middle(z as f32);
                    let far = (x as f32 - mx).abs().max((y as f32 - my).abs());
                    if far < 30.0 && self.cave[(z * HEIGHT + y) * WIDTH + x] != 0 {
                        ship.aim = (x as u32, y as u32, z as u32);
                        break;
                    }
                }
                ship.keen = 12 + self.dice.roll(24);
            }
            ship.keen -= 1;
            let toward = |aim: u32, now: u32| if aim > now { 2 } else { (aim == now) as u8 };
            let push = toward(ship.aim.0, ship.now.0) + 3 * toward(ship.aim.1, ship.now.1) + 9 * toward(ship.aim.2, ship.now.2);
            let goes = |was: u32, now: u32, push: u8| 2 * now as i64 - was as i64 + push as i64 - 1;
            let wants = (
                goes(ship.was.0, ship.now.0, push % 3),
                goes(ship.was.1, ship.now.1, push / 3 % 3),
                goes(ship.was.2, ship.now.2, push / 9),
            );
            let mut next = wants;
            if self.guarded {
                let safe = guard::steer(self.cave, WIDTH as u32, HEIGHT as u32, ship.was, ship.now, push);
                next = (safe.0 as i64, safe.1 as i64, safe.2 as i64);
            }
            ship.held = next.0 != wants.0 || next.1 != wants.1 || next.2 != wants.2;
            if hits(self.cave, ship.now, next) {
                ship.wreck = Some(0);
                self.crashes += 1;
            } else {
                ship.was = ship.now;
                ship.now = (next.0 as u32, next.1 as u32, next.2 as u32);
                let goes = at(ship.now) - at(ship.was) + V(0.0, 0.0, 2.0);
                ship.nose = mix(ship.nose, goes.unit(), 0.45).unit();
            }
            self.ships[k] = ship;
        }
    }
}

/// The middle of a place's cell.
fn at(place: Place) -> V {
    V(place.0 as f32 + 0.5, place.1 as f32 + 0.5, place.2 as f32 + 0.5)
}

// Drawing.

/// A round light in the air, which rock and ships can hide.
struct Glow {
    place: V,
    size: f32,
    colour: V,
}

/// A light that falls on the rock.
struct Lamp {
    place: V,
    colour: V,
}

/// A ship, as the planes of its hull: all that is below each of them.
struct Hull {
    place: V,
    faces: [(V, f32); 6],
    tint: V,
}

const FOG: V = V(0.035, 0.022, 0.075);

fn hull(place: V, nose: V, tint: V) -> Hull {
    let side = V(0.0, 1.0, 0.0).cross(nose).unit();
    let up = nose.cross(side);
    let point = |f: f32, s: f32, u: f32| nose * f + side * s + up * u;
    let tip = point(2.45, 0.0, 0.0);
    let (left, right) = (point(-1.5, -1.9, -0.1), point(-1.5, 1.9, -0.1));
    let (top, under) = (point(-1.3, 0.0, 0.95), point(-1.3, 0.0, -0.6));
    let face = |a: V, b: V, c: V| {
        let n = (b - a).cross(c - a).unit();
        let d = n.dot(a);
        // The middle of the ship is inside.
        if d < 0.0 { (n * -1.0, -d) } else { (n, d) }
    };
    let faces = [
        face(tip, left, top),
        face(tip, right, top),
        face(tip, left, under),
        face(tip, right, under),
        face(left, top, under),
        face(right, top, under),
    ];
    Hull { place, faces, tint }
}

/// Where a ray enters a hull, and the side that it enters by.
fn enter(hull: &Hull, from: V, d: V) -> Option<(f32, V)> {
    let o = from - hull.place;
    let (mut near, mut far) = (0.0f32, 1e9f32);
    let mut side = V(0.0, 0.0, 0.0);
    for k in 0..6 {
        let (n, most) = hull.faces[k];
        let (rate, room) = (n.dot(d), most - n.dot(o));
        if rate.abs() < 1e-6 {
            if room < 0.0 {
                return None;
            }
        } else if rate < 0.0 {
            if room / rate > near {
                near = room / rate;
                side = n;
            }
        } else {
            far = far.min(room / rate);
        }
    }
    if near < far && near > 0.0 { Some((near, side)) } else { None }
}

struct View<'a> {
    cave: &'a [u8],
    eye: V,
    ahead: V,
    side: V,
    up: V,
    lamps: Vec<Lamp>,
    hulls: Vec<Hull>,
}

/// Pixels for each unit across at a distance of 1.
const ZOOM: f32 = 760.0;

impl View<'_> {
    fn ray(&self, x: f32, y: f32) -> V {
        let (a, b) = ((x - ACROSS as f32 / 2.0) / ZOOM, (DOWN as f32 / 2.0 - y) / ZOOM);
        self.ahead + self.side * a + self.up * b
    }

    /// Where on the picture a place is, and how far ahead.
    fn on_picture(&self, place: V) -> (f32, f32, f32) {
        let o = place - self.eye;
        let far = o.dot(self.ahead);
        let k = ZOOM / far.max(0.1);
        (ACROSS as f32 / 2.0 + o.dot(self.side) * k, DOWN as f32 / 2.0 - o.dot(self.up) * k, far)
    }

    fn solid(&self, x: i32, y: i32, z: i32) -> f32 {
        rock(self.cave, x as i64, y as i64, z as i64) as i32 as f32
    }

    /// The light on a wall: `cell` is the rock and `n` the side of it that shows.
    fn wall(&self, cell: (i32, i32, i32), n: V, p: V, far: f32) -> V {
        let (nx, ny, nz) = (n.0 as i32, n.1 as i32, n.2 as i32);
        let air = (cell.0 + nx, cell.1 + ny, cell.2 + nz);
        // Two directions along the side, and where on it this is.
        let (u, v) = if nx != 0 { ((0, 1, 0), (0, 0, 1)) } else if ny != 0 { ((1, 0, 0), (0, 0, 1)) } else { ((1, 0, 0), (0, 1, 0)) };
        let q = V(p.0 - cell.0 as f32, p.1 - cell.1 as f32, p.2 - cell.2 as f32);
        let along = |d: (i32, i32, i32)| (q.0 * d.0 as f32 + q.1 * d.1 as f32 + q.2 * d.2 as f32).max(0.0).min(1.0);
        let (s, t) = (along(u), along(v));
        let near = |i: i32, j: i32| self.solid(air.0 + u.0 * i + v.0 * j, air.1 + u.1 * i + v.1 * j, air.2 + u.2 * i + v.2 * j);
        // Corners are darker the more rock is around them.
        let corner = |i: i32, j: i32| near(i, 0) + near(0, j) + near(i, j).max(near(i, 0) * near(0, j));
        let shade = corner(-1, -1) * (1.0 - s) * (1.0 - t) + corner(1, -1) * s * (1.0 - t) + corner(-1, 1) * (1.0 - s) * t + corner(1, 1) * s * t;
        let open = 1.0 - 0.29 * shade;
        let c = V(cell.0 as f32, cell.1 as f32, cell.2 as f32);
        let grain = 0.8 + 0.4 * chance(cell.0, cell.1, cell.2);
        let bands = 0.5 + 0.5 * (c.1 * 0.42 + 5.0 * noise(c * 0.05)).sin();
        let stone = mix(V(0.20, 0.13, 0.34), V(0.40, 0.27, 0.52), bands) * grain;
        // A thin bright line along the edges of each cube.
        let edge = s.min(1.0 - s).min(t).min(1.0 - t);
        let line = (1.0 - smooth(0.0, 0.07, edge)) * smooth(60.0, 12.0, far) * 0.35;
        let facing = 0.55 + 0.25 * n.1 + 0.2 * n.0.abs();
        let mut light = V(0.04, 0.036, 0.085) * (facing * open);
        let back = self.eye - p;
        let head = n.dot(back.unit()).max(0.0) * 1.0 / (1.0 + far * far * 0.0009);
        light = light + V(0.26, 0.25, 0.36) * (head * open);
        for lamp in &self.lamps {
            let to = lamp.place - p;
            let d = to.length();
            light = light + lamp.colour * ((n.dot(to) / d.max(0.5)).max(0.0) * open / (1.0 + d * d * 0.02));
        }
        let mut colour = stone.times(light) * (1.0 + line);
        // Crystals.
        let vein = noise(c * 0.11 + V(9.0, 40.0, 3.0));
        if vein > 0.71 && chance(cell.0, cell.2, cell.1) > 0.45 {
            let hue = noise(c * 0.018 + V(70.0, 0.0, 0.0));
            let gem = mix(V(0.0, 0.40, 0.85), V(0.75, 0.02, 0.38), smooth(0.4, 0.6, hue));
            colour = colour * 0.25 + gem * (0.9 * (0.4 + 0.6 * open) * smooth(0.71, 0.8, vein));
        }
        colour
    }

    /// The rock that a ray meets, and how far that is.
    fn look(&self, d: V) -> (V, f32) {
        let e = self.eye;
        let (mut x, mut y, mut z) = (e.0.floor() as i32, e.1.floor() as i32, e.2.floor() as i32);
        let step = |d: f32| if d > 0.0 { 1 } else { -1 };
        let (sx, sy, sz) = (step(d.0), step(d.1), step(d.2));
        let every = |d: f32| 1.0 / d.abs().max(1e-6);
        let (ex, ey, ez) = (every(d.0), every(d.1), every(d.2));
        let first = |e: f32, d: f32, every: f32| if d > 0.0 { (e.floor() + 1.0 - e) * every } else { (e - e.floor()) * every };
        let (mut tx, mut ty, mut tz) = (first(e.0, d.0, ex), first(e.1, d.1, ey), first(e.2, d.2, ez));
        // An eye inside the rock sees through it, up to where it is open.
        let mut out = self.solid(x, y, z) < 0.5;
        loop {
            let (t, n);
            if tx < ty && tx < tz {
                (t, n) = (tx, V(-sx as f32, 0.0, 0.0));
                x += sx;
                tx += ex;
            } else if ty < tz {
                (t, n) = (ty, V(0.0, -sy as f32, 0.0));
                y += sy;
                ty += ey;
            } else {
                (t, n) = (tz, V(0.0, 0.0, -sz as f32));
                z += sz;
                tz += ez;
            }
            if t > SIGHT {
                return (FOG, SIGHT);
            }
            if self.solid(x, y, z) > 0.5 {
                if out {
                    let colour = self.wall((x, y, z), n, e + d * t, t);
                    return (mix(FOG, colour, (-t * t * 0.00011).exp()), t);
                }
            } else {
                out = true;
            }
        }
    }

    /// One row of the picture, with how far each pixel is.
    fn row(&self, y: usize, near: &[usize]) -> Vec<(V, f32)> {
        let mut out = Vec::with_capacity(ACROSS);
        for x in 0..ACROSS {
            let d = self.ray(x as f32 + 0.5, y as f32 + 0.5);
            let long = d.length();
            let d = d * (1.0 / long);
            let (mut colour, mut far) = self.look(d);
            for &k in near {
                let hull = &self.hulls[k];
                if let Some((t, n)) = enter(hull, self.eye, d) {
                    if t < far {
                        far = t;
                        let lit = 0.25 + 0.5 * n.dot(d * -1.0).max(0.0) + 0.35 * (0.5 + 0.5 * n.1);
                        let shine = n.dot((V(0.2, 0.8, -0.5) - d).unit()).max(0.0).powi(24);
                        let paint = hull.tint * lit + V(1.0, 1.0, 1.0) * (0.5 * shine);
                        colour = mix(FOG, paint, (-t * t * 0.00008).exp());
                    }
                }
            }
            out.push((colour, far / long));
        }
        out
    }
}

/// Runs `work` for each number below `count` on every processor.
fn all<T: Send, F: Fn(usize) -> T + Sync>(count: usize, work: F) -> Vec<T> {
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let mut found = Vec::with_capacity(count);
    std::thread::scope(|s| {
        let turn = || {
            let mut done = Vec::new();
            loop {
                let k = next.fetch_add(1, Ordering::Relaxed);
                if k >= count {
                    return done;
                }
                done.push((k, work(k)));
            }
        };
        let running: Vec<_> = (0..threads).map(|_| s.spawn(turn)).collect();
        for thread in running {
            for one in thread.join().unwrap() {
                found.push(one);
            }
        }
    });
    found.sort_by_key(|one| one.0);
    let mut out = Vec::with_capacity(count);
    for one in found {
        out.push(one.1);
    }
    out
}

fn draw(scene: &Scene, camera: f32, part: f32, time: f32) -> Vec<u8> {
    let (mx, my) = middle(camera);
    let (ax, ay) = middle(camera + 46.0);
    let eye = V(mx + 3.0 * (time * 0.21).sin(), my + 3.0 + 2.0 * (time * 0.17).sin(), camera);
    let ahead = (V(ax, ay, camera + 46.0) - eye).unit();
    let lean = 0.10 * (time * 0.13).sin() + (ax - mx) * 0.006;
    let level = V(0.0, 1.0, 0.0).cross(ahead).unit();
    let above = ahead.cross(level);
    let (side, up) = (level * lean.cos() + above * lean.sin(), above * lean.cos() - level * lean.sin());
    let mut view = View { cave: scene.cave, eye, ahead, side, up, lamps: Vec::new(), hulls: Vec::new() };
    let mut glows: Vec<Glow> = Vec::new();
    for (k, ship) in scene.ships.iter().enumerate() {
        let place = mix(at(ship.was), at(ship.now), part);
        let far = place.2 - camera;
        if let Some(age) = ship.wreck {
            let age = age as f32 + part;
            let place = at(ship.now) + ship.nose * 2.0;
            if age > 14.0 || !(-10.0..SIGHT).contains(&far) {
                continue;
            }
            let heat = (-age * 0.32).exp();
            view.lamps.push(Lamp { place: place - ship.nose * 3.0, colour: V(2.6, 0.95, 0.25) * heat });
            glows.push(Glow { place, size: 2.0 + 5.0 * (1.0 - heat), colour: V(0.85, 0.24, 0.045) * heat });
            glows.push(Glow { place, size: 1.5 + 1.2 * age, colour: V(1.1, 0.7, 0.35) * (heat * heat) });
            for spark in 0..26 {
                let r = |n: i32| chance(k as i32, spark, n) - 0.5;
                let way = V(r(1), r(2), r(3) - 0.35).unit() * (1.0 + 2.2 * (r(4) + 0.5));
                let flown = way * (4.5 * (1.0 - (-age * 0.28).exp())) * 1.6;
                let fall = V(0.0, -0.03 * age * age, 0.0);
                glows.push(Glow { place: place + flown + fall, size: 0.42, colour: V(2.4, 0.85, 0.2) * heat });
            }
            continue;
        }
        if !(7.0..SIGHT).contains(&far) {
            continue;
        }
        let fast = (at(ship.now) - at(ship.was)).length();
        let flame = if ship.held { V(0.08, 1.3, 0.55) } else { V(1.7, 0.75, 0.16) };
        let tint = if ship.held { V(0.05, 0.62, 0.32) } else { V(0.30, 0.34, 0.44) };
        view.hulls.push(hull(place, ship.nose, tint));
        let tail = place - ship.nose * 1.6;
        glows.push(Glow { place: tail, size: 0.95, colour: flame * 0.8 });
        // A trail along the last move.
        let back = at(ship.now) - at(ship.was);
        let steps = (fast * 1.5) as usize + 1;
        for s in 1..steps + 1 {
            let t = s as f32 / steps as f32;
            glows.push(Glow { place: tail - back * t, size: 0.5 - 0.3 * t, colour: flame * (0.22 * (1.0 - t)) });
        }
        if ship.held {
            glows.push(Glow { place, size: 3.4, colour: V(0.01, 0.13, 0.065) });
        }
        view.lamps.push(Lamp { place: tail, colour: flame * 0.15 });
    }
    // The lights near to what one looks at. They fade towards the edge, so that none goes out at once.
    let focus = eye + ahead * 30.0;
    view.lamps.sort_by_key(|lamp| ((lamp.place - focus).length() * 100.0) as i64);
    view.lamps.truncate(32);
    for lamp in &mut view.lamps {
        lamp.colour = lamp.colour * smooth(48.0, 24.0, (lamp.place - focus).length());
    }

    // Which ships may show in each band of 8 rows.
    let mut bands: Vec<Vec<usize>> = vec![Vec::new(); DOWN / 8];
    for (k, hull) in view.hulls.iter().enumerate() {
        let (x, y, far) = view.on_picture(hull.place);
        if far < 1.0 {
            continue;
        }
        let size = 2.7 * ZOOM / far;
        if x + size < 0.0 || x - size > ACROSS as f32 {
            continue;
        }
        for (b, band) in bands.iter_mut().enumerate() {
            let top = b as f32 * 8.0;
            if y + size > top && y - size < top + 8.0 {
                band.push(k);
            }
        }
    }
    let rows = all(DOWN, |y| view.row(y, &bands[y / 8]));
    let mut light = Vec::with_capacity(ACROSS * DOWN);
    let mut depth = Vec::with_capacity(ACROSS * DOWN);
    for row in &rows {
        for &(colour, far) in row {
            light.push(colour);
            depth.push(far);
        }
    }
    for glow in &glows {
        let (cx, cy, far) = view.on_picture(glow.place);
        if far < 1.5 {
            continue;
        }
        let size = (glow.size * ZOOM / far).max(1.2).min(500.0);
        let colour = glow.colour * (-far * far * 0.00006).exp();
        let (x0, x1) = ((cx - size).max(0.0) as usize, (cx + size + 1.0).max(0.0).min(ACROSS as f32) as usize);
        let (y0, y1) = ((cy - size).max(0.0) as usize, (cy + size + 1.0).max(0.0).min(DOWN as f32) as usize);
        for y in y0..y1 {
            for x in x0..x1 {
                let (dx, dy) = ((x as f32 + 0.5 - cx) / size, (y as f32 + 0.5 - cy) / size);
                let d = dx * dx + dy * dy;
                // Soft where it meets a wall.
                let i = y * ACROSS + x;
                let room = ((depth[i] - far) / glow.size + 1.0).max(0.0).min(1.0);
                if d < 1.0 && room > 0.0 {
                    light[i] = light[i] + colour * ((1.0 - d) * (1.0 - d) * room);
                }
            }
        }
    }
    finish(&light)
}

/// Bright spots spill over, and the light becomes a picture.
fn finish(light: &[V]) -> Vec<u8> {
    const LESS: usize = 4;
    let (w, h) = (ACROSS / LESS, DOWN / LESS);
    let mut small = vec![V(0.0, 0.0, 0.0); w * h];
    for y in 0..DOWN {
        for x in 0..ACROSS {
            let c = light[y * ACROSS + x];
            let over = |a: f32| (a - 0.55).max(0.0).min(2.0) / 16.0;
            let i = y / LESS * w + x / LESS;
            small[i] = small[i] + V(over(c.0), over(c.1), over(c.2));
        }
    }
    for pass in 0..4 {
        let (step, count) = if pass % 2 == 0 { (1, w) } else { (w, h) };
        let reach = if pass < 2 { 3 } else { 9 };
        let old = small.clone();
        for i in 0..w * h {
            let place = if step == 1 { i % w } else { i / w };
            let mut sum = V(0.0, 0.0, 0.0);
            let mut weight = 0.0;
            for k in 0..2 * reach + 1 {
                if place + k >= reach && place + k - reach < count {
                    let part = 1.0 - (k as f32 - reach as f32).abs() / (reach as f32 + 1.0);
                    sum = sum + old[i + k * step - reach * step] * part;
                    weight += part;
                }
            }
            small[i] = sum * (1.0 / weight);
        }
    }
    let mut out = format!("P6\n{ACROSS} {DOWN}\n255\n").into_bytes();
    for y in 0..DOWN {
        for x in 0..ACROSS {
            let (sx, sy) = ((x as f32 + 0.5) / LESS as f32 - 0.5, (y as f32 + 0.5) / LESS as f32 - 0.5);
            let (ix, iy) = (sx.max(0.0) as usize, sy.max(0.0) as usize);
            let (jx, jy) = ((ix + 1).min(w - 1), (iy + 1).min(h - 1));
            let (tx, ty) = ((sx - ix as f32).max(0.0), (sy - iy as f32).max(0.0));
            let soft = mix(mix(small[iy * w + ix], small[iy * w + jx], tx), mix(small[jy * w + ix], small[jy * w + jx], tx), ty);
            let (u, v) = (x as f32 / ACROSS as f32 - 0.5, y as f32 / DOWN as f32 - 0.5);
            let dark = 1.0 - 0.9 * (u * u + v * v);
            let c = (light[y * ACROSS + x] + soft * 1.1) * dark;
            for part in [c.0, c.1, c.2] {
                let shown = (1.0 - (-part * 1.8).exp()).max(0.0).powf(0.56);
                out.push((shown * 255.0 + 0.5) as u8);
            }
        }
    }
    out
}

fn pictures(cave: &[u8], guarded: bool, count: usize, every: usize) {
    let mut scene = Scene::new(cave, DRAWN, guarded);
    let mut out = std::io::stdout().lock();
    let (mut camera, mut speed) = (6.0, 0.0);
    let mut picture = 0;
    for tick in 0..count {
        scene.tick();
        for step in 0..STEPS {
            // The camera keeps up with the middle of the swarm, and drifts on when it is gone.
            let (mut sum, mut alive) = (0.0, 0.0);
            for ship in &scene.ships {
                if ship.wreck.is_none() {
                    sum += ship.now.2 as f32;
                    alive += 1.0;
                }
            }
            let goal = if alive > 5.0 { ((sum / alive - 52.0 - camera) * 0.06).max(0.3) } else { 0.5 };
            speed += (goal - speed) * 0.08;
            camera = (camera + speed).min(DEPTH as f32 - 80.0);
            if picture % every == 0 {
                let part = (step + 1) as f32 / STEPS as f32;
                eprintln!("{}", scene.crashes);
                if out.write_all(&draw(&scene, camera, part, tick as f32 + part)).is_err() {
                    return;
                }
            }
            picture += 1;
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cave = dig();
    if args.first().map(String::as_str) == Some("--ppm") {
        let count = |k: usize| args.get(k).and_then(|n| n.parse().ok()).unwrap_or(0);
        pictures(&cave, false, count(1), count(3).max(1));
        pictures(&cave, true, count(2), count(3).max(1));
        return;
    }
    const SHIPS: usize = 1000;
    let mut scene = Scene::new(&cave, SHIPS, false);
    let mut ticks = 0;
    while scene.crashes < SHIPS && ticks < 2000 {
        scene.tick();
        ticks += 1;
    }
    println!("without the guard: {} of {SHIPS} ships crashed in {ticks} ticks", scene.crashes);
    let mut scene = Scene::new(&cave, SHIPS, true);
    let start = Instant::now();
    for _ in 0..2000 {
        scene.tick();
    }
    let each = start.elapsed().as_secs_f64() * 1e6 / (SHIPS * 2000) as f64;
    println!("with it: {} of {SHIPS} ships crashed in 2,000 ticks, at {each:.1} µs for each ship and tick", scene.crashes);
    if scene.crashes > 0 {
        std::process::exit(1);
    }
}
