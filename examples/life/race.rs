//! A race on a board of 16 million cells: the Game of Life written simply, and written for speed.
//!
//!     rattle-anything run --release examples/life/race.rs            # 8 seconds, in the terminal
//!     rattle-anything run --release examples/life/race.rs 20         # 20 seconds
//!     rattle-anything run --release examples/life/race.rs --ppm 6 > race.ppm
//!
//! Both start with one straight line of cells. `life.rt` works out one cell at a time, and `fast.rt`
//! 256 at a time. They are the ports in ../ports/life-rt and ../ports/life-fast-rt, whose `step` and
//! `step_words` Rattle proved to give the same boards. This file isn't proved: it runs and draws them,
//! each on a thread of its own. `--ppm` writes 20 pictures a second, and each one's numbers to stderr.

mod fast;
mod life;

use std::io::Write;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Cells on each side of the board.
const SIDE: usize = 4096;
/// The board is drawn as this many squares each way, each of 16 by 16 cells.
const SQUARES: usize = 256;
const TICK: Duration = Duration::from_millis(50);

/// What one side of the race has done so far.
struct Progress {
    generation: usize,
    /// Time spent on generations, without what it takes to show them.
    spent: Duration,
    /// How many cells live in each square.
    alive: Vec<u16>,
}

impl Progress {
    fn speed(&self) -> f64 {
        if self.generation == 0 { 0.0 } else { self.generation as f64 / self.spent.as_secs_f64() }
    }
}

fn count(alive: impl Fn(usize, usize) -> u32) -> Vec<u16> {
    // `alive(w, y)` counts the living among the 16 cells from `16 * w` on in row `y`.
    let mut out = vec![0u16; SQUARES * SQUARES];
    for y in 0..SIDE {
        for w in 0..SQUARES {
            out[y / 16 * SQUARES + w] += alive(w, y) as u16;
        }
    }
    out
}

fn count_cells(cells: &[bool]) -> Vec<u16> {
    count(|w, y| {
        let from = y * SIDE + w * 16;
        cells[from..from + 16].iter().map(|c| *c as u32).sum()
    })
}

fn count_words(words: &[u64]) -> Vec<u16> {
    count(|w, y| (words[y * (SIDE / 64) + w / 4] >> (w % 4 * 16) & 0xffff).count_ones())
}

/// Runs generations until `stop`, and shows the newest one about 20 times a second.
fn run<B>(
    mut board: B,
    step: impl Fn(&B) -> B,
    squares: impl Fn(&B) -> Vec<u16>,
    shown: &Mutex<Progress>,
    stop: &AtomicBool,
) -> (B, usize) {
    let mut generation = 0;
    let mut spent = Duration::ZERO;
    let mut last = Instant::now();
    while !stop.load(Ordering::Relaxed) {
        let start = Instant::now();
        board = step(&board);
        spent += start.elapsed();
        generation += 1;
        if last.elapsed() >= TICK {
            last = Instant::now();
            let alive = squares(&board);
            *shown.lock().unwrap() = Progress { generation, spent, alive };
        }
    }
    (board, generation)
}

/// From the background to a warm yellow.
fn colour(alive: u32, of: u32) -> [u8; 3] {
    if alive == 0 {
        return [18, 20, 34];
    }
    // A few cells in a square have to show too.
    let light = (90 + alive * 700 / of).min(255);
    let mix = |dark: u32, bright: u32| (dark + (bright - dark) * light / 255) as u8;
    [mix(18, 255), mix(20, 214), mix(34, 102)]
}

/// Both boards side by side, two squares to a character.
fn draw(sides: [&Progress; 2]) -> String {
    const ACROSS: usize = 38;
    let square = |alive: &[u16], x: usize, y: usize| {
        let mut sum = 0;
        for sy in y * SQUARES / ACROSS..(y + 1) * SQUARES / ACROSS {
            for sx in x * SQUARES / ACROSS..(x + 1) * SQUARES / ACROSS {
                sum += alive[sy * SQUARES + sx] as u32;
            }
        }
        colour(sum, 1600)
    };
    let mut out = String::from("\x1b[H");
    out.push_str(&format!("{:<40}{:<38}\n", "one cell at a time", "256 cells at a time"));
    for y in (0..ACROSS).step_by(2) {
        for side in sides {
            for x in 0..ACROSS {
                let [r, g, b] = square(&side.alive, x, y);
                out.push_str(&format!("\x1b[38;2;{r};{g};{b}m"));
                let [r, g, b] = square(&side.alive, x, y + 1);
                out.push_str(&format!("\x1b[48;2;{r};{g};{b}m▀"));
            }
            out.push_str("\x1b[0m  ");
        }
        out.push('\n');
    }
    for side in sides {
        out.push_str(&format!("generation {:<8}{:>8.1} a second  ", side.generation, side.speed()));
    }
    out.push('\n');
    out
}

/// Both boards side by side as a picture in the PPM format.
fn picture(sides: [&Progress; 2]) -> Vec<u8> {
    const GAP: usize = 16;
    let mut out = format!("P6\n{} {}\n255\n", 2 * SQUARES + GAP, SQUARES).into_bytes();
    for y in 0..SQUARES {
        for x in 0..2 * SQUARES + GAP {
            let rgb = if x < SQUARES {
                colour(sides[0].alive[y * SQUARES + x] as u32, 256)
            } else if x < SQUARES + GAP {
                [13, 14, 24]
            } else {
                colour(sides[1].alive[y * SQUARES + x - SQUARES - GAP] as u32, 256)
            };
            out.extend_from_slice(&rgb);
        }
    }
    out
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let pictures = args.first().is_some_and(|a| a == "--ppm");
    let rest = if pictures { &args[1..] } else { &args[..] };
    let seconds = match rest {
        [] => Some(8),
        [n] => n.parse::<u32>().ok().filter(|n| *n > 0),
        _ => None,
    };
    let Some(seconds) = seconds else {
        eprintln!("usage: race [--ppm] [SECONDS]");
        std::process::exit(2);
    };

    let mut cells = vec![false; SIDE * SIDE];
    let mut words = vec![0u64; SIDE * SIDE / 64];
    for x in 48..SIDE - 48 {
        let i = SIDE / 2 * SIDE + x;
        cells[i] = true;
        words[i / 64] |= 1 << (i % 64);
    }
    let first = words.clone();
    let begin = |alive| Mutex::new(Progress { generation: 0, spent: Duration::ZERO, alive });
    let shown = [begin(count_cells(&cells)), begin(count_words(&words))];
    let stop = AtomicBool::new(false);
    let mut stdout = std::io::stdout().lock();
    if !pictures {
        let _ = stdout.write_all(b"\x1b[2J");
    }

    let ((cells, simple), (_, fast)) = std::thread::scope(|threads| {
        let one = threads.spawn(|| run(cells, |b| life::step(b, SIDE), |b| count_cells(b), &shown[0], &stop));
        let other = threads.spawn(|| run(words, |b| fast::step_words(b, SIDE / 64), |b| count_words(b), &shown[1], &stop));
        let start = Instant::now();
        for tick in 1..=seconds * 20 {
            {
                let (a, b) = (shown[0].lock().unwrap(), shown[1].lock().unwrap());
                let frame = if pictures { picture([&a, &b]) } else { draw([&a, &b]).into_bytes() };
                if pictures {
                    eprintln!("{} {:.1} {} {:.1}", a.generation, a.speed(), b.generation, b.speed());
                }
                // A closed pipe ends the race.
                if stdout.write_all(&frame).and_then(|_| stdout.flush()).is_err() {
                    break;
                }
            }
            std::thread::sleep((TICK * tick).saturating_sub(start.elapsed()));
        }
        stop.store(true, Ordering::Relaxed);
        (one.join().unwrap(), other.join().unwrap())
    });

    // The proof says so for every board; here is one to see.
    let mut words = first;
    for _ in 0..simple {
        words = fast::step_words(&words, SIDE / 64);
    }
    let same = (0..cells.len()).all(|i| cells[i] == (words[i / 64] >> (i % 64) & 1 == 1));
    eprintln!("{simple} generations against {fast}. After {simple}, the boards are {}.", if same { "the same" } else { "DIFFERENT" });
    if !same {
        std::process::exit(1);
    }
}
