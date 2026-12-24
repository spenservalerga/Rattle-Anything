//! Makes a QR code of a text and draws it in the terminal, for a phone's camera to read.
//!
//!     rattle-anything run --release examples/qr/main.rs "https://example.com/"
//!     rattle-anything run --release examples/qr/main.rs "https://example.com/" H      # L, M, Q or H: how much of
//!                                                                                     # it can get lost
//!     rattle-anything run --release examples/qr/main.rs "https://example.com/" M --pgm 8 > code.pgm
//!
//! `qr.rt` is the port in ../ports/qr-rt. Rattle proved that whoever reads the code gets the text back. This file
//! isn't proved: it draws the code. `--pgm N` writes a picture with N pixels for each dot.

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

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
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
    let dots = match qr::qr(text.as_bytes(), level) {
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
    let out = if args.get(2).map(String::as_str) == Some("--pgm") {
        let scale = args.get(3).and_then(|n| n.parse().ok()).unwrap_or(8);
        picture(&dots, size, scale)
    } else {
        terminal(&dots, size)
    };
    std::io::stdout().lock().write_all(&out).unwrap();
}
