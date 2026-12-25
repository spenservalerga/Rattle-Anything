//! Runs into a mistake in Rattle's compiler that its threat model lists: called through a `dyn`, `nth` skips the
//! type's own. rustc's build gives 1 for `[0, 1]`, and Rattle's gives 0.

struct Skip<'a> {
    xs: &'a [u8],
    at: usize,
}

impl<'a> Iterator for Skip<'a> {
    type Item = u8;

    fn next(&mut self) -> Option<u8> {
        let x = self.xs.get(self.at).copied();
        self.at += 1;
        x
    }

    // Counts from one.
    fn nth(&mut self, n: usize) -> Option<u8> {
        self.at += n - 1;
        self.next()
    }
}

fn get(it: &mut dyn Iterator<Item = u8>) -> Option<u8> {
    it.nth(2)
}

pub fn third(xs: &[u8]) -> u8 {
    get(&mut Skip { xs, at: 0 }).unwrap_or(0)
}
