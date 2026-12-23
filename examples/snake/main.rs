//! A rattlesnake in the desert, path traced: one file, no crates.
//!
//!     rattle-anything run --release examples/snake/main.rs snake.png          # a quick picture
//!     rattle-anything run --release examples/snake/main.rs snake.png 1280 200 # the one on the page
//!
//! The numbers are the picture's width and how many paths of light to follow for each pixel.
//! Nothing here is proved. Rattle's own repository has a ray tracer that is: rattle/examples/ray_tracer.

use std::ops::{Add, Mul, Neg, Sub};
use std::sync::atomic::{AtomicUsize, Ordering};

// Vectors, for places, directions and colours.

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
impl Mul<V> for V {
    type Output = V;
    fn mul(self, o: V) -> V {
        V(self.0 * o.0, self.1 * o.1, self.2 * o.2)
    }
}
impl Neg for V {
    type Output = V;
    fn neg(self) -> V {
        self * -1.0
    }
}
impl V {
    fn dot(self, o: V) -> f32 {
        self.0 * o.0 + self.1 * o.1 + self.2 * o.2
    }
    fn cross(self, o: V) -> V {
        V(
            self.1 * o.2 - self.2 * o.1,
            self.2 * o.0 - self.0 * o.2,
            self.0 * o.1 - self.1 * o.0,
        )
    }
    fn length(self) -> f32 {
        self.dot(self).sqrt()
    }
    fn unit(self) -> V {
        self * (1.0 / self.length().max(1e-12))
    }
}

fn mix(a: V, b: V, t: f32) -> V {
    a + (b - a) * t
}

fn smooth(low: f32, high: f32, x: f32) -> f32 {
    let t = ((x - low) / (high - low)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Random numbers: xorshift, one for each row of the picture, so that threads don't change it.
struct Random(u64);

impl Random {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 * (1.0 / 16777216.0)
    }
    fn direction(&mut self) -> V {
        let y = 1.0 - 2.0 * self.next();
        let r = (1.0 - y * y).max(0.0).sqrt();
        let a = self.next() * std::f32::consts::TAU;
        V(r * a.cos(), y, r * a.sin())
    }
}

/// Smooth noise from 0 to 1 over the plane.
fn noise(x: f32, y: f32) -> f32 {
    let corner = |i: i32, j: i32| {
        let mut h = (i as u32).wrapping_mul(0x9E37_79B1) ^ (j as u32).wrapping_mul(0x85EB_CA77);
        h = (h ^ (h >> 15)).wrapping_mul(0xC2B2_AE3D);
        ((h ^ (h >> 13)) & 0xFFFF) as f32 * (1.0 / 65535.0)
    };
    let (i, j) = (x.floor(), y.floor());
    let (u, v) = (smooth(0.0, 1.0, x - i), smooth(0.0, 1.0, y - j));
    let (i, j) = (i as i32, j as i32);
    let near = corner(i, j) * (1.0 - u) + corner(i + 1, j) * u;
    let far = corner(i, j + 1) * (1.0 - u) + corner(i + 1, j + 1) * u;
    near * (1.0 - v) + far * v
}

// The scene: spheres, close enough along a curve to make a body.

#[derive(Clone, Copy, PartialEq)]
enum Skin {
    Snake,
    Rattle,
    Eye,
    Tongue,
    Stone,
    Cactus,
}

#[derive(Clone, Copy)]
struct Ball {
    centre: V,
    radius: f32,
    skin: Skin,
    /// The curve's direction here, and how far along it this is.
    along: V,
    distance: f32,
}

/// A box around some balls. The tree is in the order of a walk through it: a ray that misses a box
/// goes on at `skip`, past all that is inside.
#[derive(Clone, Copy)]
struct Node {
    low: V,
    high: V,
    first: usize,
    last: usize,
    skip: usize,
}

fn tree(balls: &[Ball], first: usize, last: usize, nodes: &mut Vec<Node>) {
    let mut low = V(1e9, 1e9, 1e9);
    let mut high = V(-1e9, -1e9, -1e9);
    for b in &balls[first..last] {
        let (c, r) = (b.centre, b.radius);
        low = V(low.0.min(c.0 - r), low.1.min(c.1 - r), low.2.min(c.2 - r));
        high = V(
            high.0.max(c.0 + r),
            high.1.max(c.1 + r),
            high.2.max(c.2 + r),
        );
    }
    let here = nodes.len();
    let leaf = last - first <= 4;
    nodes.push(Node {
        low,
        high,
        first,
        last: if leaf { last } else { first },
        skip: 0,
    });
    if !leaf {
        // Neighbours in the list are neighbours in space, so the middle is a fair place to cut.
        let middle = (first + last) / 2;
        tree(balls, first, middle, nodes);
        tree(balls, middle, last, nodes);
    }
    nodes[here].skip = nodes.len();
}

/// A smooth curve through the points, as balls that overlap.
fn curve(
    points: &[V],
    skin: Skin,
    spacing: f32,
    radius: impl Fn(f32) -> f32,
    balls: &mut Vec<Ball>,
) {
    let at = |i: usize| points[i.min(points.len() - 1)];
    let mut walked = 0.0;
    let mut due = 0.0;
    let mut last = points[0];
    let mut total = 0.0;
    for pass in 0..2 {
        for i in 0..points.len() - 1 {
            let (a, b, c, d) = (at(i.saturating_sub(1)), at(i), at(i + 1), at(i + 2));
            for step in 1..=200 {
                let t = step as f32 / 200.0;
                let p = (b * 2.0
                    + (c - a) * t
                    + (a * 2.0 - b * 5.0 + c * 4.0 - d) * (t * t)
                    + (b * 3.0 - a - c * 3.0 + d) * (t * t * t))
                    * 0.5;
                let move_ = p - last;
                walked += move_.length();
                if pass == 1 && walked >= due {
                    balls.push(Ball {
                        centre: p,
                        radius: radius(walked / total),
                        skin,
                        along: move_.unit(),
                        distance: walked,
                    });
                    due += spacing;
                }
                last = p;
            }
        }
        total = walked;
        walked = 0.0;
        last = points[0];
    }
}

fn ball(centre: V, radius: f32, skin: Skin) -> Ball {
    Ball {
        centre,
        radius,
        skin,
        along: V(0.0, 0.0, 1.0),
        distance: 0.0,
    }
}

fn scene() -> Vec<Ball> {
    let mut balls = Vec::new();
    // The snake, from its tail: out and up, one turn on the ground, more on top of it, then the neck.
    let mut path = vec![V(1.98, 0.98, 0.95), V(1.95, 0.62, 0.92), V(1.93, 0.3, 0.75)];
    for k in 0..23 {
        let turn = k as f32 / 8.0;
        let a = 0.25 - turn * std::f32::consts::TAU;
        let r = 1.62 - 0.33 * turn;
        path.push(V(
            r * a.cos(),
            0.2 + 0.3 * (turn - 0.75).max(0.0),
            r * a.sin(),
        ));
    }
    path.extend_from_slice(&[
        V(-0.55, 0.98, 0.1),
        V(-0.35, 1.3, -0.22),
        V(0.02, 1.68, -0.12),
        V(0.2, 1.93, 0.25),
        V(0.26, 1.98, 0.6),
    ]);
    curve(
        &path,
        Skin::Snake,
        0.035,
        |t| 0.225 * smooth(-0.04, 0.3, t).max(0.3) * (1.0 - 0.42 * smooth(0.82, 0.97, t)),
        &mut balls,
    );

    // The head, wide at the jaw, then the eyes and a forked tongue.
    let head = V(0.26, 1.98, 0.6);
    let front = V(0.1, -0.1, 1.0).unit();
    let side = V(0.0, 1.0, 0.0).cross(front).unit();
    let up = front.cross(side);
    for k in 0..26 {
        let t = k as f32 / 25.0;
        let wide = 0.125 * (1.0 - smooth(0.25, 1.0, t)) * smooth(-0.35, 0.2, t);
        let r = 0.15 - 0.062 * t * t;
        for s in [-1.0, -0.5, 0.0, 0.5, 1.0] {
            let c = head + front * (t * 0.44 - 0.03) + side * (wide * s) - up * (0.03 * t);
            balls.push(Ball {
                centre: c,
                radius: r,
                skin: Skin::Snake,
                along: front,
                distance: 100.0 + t * 0.44,
            });
        }
    }
    for s in [-1.0, 1.0] {
        balls.push(ball(
            head + front * 0.2 + side * (0.158 * s) + up * 0.082,
            0.05,
            Skin::Eye,
        ));
        let tip = head + front * 0.47 - up * 0.06;
        let fork = [
            tip,
            tip + front * 0.12 - up * 0.05,
            tip + front * 0.2 - up * 0.13 + side * (0.015 * s),
            tip + front * 0.25 - up * 0.2 + side * (0.07 * s),
            tip + front * 0.32 - up * 0.23 + side * (0.12 * s),
        ];
        curve(
            &fork,
            Skin::Tongue,
            0.006,
            |t| 0.014 - 0.007 * t,
            &mut balls,
        );
    }
    // The rattle: rings that get smaller, up from the tail.
    for k in 0..9 {
        let h = k as f32;
        let c = V(1.98 + 0.004 * h * h, 1.0 + h * 0.066, 0.95 + 0.012 * h);
        let r = 0.088 - 0.0045 * h;
        balls.push(ball(c, r, Skin::Rattle));
        balls.push(ball(c + V(0.0, 0.03, 0.0), r * 0.72, Skin::Rattle));
    }

    // Stones, and two cactuses far behind.
    let mut random = Random(0x5EED_1234_ABCD);
    for _ in 0..170 {
        let a = random.next() * std::f32::consts::TAU;
        let d = 2.3 + 11.0 * random.next() * random.next();
        let r = 0.02 + 0.1 * random.next() * random.next() * random.next();
        balls.push(ball(V(d * a.cos(), r * 0.35, d * a.sin()), r, Skin::Stone));
    }
    for (x, z, k) in [(-8.6, -19.0, 1.0f32), (10.6, -26.0, 1.1)] {
        let p = |dx: f32, y: f32| V(x + dx * k, y * k, z);
        let trunk = [p(0.0, -0.2), p(0.0, 1.5), p(0.02, 3.0), p(0.0, 4.2)];
        curve(&trunk, Skin::Cactus, 0.08, |_| 0.33 * k, &mut balls);
        let left = [p(0.0, 1.5), p(-0.8, 1.55), p(-1.05, 2.0), p(-1.05, 3.0)];
        curve(&left, Skin::Cactus, 0.07, |_| 0.22 * k, &mut balls);
        let right = [p(0.0, 2.0), p(0.7, 2.05), p(0.95, 2.5), p(0.95, 3.5)];
        curve(&right, Skin::Cactus, 0.07, |_| 0.2 * k, &mut balls);
    }
    balls
}

// Light.

const SUN: V = V(-0.735, 0.335, 0.589);
const SUNLIGHT: V = V(6.4, 3.7, 1.9);

fn sky(d: V) -> V {
    let h = d.1.max(0.0);
    let toward = (d.dot(SUN) * 0.5 + 0.5).max(0.0);
    let horizon = mix(V(0.86, 0.42, 0.34), V(1.25, 0.72, 0.36), toward);
    let mut c = mix(horizon, V(0.36, 0.27, 0.46), smooth(0.0, 0.25, h));
    c = mix(c, V(0.07, 0.12, 0.33), smooth(0.08, 0.6, h));
    // Thin clouds, lit from below.
    if d.1 > 0.02 {
        let (x, y) = (d.0 / (d.1 + 0.12), d.2 / (d.1 + 0.12));
        let n = noise(x * 0.8 + 7.0, y * 2.6) * 0.55
            + noise(x * 2.1, y * 6.0 + 3.0) * 0.3
            + noise(x * 5.0, y * 13.0) * 0.15;
        c = mix(
            c,
            V(1.15, 0.6, 0.42),
            0.6 * smooth(0.52, 0.8, n) * smooth(0.02, 0.12, d.1),
        );
    }
    // Two ranges of flat hills.
    let a = d.0.atan2(-d.2);
    for (seed, height, colour) in [
        (3.0, 0.085, V(0.5, 0.27, 0.32)),
        (11.0, 0.05, V(0.3, 0.15, 0.19)),
    ] {
        let n = noise(a * 5.0 + seed, seed);
        let mesa = height * (0.25 + 0.75 * smooth(0.42, 0.6, n)) + 0.006 * noise(a * 60.0, seed);
        c = mix(colour, c, smooth(mesa - 0.002, mesa + 0.002, d.1));
    }
    c
}

struct Hit {
    t: f32,
    place: V,
    normal: V,
    colour: V,
    /// How much it shines, and how blurred its reflections are.
    shine: f32,
    rough: f32,
}

struct World {
    balls: Vec<Ball>,
    nodes: Vec<Node>,
}

impl World {
    /// The nearest ball on a ray, and how far away. With `any`, the first one found.
    fn nearest(&self, from: V, d: V, mut far: f32, any: bool) -> Option<(usize, f32)> {
        let inverse = V(1.0 / d.0, 1.0 / d.1, 1.0 / d.2);
        let mut found = None;
        let mut i = 0;
        while i < self.nodes.len() {
            let n = &self.nodes[i];
            let a = (n.low - from) * inverse;
            let b = (n.high - from) * inverse;
            let enter = a.0.min(b.0).max(a.1.min(b.1)).max(a.2.min(b.2)).max(0.0);
            let leave = a.0.max(b.0).min(a.1.max(b.1)).min(a.2.max(b.2)).min(far);
            if enter > leave {
                i = n.skip;
                continue;
            }
            for k in n.first..n.last {
                let ball = &self.balls[k];
                let o = from - ball.centre;
                let half = o.dot(d);
                let inside = half * half - o.dot(o) + ball.radius * ball.radius;
                if inside > 0.0 {
                    let t = -half - inside.sqrt();
                    if t > 1e-3 && t < far {
                        far = t;
                        found = Some((k, t));
                        if any {
                            return found;
                        }
                    }
                }
            }
            i += 1;
        }
        found
    }

    fn hit(&self, from: V, d: V) -> Option<Hit> {
        let ground = if d.1 < -1e-4 {
            -from.1 / d.1
        } else {
            f32::INFINITY
        };
        if let Some((k, t)) = self.nearest(from, d, ground.min(1e6), false) {
            let place = from + d * t;
            return Some(paint(&self.balls[k], place, t));
        }
        if ground > 400.0 {
            return None;
        }
        let p = from + d * ground;
        // Sand: ripples across the wind, broken up by noise, and grains.
        let height = |x: f32, z: f32| {
            let bend = noise(x * 0.45, z * 0.45) * 7.0 + noise(x * 1.7, z * 1.7) * 1.2;
            0.017 * ((x * 0.55 + z) * 9.5 + bend).sin()
                + 0.05 * noise(x * 0.8, z * 0.8)
                + 0.004 * noise(x * 40.0, z * 40.0)
        };
        let flat = 1.0 / (1.0 + ground * ground * 0.004);
        let e = 0.012;
        let h = height(p.0, p.2);
        let normal = V(
            (h - height(p.0 + e, p.2)) / e * flat,
            1.0,
            (h - height(p.0, p.2 + e)) / e * flat,
        )
        .unit();
        let grain = 0.88 + 0.24 * noise(p.0 * 90.0, p.2 * 90.0);
        let colour = mix(
            V(0.63, 0.4, 0.23),
            V(0.74, 0.5, 0.3),
            noise(p.0 * 0.6, p.2 * 0.6),
        ) * grain;
        Some(Hit {
            t: ground,
            place: p,
            normal,
            colour,
            shine: 0.0,
            rough: 1.0,
        })
    }

    /// The light that comes back along a ray.
    fn light(&self, mut from: V, mut d: V, random: &mut Random) -> V {
        let mut sum = V(0.0, 0.0, 0.0);
        let mut left = V(1.0, 1.0, 1.0);
        for bounce in 0..5 {
            let Some(hit) = self.hit(from, d) else {
                return sum + left * sky(d);
            };
            // Haze, which hides where the ground ends.
            let clear = (-hit.t * 0.012).exp();
            let level = V(d.0, 0.004, d.2).unit();
            sum = sum
                + left
                    * mix(V(0.86, 0.46, 0.33), sky(V(level.0, 0.2, level.2)), 0.35)
                    * (1.0 - clear);
            left = left * clear;

            let n = hit.normal;
            from = hit.place + n * 2e-3;
            let facing = (-d.dot(n)).max(0.0);
            let mirror = hit.shine * (0.05 + 0.95 * (1.0 - facing).powi(5));
            // The sun, from a random point of its disc.
            let sun = (SUN + random.direction() * 0.016).unit();
            let slant = n.dot(sun);
            if slant > 0.0 && self.nearest(from, sun, 1e6, true).is_none() {
                let half = (sun - d).unit();
                let power = 2.0 / (hit.rough * hit.rough).max(1e-3);
                let glint = mirror * n.dot(half).max(0.0).powf(power) * (power + 2.0) * 0.125;
                sum = sum
                    + left
                        * SUNLIGHT
                        * (hit.colour * (1.0 - mirror) + V(glint, glint, glint))
                        * slant;
            }
            if random.next() < mirror {
                d = (d + n * (2.0 * facing) + random.direction() * (hit.rough * 0.6)).unit();
                if d.dot(n) <= 0.0 {
                    return sum;
                }
            } else {
                d = (n + random.direction()).unit();
                left = left * hit.colour;
            }
            // Dim paths end early, and the rest make up for them.
            if bounce > 1 {
                let keep = left.0.max(left.1).max(left.2).min(0.95);
                if random.next() >= keep {
                    return sum;
                }
                left = left * (1.0 / keep);
            }
        }
        sum
    }
}

/// What a ball looks like at a place on it.
fn paint(ball: &Ball, place: V, t: f32) -> Hit {
    let mut normal = (place - ball.centre) * (1.0 / ball.radius);
    let (colour, shine, rough) = match ball.skin {
        Skin::Snake => {
            // Where this is on the skin: how far along, and how far round from the back's middle.
            let s = ball.distance + (place - ball.centre).dot(ball.along);
            let across = (normal - ball.along * normal.dot(ball.along)).unit();
            let back = (V(0.0, 1.0, 0.0) - ball.along * ball.along.1).unit();
            let round = across.dot(back).clamp(-1.0, 1.0).acos();
            // Diamonds down the back, dark with a pale edge, and a pale belly.
            let along = (s / 0.52).fract();
            let d = (along - 0.5).abs() * 2.0 + round / 1.25;
            let sand = V(0.42, 0.27, 0.13);
            let mut c = mix(V(0.2, 0.1, 0.05), V(0.07, 0.035, 0.02), smooth(0.1, 0.7, d));
            c = mix(c, V(0.85, 0.7, 0.45), smooth(0.72, 0.8, d));
            c = mix(c, sand, smooth(0.92, 1.0, d));
            c = mix(c, V(0.8, 0.68, 0.48), smooth(1.7, 2.3, round));
            if ball.distance > 99.0 {
                // The head: plain, with a dark band through the eye.
                let nose = smooth(0.8, 0.98, normal.dot(ball.along));
                let band = smooth(0.95, 1.1, round) - smooth(1.4, 1.55, round);
                c = mix(sand, V(0.16, 0.09, 0.05), band * (1.0 - nose));
            }
            // Scales, in rows that are offset, each a little raised.
            let row = s / 0.052;
            let odd = if (row.floor() as i32) & 1 == 0 {
                0.0
            } else {
                0.5
            };
            let cell = round * ball.radius / 0.05 + odd;
            let (u, v) = (row.fract() - 0.5, cell.fract() - 0.5);
            // They fade at the tip of the nose, where the rows would meet in a star.
            let blunt = smooth(0.98, 0.8, normal.dot(ball.along).abs());
            let edge = smooth(0.12, 0.3, u * u + v * v) * blunt;
            normal = (normal + ball.along * (u * 0.35 * blunt)).unit();
            (c * (1.0 - 0.5 * edge), 0.8, 0.34)
        }
        Skin::Rattle => (
            mix(
                V(0.16, 0.09, 0.05),
                V(0.55, 0.4, 0.22),
                smooth(-0.35, 0.25, normal.1),
            ),
            0.8,
            0.25,
        ),
        Skin::Eye => {
            // Amber, with a slit.
            let slit = smooth(
                0.1,
                0.16,
                (normal.2 - 0.75 * (1.0 - normal.1 * normal.1).max(0.0).sqrt()).abs(),
            );
            (
                mix(V(0.01, 0.01, 0.01), V(0.9, 0.42, 0.03), slit),
                1.0,
                0.05,
            )
        }
        Skin::Tongue => (V(0.35, 0.02, 0.03), 0.8, 0.3),
        Skin::Stone => {
            let n = noise(ball.centre.0 * 31.0, ball.centre.2 * 31.0);
            (mix(V(0.3, 0.2, 0.15), V(0.55, 0.4, 0.3), n), 0.1, 0.8)
        }
        Skin::Cactus => {
            let ribs = (normal.0.atan2(normal.2) * 9.0).sin();
            (V(0.1, 0.14, 0.07) * (0.7 + 0.3 * ribs), 0.1, 0.8)
        }
    };
    Hit {
        t,
        place,
        normal,
        colour,
        shine,
        rough,
    }
}

// The picture.

fn row(world: &World, y: usize, width: usize, height: usize, paths: usize) -> Vec<u8> {
    let mut random = Random(0x9E37_79B9_7F4A_7C15 ^ ((y as u64 + 1) << 20));
    let eye = V(1.35, 1.32, 6.3);
    let front = (V(0.17, 0.98, 0.0) - eye).unit();
    let right = front.cross(V(0.0, 1.0, 0.0)).unit();
    let up = right.cross(front);
    let zoom = 0.31;
    let focus = 5.65;
    let mut out = Vec::with_capacity(width * 3);
    for x in 0..width {
        let mut sum = V(0.0, 0.0, 0.0);
        for _ in 0..paths {
            let u = ((x as f32 + random.next()) * 2.0 - width as f32) / height as f32 * zoom;
            let v = (height as f32 - (y as f32 + random.next()) * 2.0) / height as f32 * zoom;
            // A lens, so that what is far away is soft.
            let (a, r) = (
                random.next() * std::f32::consts::TAU,
                random.next().sqrt() * 0.022,
            );
            let lens = right * (a.cos() * r) + up * (a.sin() * r);
            let d = ((front + right * u + up * v) * focus - lens).unit();
            let c = world.light(eye + lens, d, &mut random);
            // One very bright path would leave a white dot.
            sum = sum + V(c.0.min(8.0), c.1.min(8.0), c.2.min(8.0));
        }
        let c = sum * (0.5 / paths as f32);
        for k in [c.0, c.1, c.2] {
            // Film's curve: bright light fades to white in place of being cut off.
            let k = (k * (2.51 * k + 0.03) / (k * (2.43 * k + 0.59) + 0.14)).clamp(0.0, 1.0);
            out.push((k.powf(1.0 / 2.2) * 255.0 + 0.5) as u8);
        }
    }
    out
}

/// A PNG file with nothing compressed, which needs only two checksums.
fn png(rows: &[Vec<u8>], width: usize) -> Vec<u8> {
    fn chunk(out: &mut Vec<u8>, name: &[u8], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend_from_slice(name);
        out.extend_from_slice(data);
        let mut crc = u32::MAX;
        for b in &out[start..] {
            crc ^= *b as u32;
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        out.extend_from_slice(&(!crc).to_be_bytes());
    }
    let mut data = vec![0x78, 0x01];
    let (mut a, mut b) = (1u32, 0u32);
    for (y, row) in rows.iter().enumerate() {
        // Each row is a block of its own, after a byte that says that it isn't filtered.
        let size = (row.len() + 1) as u16;
        data.push((y + 1 == rows.len()) as u8);
        data.extend_from_slice(&size.to_le_bytes());
        data.extend_from_slice(&(!size).to_le_bytes());
        data.push(0);
        data.extend_from_slice(row);
        b = (b + a) % 65521;
        for v in row {
            a = (a + *v as u32) % 65521;
            b = (b + a) % 65521;
        }
    }
    data.extend_from_slice(&(b << 16 | a).to_be_bytes());
    let mut head = Vec::new();
    head.extend_from_slice(&(width as u32).to_be_bytes());
    head.extend_from_slice(&(rows.len() as u32).to_be_bytes());
    head.extend_from_slice(&[8, 2, 0, 0, 0]);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    chunk(&mut out, b"IHDR", &head);
    chunk(&mut out, b"IDAT", &data);
    chunk(&mut out, b"IEND", &[]);
    out
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let number = |i: usize, default: usize| match args.get(i) {
        None => Some(default),
        Some(n) => n.parse::<usize>().ok().filter(|n| *n > 0 && *n <= 20_000),
    };
    let (Some(file), Some(width), Some(paths)) = (args.first(), number(1, 640), number(2, 24))
    else {
        eprintln!("usage: main FILE.png [WIDTH PATHS]");
        std::process::exit(2);
    };
    let height = (width * 9 / 16).max(1);
    let start = std::time::Instant::now();
    let balls = scene();
    let mut nodes = Vec::new();
    tree(&balls, 0, balls.len(), &mut nodes);
    let world = World { balls, nodes };

    // Each thread takes the next row that nobody has.
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let mut rows = vec![Vec::new(); height];
    std::thread::scope(|s| {
        let work = || {
            let mut done = Vec::new();
            loop {
                let y = next.fetch_add(1, Ordering::Relaxed);
                if y >= height {
                    return done;
                }
                done.push((y, row(&world, y, width, height, paths)));
            }
        };
        let running: Vec<_> = (0..threads).map(|_| s.spawn(work)).collect();
        for thread in running {
            for (y, row) in thread.join().unwrap() {
                rows[y] = row;
            }
        }
    });
    if let Err(e) = std::fs::write(file, png(&rows, width)) {
        eprintln!("can't write {file}: {e}");
        std::process::exit(1);
    }
    println!(
        "{file}: {width}x{height}, {paths} paths a pixel, {} balls, {threads} threads, {:.1} s",
        world.balls.len(),
        start.elapsed().as_secs_f64()
    );
}
