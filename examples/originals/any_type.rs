//! Three functions that work for more than one type: two for any type with an order or an equality,
//! and one for a list that mixes shapes.

/// The first place of `wanted` in `items`.
pub fn position<T: PartialEq>(items: &[T], wanted: &T) -> Option<usize> {
    let mut i: usize = 0;
    'scan: while i < items.len() {
        if items[i] == *wanted {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// The largest item, and the first of several that are equal.
pub fn largest<T: Ord + Clone>(items: &[T]) -> Option<T> {
    if items.is_empty() {
        return None;
    }
    let mut best: usize = 0;
    let mut i: usize = 1;
    'scan: while i < items.len() {
        if items[best] < items[i] {
            best = i;
        }
        i += 1;
    }
    Some(items[best].clone())
}

/// Something with an area.
pub trait Shape {
    fn area(&self) -> u32;
}

pub struct Square {
    side: u16,
}

pub struct Rect {
    w: u16,
    h: u8,
}

impl Shape for Square {
    fn area(&self) -> u32 {
        self.side as u32 * self.side as u32
    }
}

impl Shape for Rect {
    fn area(&self) -> u32 {
        self.w as u32 * self.h as u32
    }
}

/// How many shapes are larger than `than`.
pub fn count_larger(shapes: &[Box<dyn Shape>], than: &dyn Shape) -> usize {
    let mut n = 0;
    let mut i = 0;
    while i < shapes.len() {
        if shapes[i].area() > than.area() {
            n += 1;
        }
        i += 1;
    }
    n
}
