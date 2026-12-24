//! Makes a QR code of a text and draws it in the terminal, for a phone's camera to read.
//!
//!     rattle-anything run --release examples/qr/main.rs "https://example.com/"
//!     rattle-anything run --release examples/qr/main.rs "https://example.com/" H      # L, M, Q or H: how much of
//!                                                                                     # it can get lost
//!     rattle-anything run --release examples/qr/main.rs "https://example.com/" H --hole
//!     rattle-anything run --release examples/qr/main.rs "https://example.com/" M --pgm 8 > code.pgm
//!
//! `qr.rt` is the port in ../ports/qr-rt. Rattle proved that whoever reads the code gets the text back, and that its
//! reader does too if part of the code is lost. This file isn't proved: it draws the code. `--hole` tears a hole in
//! the middle, the largest that the reader can still read. `--pgm N` writes a picture with N pixels for each dot.

mod qr;

use std::io::Write;

/// How many light dots a camera wants on every side.
const EDGE: usize = 4;

/// The dot in a column and a row, light outside of the code.
fn dark(dots: &[u8], size: usize, x: usize, y: usize) -> bool {
    if x < EDGE || y < EDGE || x >= size + EDGE || y >= size + EDGE {
        return false;
    }
    dots[(y - EDGE) * size + (x - EDGE)] == 1
}

/// Two rows in each line, black on white whatever colors the terminal has.
fn terminal(dots: &[u8], size: usize) -> Vec<u8> {
    let wide = size + 2 * EDGE;
    let mut out = String::new();
    let mut y = 0;
    while y < wide {
        out.push_str("\x1b[38;5;16;48;5;231m");
        for x in 0..wide {
            let above = dark(dots, size, x, y);
            let below = y + 1 < wide && dark(dots, size, x, y + 1);
            out.push_str(match (above, below) {
                (true, true) => "█",
                (true, false) => "▀",
                (false, true) => "▄",
                (false, false) => " ",
            });
        }
        out.push_str("\x1b[0m\n");
        y += 2;
    }
    out.into_bytes()
}

fn picture(dots: &[u8], size: usize, scale: usize) -> Vec<u8> {
    let wide = (size + 2 * EDGE) * scale;
    let mut out = format!("P5\n{} {}\n255\n", wide, wide).into_bytes();
    for y in 0..wide {
        for x in 0..wide {
            out.push(if dark(dots, size, x / scale, y / scale) { 0 } else { 255 });
        }
    }
    out
}

/// Tears a hole in the middle, dot after dot, until the reader would lose the text. Gives the number of dots.
fn tear(dots: &mut [u8], size: usize, text: &[u8]) -> usize {
    let away = |at: &usize| {
        let (x, y) = (2 * (at % size) + 1, 2 * (at / size) + 1);
        x.abs_diff(size).pow(2) + y.abs_diff(size).pow(2)
    };
    let mut order: Vec<usize> = (0..dots.len()).collect();
    order.sort_by_key(away);
    for (torn, &at) in order.iter().enumerate() {
        let before = dots[at];
        dots[at] = 0;
        if qr::mend(dots).as_deref() != Some(text) {
            dots[at] = before;
            return torn;
        }
    }
    dots.len()
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let hole = args.iter().any(|arg| arg == "--hole");
    args.retain(|arg| arg != "--hole");
    let text = match args.first() {
        Some(text) => text.as_str(),
        None => "https://github.com/spenservalerga/Rattle-Anything/",
    };
    let level = match args.get(1).map(String::as_str) {
        Some("L") => 0,
        Some("M") | None => 1,
        Some("Q") => 2,
        Some("H") => 3,
        Some(other) => {
            eprintln!("The level is L, M, Q or H, not {}", other);
            std::process::exit(1);
        }
    };
    let mut dots = match qr::qr(text.as_bytes(), level) {
        Some(dots) => dots,
        None => {
            eprintln!("The text is too long: {} bytes", text.len());
            std::process::exit(1);
        }
    };
    let mut size = 1;
    while size * size < dots.len() {
        size += 1;
    }
    if hole {
        let torn = tear(&mut dots, size, text.as_bytes());
        let read = qr::mend(&dots).unwrap_or_default();
        eprintln!("{} of {} dots are gone. The code still says: {}", torn, dots.len(), String::from_utf8_lossy(&read));
    }
    let out = if args.get(2).map(String::as_str) == Some("--pgm") {
        let scale = args.get(3).and_then(|n| n.parse().ok()).unwrap_or(8);
        picture(&dots, size, scale)
    } else {
        terminal(&dots, size)
    };
    std::io::stdout().lock().write_all(&out).unwrap();
}
