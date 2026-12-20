#[derive(Clone, Debug)]
struct Stack {
    items: Vec<i32>,
    limit: usize,
}

impl Stack {
    fn push(&mut self, x: i32) -> bool {
        if self.items.len() >= self.limit {
            return false;
        }
        self.items.push(x);
        true
    }

    pub fn top(&self) -> Option<i32> {
        self.items.last().copied()
    }

    fn new_limit(limit: usize) -> usize {
        limit.min(Self::MAX)
    }
}

impl Stack {
    const MAX: usize = 8;
}
