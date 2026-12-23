//! Conway's Game of Life in the terminal, or as pictures.
//!
//!     rattle-anything run --release examples/life/main.rs            # plays; Ctrl-C stops it
//!     rattle-anything run --release examples/life/main.rs --ppm 60 8 > life.ppm
//!
//! `--ppm GENERATIONS CELL` writes that many pictures, with cells of so many pixels.
//!
//! `life.rt` is the port in ../ports/life-rt, whose `step` Rattle proved correct. This file isn't
//! proved: it only draws the boards that `step` returns.

mod life;

use std::io::Write;

const WIDTH: usize = 64;
const HEIGHT: usize = 40;

/// Gosper's glider gun: it fires a glider every 30 generations.
const GUN: [&str; 9] = [
    "........................O...........",
    "......................O.O...........",
    "............OO......OO............OO",
    "...........O...O....OO............OO",
    "OO........O.....O...OO..............",
    "OO........O...O.OO....O.O...........",
    "..........O.....O.......O...........",
    "...........O...O....................",
    "............OO......................",
];

/// Oscillators: this one repeats every 3 generations, and the next every 15.
const PULSAR: [&str; 13] = [
    "..OOO...OOO..",
    ".............",
    "O....O.O....O",
    "O....O.O....O",
    "O....O.O....O",
    "..OOO...OOO..",
    ".............",
    "..OOO...OOO..",
    "O....O.O....O",
    "O....O.O....O",
    "O....O.O....O",
    ".............",
    "..OOO...OOO..",
];
const PENTADECATHLON: [&str; 3] = ["..O....O..", "OO.OOOO.OO", "..O....O.."];

fn place(cells: &mut Vec<bool>, pattern: &[&str], left: usize, top: usize) {
    for (y, row) in pattern.iter().enumerate() {
        for (x, c) in row.bytes().enumerate() {
            if c == b'O' {
                cells[(top + y) * WIDTH + left + x] = true;
            }
        }
    }
}

/// How bright each cell is: 255 while it lives, then fading.
fn fade(glow: &mut Vec<u8>, cells: &[bool]) {
    for i in 0..cells.len() {
        glow[i] = if cells[i] { 255 } else { (glow[i] as u32 * 7 / 10) as u8 };
    }
}

fn colour(alive: bool, glow: u8) -> [u8; 3] {
    if alive {
        return [255, 214, 102];
    }
    // From the background to a warm red, as a cell's trail.
    let g = glow as u32;
    [(18 + g * 150 / 255) as u8, (20 + g * 40 / 255) as u8, (34 + g * 50 / 255) as u8]
}

/// Two cells to a character: the upper half in its own colour, over the lower half's.
fn draw(cells: &[bool], glow: &[u8], generation: usize) -> String {
    let mut out = String::from("\x1b[H");
    for y in (0..HEIGHT).step_by(2) {
        for x in 0..WIDTH {
            let up = y * WIDTH + x;
            let down = up + WIDTH;
            let [r, g, b] = colour(cells[up], glow[up]);
            out.push_str(&format!("\x1b[38;2;{r};{g};{b}m"));
            let [r, g, b] = colour(cells[down], glow[down]);
            out.push_str(&format!("\x1b[48;2;{r};{g};{b}m▀"));
        }
        out.push_str("\x1b[0m\n");
    }
    let alive = cells.iter().filter(|c| **c).count();
    out.push_str(&format!("generation {generation:<5} alive {alive:<5}\n"));
    out
}

/// A picture in the PPM format, which many programs read. A cell is `side` pixels, its gap included.
fn picture(cells: &[bool], glow: &[u8], side: usize) -> Vec<u8> {
    let mut out = format!("P6\n{} {}\n255\n", WIDTH * side, HEIGHT * side).into_bytes();
    for py in 0..HEIGHT * side {
        for px in 0..WIDTH * side {
            let i = py / side * WIDTH + px / side;
            let gap = py % side == 0 || px % side == 0;
            let rgb = if gap { [13, 14, 24] } else { colour(cells[i], glow[i]) };
            out.extend_from_slice(&rgb);
        }
    }
    out
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let number = |i: usize| args.get(i).and_then(|n| n.parse::<usize>().ok()).filter(|n| *n > 0);
    let pictures = match (args.len(), number(1), number(2)) {
        (0, _, _) => None,
        (3, Some(generations), Some(side)) if args[0] == "--ppm" => Some((generations, side)),
        _ => {
            eprintln!("usage: main [--ppm GENERATIONS CELL]");
            std::process::exit(2);
        }
    };

    let mut cells = vec![false; WIDTH * HEIGHT];
    place(&mut cells, &GUN, 26, 2);
    place(&mut cells, &PULSAR, 5, 22);
    place(&mut cells, &PENTADECATHLON, 7, 9);
    let mut glow = vec![0u8; cells.len()];
    let mut stdout = std::io::stdout().lock();
    if pictures.is_none() {
        stdout.write_all(b"\x1b[2J").unwrap();
    }
    let mut generation = 0;
    while pictures.is_none_or(|(n, _)| generation < n) {
        fade(&mut glow, &cells);
        let frame = match pictures {
            Some((_, side)) => picture(&cells, &glow, side),
            None => draw(&cells, &glow, generation).into_bytes(),
        };
        // A closed pipe ends the program quietly.
        if stdout.write_all(&frame).and_then(|_| stdout.flush()).is_err() {
            return;
        }
        if pictures.is_none() {
            std::thread::sleep(std::time::Duration::from_millis(60));
        }
        cells = life::step(&cells, WIDTH);
        generation += 1;
    }
}
