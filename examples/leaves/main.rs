//! A spray of leaves in the wind. Put there at random, some of them pass through each other. With a proved check
//! that decides which leaves may stay, none ever do.
//!
//!     rattle-anything run --release examples/leaves/main.rs                # 500 moments, and counts who touches
//!     rattle-anything run --release examples/leaves/main.rs --ppm 40 60 > leaves.ppm
//!
//! `clear.rt` is the port in ../ports/leaves-rt. Rattle proved that two triangles which it says yes to never touch,
//! at any moment and in any wind of the formula below. This file isn't proved: it grows the leaves, guesses the
//! direction in which two of them lie apart, moves them, looks for leaves that touch with a check of its own, and draws.
//! `--ppm A B` writes A pictures of the leaves at random and B of those that were checked, and to stderr how many
//! leaves touch another one in each.
//!
//! The leaves are still: the wind carries them as it carries the whole tree, and they don't flutter.

mod clear;

use clear::{Blade, Spot};
use std::io::Write;
use std::time::Instant;

type V = [f64; 3];

const LEAVES: usize = 260;
/// The corners of a leaf from its stalk around to it again, in metres: along it, and to its side.
const SHAPE: [(f64, f64); 6] = [(0.0, 0.0), (0.018, 0.019), (0.042, 0.018), (0.070, 0.0), (0.042, -0.018), (0.018, -0.019)];
/// The middle of the spray. All of it is further from the trunk than it is high.
const PLACE: V = [6.6, 4.1, 1.5];

fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn add(a: V, b: V, times: f64) -> V {
    [a[0] + b[0] * times, a[1] + b[1] * times, a[2] + b[2] * times]
}

fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V, b: V) -> V {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn unit(a: V) -> V {
    let size = dot(a, a).sqrt();
    [a[0] / size, a[1] / size, a[2] / size]
}

struct Dice(u64);

impl Dice {
    /// A number from `low` to `high`.
    fn roll(&mut self, low: f64, high: f64) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        low + (high - low) * ((self.0 >> 24) % 1_000_000) as f64 / 1_000_000.0
    }
}

/// A flat leaf at rest: its corners in whole micrometres, which is where it really is.
#[derive(Clone, Copy)]
struct Leaf {
    corners: [V; 6],
    normal: V,
    tone: f64,
}

/// The four triangles of a leaf.
const PARTS: [[usize; 3]; 4] = [[0, 1, 2], [0, 2, 3], [0, 3, 4], [0, 4, 5]];

impl Leaf {
    fn new(stalk: V, ahead: V, normal: V, tone: f64) -> Leaf {
        let ahead = unit(ahead);
        let side = unit(cross(normal, ahead));
        let mut corners = [stalk; 6];
        for k in 0..6 {
            let p = add(add(stalk, ahead, SHAPE[k].0), side, SHAPE[k].1);
            corners[k] = [whole(p[0]) as f64 / 1e6, whole(p[1]) as f64 / 1e6, whole(p[2]) as f64 / 1e6];
        }
        Leaf { corners, normal: unit(cross(ahead, side)), tone }
    }

    /// The next leaf that wants to grow: anywhere in the spray, or flat against one that is there.
    fn grow(dice: &mut Dice, others: &[Leaf]) -> Leaf {
        let tone = dice.roll(0.0, 1.0);
        if !others.is_empty() && dice.roll(0.0, 1.0) < 0.45 {
            let other = others[dice.roll(0.0, others.len() as f64 - 0.01) as usize];
            let ahead = unit(sub(other.corners[3], other.corners[0]));
            let side = cross(other.normal, ahead);
            let gap = dice.roll(0.0002, 0.003) * if dice.roll(0.0, 1.0) < 0.5 { 1.0 } else { -1.0 };
            let stalk = add(add(add(other.corners[0], other.normal, gap), ahead, dice.roll(-0.02, 0.03)), side, dice.roll(-0.02, 0.02));
            return Leaf::new(stalk, add(ahead, side, dice.roll(-0.7, 0.7)), other.normal, tone);
        }
        let stalk = [
            PLACE[0] + dice.roll(-0.36, 0.30),
            PLACE[1] + dice.roll(-0.19, 0.17),
            PLACE[2] + dice.roll(-0.12, 0.12),
        ];
        let normal = unit([dice.roll(-0.7, 0.7), dice.roll(0.3, 1.0), dice.roll(0.2, 1.0)]);
        let about = [dice.roll(-1.0, 1.0), dice.roll(-1.0, 1.0), dice.roll(-1.0, 1.0)];
        Leaf::new(stalk, cross(normal, unit(about)), normal, tone)
    }

    /// Where the wind has it.
    fn moved(&self, time: f64, strength: f64) -> [V; 6] {
        let mut corners = self.corners;
        for p in &mut corners {
            *p = blow(*p, time, strength);
        }
        corners
    }
}

/// In micrometres, rounded.
fn whole(metres: f64) -> i64 {
    (metres * 1e6).round() as i64
}

/// The wind: what `Wind.antt` says of it, for a tree in full leaf.
fn blow(p: V, time: f64, strength: f64) -> V {
    let (t, rate) = (time, 1.0);
    let along = 0.83 * p[0] + 0.56 * p[2];
    let gust = strength
        * (0.55
            + 0.30 * (t * 0.61 - along * 0.10).sin()
            + 0.22 * (t * 1.07 + 1.3 - along * 0.17).sin()
            + 0.10 * (t * 1.9 + 4.0).sin());
    let reach = p[1].min((p[0] * p[0] + p[2] * p[2]).sqrt());
    let drift = 0.022 * reach * gust;
    let up = p[1] * p[1] * 0.00055;
    let down = drift * (0.80 + 0.48 * (t * 2.1 - along * 0.16).sin()) + up * (gust + 0.22 * strength * (t * rate).sin());
    let side = drift * 0.36 * (t * 1.87 - along * 0.21).sin() + up * 0.35 * strength * (t * rate * 0.78 + 0.8).sin();
    let lift = drift * 0.30 * (t * 2.35 - along * 0.18).sin() + 0.0018 * gust * (t * 7.4 - along * 6.1).sin();
    [p[0] + 0.83 * down - 0.56 * side, p[1] + lift, p[2] + 0.56 * down + 0.83 * side]
}

fn part(corners: &[V; 6], k: usize) -> [V; 3] {
    [corners[PARTS[k][0]], corners[PARTS[k][1]], corners[PARTS[k][2]]]
}

/// The directions in which two triangles can lie apart, of those that matter: one of these, if there is any.
fn way(a: &[V; 3], b: &[V; 3], k: usize) -> V {
    let edge = |t: &[V; 3], i: usize| sub(t[(i + 1) % 3], t[i]);
    let normal = |t: &[V; 3]| cross(edge(t, 0), edge(t, 1));
    match k {
        0 => normal(a),
        1 => normal(b),
        2..=10 => cross(edge(a, (k - 2) / 3), edge(b, (k - 2) % 3)),
        11..=13 => cross(edge(a, k - 11), normal(a)),
        _ => cross(edge(b, k - 14), normal(b)),
    }
}

const WAYS: usize = 17;

/// How far all of `a` is beyond all of `b` along a direction, and the direction, turned around if that is further.
fn gap(a: &[V; 3], b: &[V; 3], way: V) -> (V, f64) {
    let size = dot(way, way).sqrt();
    if size < 1e-8 {
        return (way, -1.0);
    }
    let way = [way[0] / size, way[1] / size, way[2] / size];
    let (p, q) = ([dot(way, a[0]), dot(way, a[1]), dot(way, a[2])], [dot(way, b[0]), dot(way, b[1]), dot(way, b[2])]);
    let over = p[0].min(p[1]).min(p[2]) - q[0].max(q[1]).max(q[2]);
    let under = q[0].min(q[1]).min(q[2]) - p[0].max(p[1]).max(p[2]);
    if over >= under { (way, over) } else { ([-way[0], -way[1], -way[2]], under) }
}

/// The direction in which two triangles lie furthest apart.
fn furthest(a: &[V; 3], b: &[V; 3]) -> V {
    let mut best = ([0.0, 1.0, 0.0], -1.0);
    for k in 0..WAYS {
        let found = gap(a, b, way(a, b, k));
        if found.1 > best.1 {
            best = found;
        }
    }
    best.0
}

fn meet(a: &[V; 3], b: &[V; 3]) -> bool {
    (0..WAYS).all(|k| gap(a, b, way(a, b, k)).1 <= 0.0)
}

fn blade(t: &[V; 3]) -> Blade {
    let spot = |p: V| Spot { x: whole(p[0]), y: whole(p[1]), z: whole(p[2]) };
    Blade { one: spot(t[0]), two: spot(t[1]), three: spot(t[2]) }
}

fn close(a: &[V; 6], b: &[V; 6]) -> bool {
    // No leaf is longer than 7 cm, and the wind hardly stretches them.
    let d = sub(a[2], b[2]);
    dot(d, d) < 0.15 * 0.15
}

/// Whether two leaves can't touch, says the proved check: each triangle of one against each of the other.
fn never_touch(a: &Leaf, b: &Leaf) -> bool {
    for i in 0..4 {
        for j in 0..4 {
            let (s, t) = (part(&a.corners, i), part(&b.corners, j));
            let way = furthest(&s, &t);
            let way = Spot { x: (way[0] * 1e6) as i64, y: (way[1] * 1e6) as i64, z: (way[2] * 1e6) as i64 };
            if !clear::clear(&blade(&s), &blade(&t), &way) {
                return false;
            }
        }
    }
    true
}

/// Which leaves touch another one where they are now, says a check of this file's own.
fn touching(now: &[[V; 6]]) -> Vec<bool> {
    let mut found = vec![false; now.len()];
    for a in 0..now.len() {
        for b in a + 1..now.len() {
            if close(&now[a], &now[b]) && (0..16).any(|k| meet(&part(&now[a], k / 4), &part(&now[b], k % 4))) {
                found[a] = true;
                found[b] = true;
            }
        }
    }
    found
}

/// The leaves of a spray, and how many were turned away.
fn spray(checked: bool) -> (Vec<Leaf>, usize) {
    let mut dice = Dice(0x1EAF_5EED);
    let mut leaves: Vec<Leaf> = Vec::new();
    let mut refused = 0;
    while leaves.len() < LEAVES {
        let leaf = Leaf::grow(&mut dice, &leaves);
        if checked && !leaves.iter().all(|other| never_touch(&leaf, other)) {
            refused += 1;
        } else {
            leaves.push(leaf);
        }
    }
    (leaves, refused)
}

const WIDE: usize = 1280;
const HIGH: usize = 720;

/// From the front, a little from above.
fn draw(leaves: &[Leaf], now: &[[V; 6]], touch: &[bool]) -> Vec<u8> {
    let mut picture = vec![0u8; WIDE * HIGH * 3];
    for y in 0..HIGH {
        for x in 0..WIDE {
            let part = y as f64 / HIGH as f64;
            let at = 3 * (y * WIDE + x);
            picture[at] = (13.0 + 10.0 * part) as u8;
            picture[at + 1] = (19.0 + 13.0 * part) as u8;
            picture[at + 2] = (31.0 + 11.0 * part) as u8;
        }
    }
    let mut nearest = vec![-1e9f64; WIDE * HIGH];
    let (toward, across) = (unit([0.1, 0.25, 1.0]), unit([1.0, 0.0, -0.1]));
    let above = cross(toward, across);
    let middle = add(PLACE, [0.045, 0.0, 0.03], 1.0);
    let seen = |p: V| {
        let d = sub(p, middle);
        [WIDE as f64 / 2.0 + dot(d, across) * 1500.0, HIGH as f64 / 2.0 - dot(d, above) * 1500.0, dot(d, toward)]
    };
    for (k, leaf) in leaves.iter().enumerate() {
        let light = 0.45 + 0.55 * dot(leaf.normal, unit([-0.4, 0.8, 0.5])).abs();
        let base = if touch[k] { [255.0, 96.0, 64.0] } else { [70.0 + 50.0 * leaf.tone, 158.0 + 40.0 * leaf.tone, 78.0] };
        let (stalk, tip) = (seen(now[k][0]), seen(now[k][3]));
        for i in 0..4 {
            let t = part(&now[k], i);
            let (a, b, c) = (seen(t[0]), seen(t[1]), seen(t[2]));
            let area = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
            if area.abs() < 1e-6 {
                continue;
            }
            let low = |i: usize, most: usize| (a[i].min(b[i]).min(c[i]).max(0.0) as usize).min(most);
            let high = |i: usize, most: usize| ((a[i].max(b[i]).max(c[i]).max(0.0) as usize) + 1).min(most);
            for y in low(1, HIGH)..high(1, HIGH) {
                for x in low(0, WIDE)..high(0, WIDE) {
                    let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
                    let v = ((px - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (py - a[1])) / area;
                    let w = ((b[0] - a[0]) * (py - a[1]) - (px - a[0]) * (b[1] - a[1])) / area;
                    if v < 0.0 || w < 0.0 || v + w > 1.0 {
                        continue;
                    }
                    let depth = a[2] + v * (b[2] - a[2]) + w * (c[2] - a[2]);
                    let at = y * WIDE + x;
                    if depth <= nearest[at] {
                        continue;
                    }
                    nearest[at] = depth;
                    // The rib in the middle, darker.
                    let (dx, dy) = (tip[0] - stalk[0], tip[1] - stalk[1]);
                    let off = ((px - stalk[0]) * dy - (py - stalk[1]) * dx).abs() / (dx * dx + dy * dy).sqrt().max(1.0);
                    let shade = light * (0.72 + 1.6 * (depth + 0.15).clamp(0.0, 0.3)) * if off < 1.3 { 0.72 } else { 1.0 };
                    for n in 0..3 {
                        picture[3 * at + n] = (base[n] * shade).clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
    }
    picture
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(|a| a.as_str()) == Some("--ppm") {
        let count = |k: usize| args.get(k).and_then(|a| a.parse::<usize>().ok()).unwrap_or(40);
        let mut out = std::io::stdout();
        for (checked, pictures) in [(false, count(2)), (true, count(3))] {
            let (leaves, _) = spray(checked);
            for n in 0..pictures {
                let now: Vec<[V; 6]> = leaves.iter().map(|l| l.moved(n as f64 * 0.12, 1.0)).collect();
                let touch = touching(&now);
                eprintln!("{}", touch.iter().filter(|&&t| t).count());
                out.write_all(format!("P6\n{WIDE} {HIGH}\n255\n").as_bytes()).unwrap();
                out.write_all(&draw(&leaves, &now, &touch)).unwrap();
            }
        }
        return;
    }
    const MOMENTS: usize = 500;
    for checked in [false, true] {
        let start = Instant::now();
        let (leaves, refused) = spray(checked);
        let took = start.elapsed().as_secs_f64();
        let mut dice = Dice(0xB10E5);
        let mut ever = vec![false; leaves.len()];
        for _ in 0..MOMENTS {
            // Any moment of a year, in a wind of any strength.
            let (time, strength) = (dice.roll(0.0, 3.0e7), dice.roll(0.0, 1.0));
            let now: Vec<[V; 6]> = leaves.iter().map(|l| l.moved(time, strength)).collect();
            for (k, touch) in touching(&now).iter().enumerate() {
                ever[k] |= *touch;
            }
        }
        let count = ever.iter().filter(|&&t| t).count();
        if checked {
            println!("with the check: {count} of {LEAVES} leaves touched another at {MOMENTS} moments; it turned {refused} away, in {took:.1} s");
        } else {
            println!("at random: {count} of {LEAVES} leaves touched another at {MOMENTS} moments");
        }
    }
}
