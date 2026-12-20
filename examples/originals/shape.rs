#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    Empty,
    Circle(u32),
    Rect { w: u32, h: u32 },
}

pub fn area(s: &Shape) -> u64 {
    match s {
        Shape::Empty => 0,
        Shape::Circle(r) => 3 * (*r as u64) * (*r as u64),
        Shape::Rect { w, h } => (*w as u64) * (*h as u64),
    }
}

pub fn widen(s: Shape, by: u32) -> Option<Shape> {
    match s {
        Shape::Empty => None,
        Shape::Circle(r) => r.checked_add(by).map(Shape::Circle),
        Shape::Rect { w, h } => Some(Shape::Rect { w: w.checked_add(by)?, h }),
    }
}
