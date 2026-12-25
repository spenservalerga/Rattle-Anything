//! Turns a picture into a file of the Quite OK Image format, or back.
//!
//!     rattle-anything run --release examples/qoi/main.rs picture.ppm picture.qoi
//!     rattle-anything run --release examples/qoi/main.rs picture.qoi picture.ppm
//!
//! `qoi.rt` is the port in ../ports/qoi-rt. Rattle proved that `decode` gives back every picture that `encode` was
//! given, and that `decode` reads any other file as the format says or refuses it. This file isn't proved: it reads
//! and writes the files, and the plain PPM pictures that most programs can open. Those have no alpha, so a .qoi
//! file's is left out.

mod qoi;

use qoi::QoiDesc;

/// The next number in a PPM file's header, and where it ends. A `#` starts a comment.
fn number(file: &[u8], mut at: usize) -> Option<(usize, usize)> {
    while at < file.len() && (file[at].is_ascii_whitespace() || file[at] == b'#') {
        if file[at] == b'#' {
            while at < file.len() && file[at] != b'\n' {
                at += 1;
            }
        } else {
            at += 1;
        }
    }
    let start = at;
    let mut n: usize = 0;
    while at < file.len() && file[at].is_ascii_digit() && at - start < 9 {
        n = n * 10 + (file[at] - b'0') as usize;
        at += 1;
    }
    if at == start { None } else { Some((n, at)) }
}

/// The sides of a PPM picture, and where its pixels start.
fn ppm(file: &[u8]) -> Option<(usize, usize, usize)> {
    if file.len() < 2 || file[0] != b'P' || file[1] != b'6' {
        return None;
    }
    let (width, at) = number(file, 2)?;
    let (height, at) = number(file, at)?;
    let (most, at) = number(file, at)?;
    if most != 255 || at + 1 + width * height * 3 != file.len() {
        return None;
    }
    Some((width, height, at + 1))
}

fn convert(file: &[u8]) -> Result<Vec<u8>, String> {
    if let Some((width, height, start)) = ppm(file) {
        let desc = QoiDesc { width: width as u32, height: height as u32, channels: 3, colorspace: 0 };
        let Some(made) = qoi::encode(&file[start..], &desc) else {
            return Err("this format has no pictures of that size".to_string());
        };
        println!("{} x {}: {} bytes of pixels in {}", width, height, file.len() - start, made.len());
        return Ok(made);
    }
    let Some(pixels) = qoi::decode(file, 3) else {
        return Err("this is no PPM picture with 8 bits a color, and no whole .qoi file".to_string());
    };
    let desc = qoi::describe(file);
    println!("{} x {}: {} bytes of pixels from {}", desc.width, desc.height, pixels.len(), file.len());
    let mut out = format!("P6\n{} {}\n255\n", desc.width, desc.height).into_bytes();
    out.extend_from_slice(&pixels);
    Ok(out)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 2 {
        eprintln!("usage: main.rs FROM TO, where one is a .ppm picture and the other a .qoi file");
        std::process::exit(2);
    }
    let done = match std::fs::read(&args[0]) {
        Ok(file) => match convert(&file) {
            Ok(out) => match std::fs::write(&args[1], out) {
                Ok(()) => Ok(()),
                Err(e) => Err(format!("{}: {e}", args[1])),
            },
            Err(why) => Err(format!("{}: {why}", args[0])),
        },
        Err(e) => Err(format!("{}: {e}", args[0])),
    };
    if let Err(why) = done {
        eprintln!("{why}");
        std::process::exit(1);
    }
}
