#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub code: char,
    pub qty: u32,
}

/// Takes `n` from an item, or says why it can't.
pub fn take(item: &Item, n: u32) -> Result<Item, String> {
    if n > item.qty {
        return Err(format!("only {} of {}", item.qty, item.code));
    }
    Ok(Item { code: item.code, qty: item.qty - n })
}

pub fn rotate(xs: &mut [u8], k: usize) -> usize {
    if xs.is_empty() {
        return 0;
    }
    let k = k % xs.len();
    xs.rotate_left(k);
    k
}

pub fn sum4(v: [i16; 4]) -> (i32, bool) {
    let s: i32 = v.iter().map(|x| *x as i32).sum();
    (s, s < 0)
}
