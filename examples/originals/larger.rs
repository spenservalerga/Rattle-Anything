/// The larger of two bytes.
pub fn larger(x: u8, y: u8) -> u8 {
    if x < y { y } else { x }
}

/// Sum of a slice, which panics on overflow in a debug build.
pub fn total(xs: &[u32]) -> u32 {
    let mut sum = 0;
    for &x in xs {
        sum += x;
    }
    sum
}
