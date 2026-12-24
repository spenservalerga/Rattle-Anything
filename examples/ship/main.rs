//! A thousand ships in a cave, each with a pilot who wants to crash. Without the guard they all do, within
//! seconds. With it nobody can.
//!
//!     rattle-anything run --release examples/ship/main.rs                  # 10,000 ticks, and counts the crashes
//!     rattle-anything run --release examples/ship/main.rs --ppm 90 300 > ship.ppm
//!
//! `guard.rt` is the port in ../ports/ship-rt. Rattle proved that a ship that it steers never touches rock,
//! whatever the cave and whatever the pilot does. This file isn't proved: it makes the cave, has the pilots
//! choose, looks for crashes with a check of its own, and draws. `--ppm A B` writes pictures of A ticks without
//! the guard and B with it, two for each, and to stderr how many ships have crashed by then.
//!
//! The ships fly through one another: the proof is about rock.

mod guard;

use std::io::Write;
use std::time::Instant;

const WIDTH: usize = 640;
const HEIGHT: usize = 360;
const SHIPS: usize = 1000;
/// How many cells on each side a block of the first, rough cave has.
const BLOCK: usize = 8;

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

/// A cave: rough blocks of rock at random, worn down until they are rounded, and only the largest hollow kept.
fn dig(dice: &mut Dice) -> Vec<u8> {
    let (w, h) = (WIDTH / BLOCK + 1, HEIGHT / BLOCK + 1);
    let edge = |x: usize, y: usize| x < 2 || y < 2 || x + 3 > w || y + 3 > h;
    let mut rough = vec![0u8; w * h];
    for y in 0..h {
        for x in 0..w {
            rough[y * w + x] = (edge(x, y) || dice.roll(100) < 42) as u8;
        }
    }
    for _ in 0..4 {
        let old = rough.clone();
        for y in 1..h - 1 {
            for x in 1..w - 1 {
                let mut near = 0;
                for dy in 0..3 {
                    for dx in 0..3 {
                        near += old[(y + dy - 1) * w + x + dx - 1];
                    }
                }
                rough[y * w + x] = (edge(x, y) || near >= 5) as u8;
            }
        }
    }
    let mut cave = vec![1u8; WIDTH * HEIGHT];
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let (left, top) = (x / BLOCK, y / BLOCK);
            let (right, down) = ((x % BLOCK) as i32, (y % BLOCK) as i32);
            let at = |dx: usize, dy: usize| rough[(top + dy) * w + left + dx] as i32;
            let b = BLOCK as i32;
            let above = at(0, 0) * (b - right) + at(1, 0) * right;
            let below = at(0, 1) * (b - right) + at(1, 1) * right;
            cave[y * WIDTH + x] = (2 * (above * (b - down) + below * down) >= b * b) as u8;
        }
    }
    largest(&cave)
}

/// The cave with every hollow filled in but the largest.
fn largest(cave: &[u8]) -> Vec<u8> {
    let mut seen = vec![0usize; cave.len()];
    let (mut best, mut most) = (0, 0);
    let mut number = 0;
    for start in 0..cave.len() {
        if cave[start] != 0 || seen[start] != 0 {
            continue;
        }
        number += 1;
        seen[start] = number;
        let mut todo = vec![start];
        let mut size = 0;
        while let Some(i) = todo.pop() {
            size += 1;
            for next in [i - 1, i + 1, i - WIDTH, i + WIDTH] {
                if cave[next] == 0 && seen[next] == 0 {
                    seen[next] = number;
                    todo.push(next);
                }
            }
        }
        if size > most {
            (best, most) = (number, size);
        }
    }
    seen.iter().map(|&n| (n != best) as u8).collect()
}

/// Whether a ship that goes from one place to another touches rock: a check of this file's own.
fn hits(cave: &[u8], from: (u32, u32), to: (i64, i64)) -> bool {
    let (ax, ay) = (from.0 as i64, from.1 as i64);
    for y in ay.min(to.1) - 2..ay.max(to.1) + 3 {
        for x in ax.min(to.0) - 2..ax.max(to.0) + 3 {
            if x < 0 || y < 0 || x >= WIDTH as i64 || y >= HEIGHT as i64 || cave[y as usize * WIDTH + x as usize] != 0 {
                return true;
            }
        }
    }
    false
}

#[derive(Clone, Copy)]
struct Ship {
    was: (u32, u32),
    now: (u32, u32),
    /// The piece of rock that the pilot steers at.
    aim: (u32, u32),
    /// How many ticks the pilot still steers at it.
    keen: usize,
    /// How many ticks ago it crashed.
    wreck: Option<usize>,
}

struct Scene {
    cave: Vec<u8>,
    ships: Vec<Ship>,
    dice: Dice,
    guarded: bool,
    crashes: usize,
}

impl Scene {
    fn new(guarded: bool) -> Scene {
        let mut dice = Dice(0x5EED_CA5E);
        let cave = dig(&mut dice);
        let mut ships = Vec::with_capacity(SHIPS);
        while ships.len() < SHIPS {
            let (x, y) = (dice.roll(WIDTH), dice.roll(HEIGHT));
            let now = (x as u32, y as u32);
            // In the open, so that everybody sees the walls coming.
            let clear = (0..13).all(|k| (0..13).all(|n| x + n >= 6 && y + k >= 6 && cave.get((y + k - 6) * WIDTH + x + n - 6) == Some(&0)));
            if clear {
                ships.push(Ship { was: now, now, aim: now, keen: 0, wreck: None });
            }
        }
        Scene { cave, ships, dice, guarded, crashes: 0 }
    }

    /// One tick: each pilot pushes towards some rock, as hard as the ship can.
    fn tick(&mut self) {
        for k in 0..self.ships.len() {
            let mut ship = self.ships[k];
            if let Some(age) = ship.wreck {
                self.ships[k].wreck = Some(age + 1);
                continue;
            }
            if ship.keen == 0 || ship.was == ship.now {
                while self.cave[ship.aim.1 as usize * WIDTH + ship.aim.0 as usize] == 0 || ship.keen == 0 {
                    ship.aim = (self.dice.roll(WIDTH) as u32, self.dice.roll(HEIGHT) as u32);
                    ship.keen = 20 + self.dice.roll(60);
                }
                if ship.was == ship.now && self.dice.roll(6) == 0 {
                    ship.keen = 1;
                }
            }
            ship.keen -= 1;
            let toward = |aim: u32, now: u32| if aim > now { 2 } else { (aim == now) as u8 };
            let push = toward(ship.aim.0, ship.now.0) + 3 * toward(ship.aim.1, ship.now.1);
            let next = if self.guarded {
                let next = guard::steer(&self.cave, WIDTH as u32, ship.was.0, ship.was.1, ship.now.0, ship.now.1, push);
                (next.0 as i64, next.1 as i64)
            } else {
                let goes = |was: u32, now: u32, push: u8| 2 * now as i64 - was as i64 + push as i64 - 1;
                (goes(ship.was.0, ship.now.0, push % 3), goes(ship.was.1, ship.now.1, push / 3))
            };
            if hits(&self.cave, ship.now, next) {
                ship.wreck = Some(0);
                self.crashes += 1;
            } else {
                ship.was = ship.now;
                ship.now = (next.0 as u32, next.1 as u32);
            }
            self.ships[k] = ship;
        }
    }
}

/// Two pixels for each cell on each side.
struct Canvas {
    ground: Vec<[i32; 3]>,
    glow: Vec<[i32; 3]>,
}

const ACROSS: usize = WIDTH * 2;
const DOWN: usize = HEIGHT * 2;

impl Canvas {
    fn new(cave: &[u8]) -> Canvas {
        let rock = |x: i32, y: i32| {
            let (x, y) = (x.clamp(0, WIDTH as i32 - 1) as usize, y.clamp(0, HEIGHT as i32 - 1) as usize);
            cave[y * WIDTH + x] != 0
        };
        let mut ground = Vec::with_capacity(ACROSS * DOWN);
        for y in 0..DOWN as i32 / 2 {
            let mut row = Vec::with_capacity(ACROSS);
            for x in 0..WIDTH as i32 {
                // Rock is brighter the closer it is to the open.
                let depth = (1..8).find(|&d| [(d, 0), (-d, 0), (0, d), (0, -d)].iter().any(|&(dx, dy)| !rock(x + dx, y + dy)));
                let colour = match (rock(x, y), depth) {
                    (false, _) => [11, 13, 24],
                    (true, Some(1)) => [148, 122, 176],
                    (true, Some(d)) => [74 - 5 * d, 60 - 4 * d, 98 - 6 * d],
                    (true, None) => [34, 29, 48],
                };
                row.extend([colour; 2]);
            }
            ground.extend_from_slice(&row);
            ground.extend_from_slice(&row);
        }
        Canvas { ground, glow: vec![[0; 3]; ACROSS * DOWN] }
    }

    fn add(&mut self, x: i64, y: i64, colour: [i32; 3], part: i32) {
        if x >= 0 && y >= 0 && x < ACROSS as i64 && y < DOWN as i64 {
            let glow = &mut self.glow[y as usize * ACROSS + x as usize];
            for k in 0..3 {
                glow[k] = glow[k].max(colour[k] * part / 100);
            }
        }
    }

    /// The ships on their way through a tick: at its middle, or at its end.
    fn draw(&mut self, ships: &[Ship], end: bool) -> Vec<u8> {
        for glow in &mut self.glow {
            *glow = glow.map(|c| c * 90 / 100);
        }
        for ship in ships {
            let (from, to) = (ship.was, ship.now);
            let (x, y) = (to.0 as i64 * 2, to.1 as i64 * 2);
            if let Some(age) = ship.wreck {
                // A burst that grows and fades.
                let size = 4 + 3 * age as i64;
                for dy in -size..size + 1 {
                    for dx in -size..size + 1 {
                        let far = dx * dx + dy * dy;
                        if age < 6 && far <= size * size && far * 3 >= size * size {
                            self.add(x + dx, y + dy, [255, 110, 60], 100 - 15 * age as i32);
                        }
                    }
                }
                continue;
            }
            let (fx, fy) = (from.0 as i64 * 2, from.1 as i64 * 2);
            let (hx, hy) = ((fx + x) / 2, (fy + y) / 2);
            let (fx, fy, x, y) = if end { (hx, hy, x, y) } else { (fx, fy, hx, hy) };
            let far = (x - fx).abs().max((y - fy).abs());
            // Slow ships are blue and fast ones yellow.
            let heat = (far as i32 * 14).min(100);
            let colour = [90 + 165 * heat / 100, 190 + 30 * heat / 100, 255 - 165 * heat / 100];
            for step in 0..far {
                let (tx, ty) = (fx + (x - fx) * step / far, fy + (y - fy) * step / far);
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    self.add(tx + dx, ty + dy, colour, 60);
                }
            }
            for dy in -3..5 {
                for dx in -3..5 {
                    let corner = (dx == -3 || dx == 4) && (dy == -3 || dy == 4);
                    self.add(x + dx, y + dy, colour, if corner { 40 } else { 100 });
                }
            }
        }
        let mut out = format!("P6\n{ACROSS} {DOWN}\n255\n").into_bytes();
        for (ground, glow) in self.ground.iter().zip(&self.glow) {
            for k in 0..3 {
                out.push((ground[k] + glow[k]).min(255) as u8);
            }
        }
        out
    }
}

fn pictures(guarded: bool, count: usize) {
    let mut scene = Scene::new(guarded);
    let mut canvas = Canvas::new(&scene.cave);
    let mut out = std::io::stdout().lock();
    for _ in 0..count {
        scene.tick();
        for end in [false, true] {
            eprintln!("{}", scene.crashes);
            if out.write_all(&canvas.draw(&scene.ships, end)).is_err() {
                return;
            }
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--ppm") {
        let count = |k: usize| args.get(k).and_then(|n| n.parse().ok()).unwrap_or(0);
        pictures(false, count(1));
        pictures(true, count(2));
        return;
    }
    let mut scene = Scene::new(false);
    let mut ticks = 0;
    while scene.crashes < SHIPS && ticks < 10_000 {
        scene.tick();
        ticks += 1;
    }
    println!("without the guard: {} of {SHIPS} ships crashed in {ticks} ticks", scene.crashes);
    let mut scene = Scene::new(true);
    let start = Instant::now();
    for _ in 0..10_000 {
        scene.tick();
    }
    let each = start.elapsed().as_secs_f64() * 1e9 / (SHIPS * 10_000) as f64;
    println!("with it: {} of {SHIPS} ships crashed in 10,000 ticks, at {each:.0} ns for each ship and tick", scene.crashes);
    if scene.crashes > 0 {
        std::process::exit(1);
    }
}
