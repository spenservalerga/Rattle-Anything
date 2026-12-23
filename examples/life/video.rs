//! Records a Game of Life that somebody draws on, and packs the recording by storing only what the
//! rules of the game don't predict.
//!
//!     rattle-anything run --release examples/life/video.rs                  # packs, unpacks, compares
//!     rattle-anything run --release examples/life/video.rs life.bin         # also writes life.bin, unpacked,
//!                                                                           # and life.bin.packed
//!     rattle-anything run --release examples/life/video.rs --ppm 4 > video.ppm
//!
//! `codec.rt` is the port in ../ports/life-video-rt, and `fast.rt` the one in ../ports/life-fast-rt. Rattle
//! proved that `unpack` gives back whatever `pack` was given. This file isn't proved: it makes the
//! recording and draws it. `--ppm N` writes a picture of every Nth board, with the drawn cells beside it,
//! and to stderr the bytes recorded so far and what they pack to.

mod codec;
mod fast;

use std::io::Write;
use std::time::Instant;

/// Cells on each side of the board, and how many boards there are.
const SIDE: usize = 512;
const BOARDS: usize = 400;
/// Words in a row and on a board.
const ACROSS: usize = SIDE / 64;
const SIZE: usize = ACROSS * SIDE;

fn set(board: &mut [u64], x: usize, y: usize) {
    board[y * ACROSS + x / 64] |= 1 << (x % 64);
}

/// Where the pen is at board `n`, in steps of a third: it draws a heart once around.
fn pen(third: usize) -> (usize, usize) {
    let t = third as f64 / (3 * BOARDS) as f64 * std::f64::consts::TAU;
    let x = 16.0 * t.sin() * t.sin() * t.sin();
    let y = 13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos();
    ((256.0 + 11.0 * x) as usize, (240.0 - 11.0 * y) as usize)
}

/// All boards one after another. The first is a straight line of cells. Each other one is what the rules
/// make of the one before, and what the pen adds.
fn record() -> Vec<u64> {
    let mut board = vec![0u64; SIZE];
    for x in 24..SIDE - 24 {
        set(&mut board, x, SIDE / 2);
    }
    let mut video = board.clone();
    for n in 1..BOARDS {
        board = fast::step_words(&board, ACROSS);
        for third in 3 * n..3 * n + 3 {
            let (x, y) = pen(third);
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1), (2, 1), (1, 2)] {
                set(&mut board, x + dx, y + dy);
            }
        }
        video.extend_from_slice(&board);
    }
    video
}

/// The board and, to its right, the cells that weren't as predicted so far, one pixel for 2 by 2 cells.
fn picture(board: &[u64], drawn: &[u64]) -> Vec<u8> {
    const GAP: usize = 16;
    let half = SIDE / 2;
    let alive = |words: &[u64], x: usize, y: usize| {
        let pair = |y: usize| words[y * ACROSS + x / 32] >> (x % 32 * 2) & 3;
        pair(2 * y).count_ones() + pair(2 * y + 1).count_ones()
    };
    let mut out = format!("P6\n{} {}\n255\n", SIDE + GAP, half).into_bytes();
    for y in 0..half {
        for x in 0..SIDE + GAP {
            let (count, bright) = if x < half {
                (alive(board, x, y), [255, 214, 102])
            } else if x < half + GAP {
                out.extend_from_slice(&[13, 14, 24]);
                continue;
            } else {
                (alive(drawn, x - half - GAP, y), [130, 170, 255])
            };
            let light = if count == 0 { 0 } else { 90 + count * 41 };
            for (dark, bright) in [18u32, 20, 34].into_iter().zip(bright) {
                out.push((dark + (bright - dark) * light.min(255) / 255) as u8);
            }
        }
    }
    out
}

fn pictures(video: &[u64], every: usize) {
    let mut out = std::io::stdout().lock();
    let mut drawn = vec![0u64; SIZE];
    for n in 0..BOARDS {
        let board = &video[n * SIZE..(n + 1) * SIZE];
        let guess = if n == 0 { vec![0u64; SIZE] } else { fast::step_words(&video[(n - 1) * SIZE..n * SIZE], ACROSS) };
        for i in 0..SIZE {
            drawn[i] |= board[i] ^ guess[i];
        }
        if n % every == 0 || n == BOARDS - 1 {
            let so_far = &video[..(n + 1) * SIZE];
            eprintln!("{} {}", so_far.len() * 8, codec::pack(so_far, ACROSS, SIZE).len());
            if out.write_all(&picture(board, &drawn)).is_err() {
                return;
            }
        }
    }
}

fn save(name: &str, bytes: &[u8]) {
    if let Err(e) = std::fs::write(name, bytes) {
        eprintln!("{name}: {e}");
        std::process::exit(1);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let video = record();
    if args.first().is_some_and(|a| a == "--ppm") {
        let every = args.get(1).and_then(|n| n.parse::<usize>().ok()).filter(|n| *n > 0 && args.len() == 2);
        let Some(every) = every else {
            eprintln!("usage: video [FILE | --ppm EVERY]");
            std::process::exit(2);
        };
        return pictures(&video, every);
    }

    let start = Instant::now();
    let packed = codec::pack(&video, ACROSS, SIZE);
    let packing = start.elapsed().as_secs_f64();
    let start = Instant::now();
    let again = codec::unpack(&packed, video.len());
    let unpacking = start.elapsed().as_secs_f64();
    let bytes = video.len() * 8;
    let speed = |seconds: f64| bytes as f64 / 1e6 / seconds;
    println!("{BOARDS} boards of {SIDE} by {SIDE} cells: {bytes} bytes");
    println!("packed: {} bytes, at {:.0} MB a second", packed.len(), speed(packing));
    println!("unpacked at {:.0} MB a second", speed(unpacking));
    // The proof says so for every video; here is one to see.
    let same = again.as_ref() == Some(&video);
    println!("the video that came back is {}", if same { "the same" } else { "DIFFERENT" });
    if let Some(name) = args.first() {
        let raw: Vec<u8> = video.iter().flat_map(|w| w.to_le_bytes()).collect();
        save(name, &raw);
        save(&format!("{name}.packed"), &packed);
    }
    if !same {
        std::process::exit(1);
    }
}
