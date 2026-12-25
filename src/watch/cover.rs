
/// Which blocks of the original a case went through, counted by `-C passes=sancov-module`.
mod went {
    use super::*;
    static COUNTS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    static PLACES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    static BLOCKS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    static CASE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    const NOW: std::sync::atomic::Ordering = std::sync::atomic::Ordering::SeqCst;

    #[unsafe(no_mangle)]
    extern "C" fn __sanitizer_cov_8bit_counters_init(start: usize, end: usize) {
        COUNTS.store(start, NOW);
        BLOCKS.store(end - start, NOW);
    }

    #[unsafe(no_mangle)]
    extern "C" fn __sanitizer_cov_pcs_init(start: usize, _end: usize) {
        PLACES.store(start, NOW);
    }

    /// Where each block is from here.
    #[unsafe(no_mangle)]
    extern "C" fn rattle_anything_base() {}

    fn place(i: usize) -> usize {
        let base = rattle_anything_base as extern "C" fn() as usize;
        let at = PLACES.load(NOW) + 2 * i * std::mem::size_of::<usize>();
        unsafe { *(at as *const usize) }.wrapping_sub(base)
    }

    pub fn begin() {
        if std::env::var_os("RATTLE_ANYTHING_BLOCKS").is_some() {
            for i in 0..BLOCKS.load(NOW) {
                println!("{:x}", place(i));
            }
            std::process::exit(0);
        }
        let hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |why| {
            tell();
            hook(why)
        }));
    }

    pub fn start(id: u64) {
        CASE.store(id, NOW);
        unsafe { std::ptr::write_bytes(COUNTS.load(NOW) as *mut u8, 0, BLOCKS.load(NOW)) }
    }

    pub fn tell() {
        let id = CASE.swap(0, NOW);
        if id == 0 {
            return;
        }
        // Copied before anything here runs again.
        let counts = unsafe {
            std::slice::from_raw_parts(COUNTS.load(NOW) as *const u8, BLOCKS.load(NOW)).to_vec()
        };
        let mut said = String::from("reach|");
        for (i, times) in counts.into_iter().enumerate() {
            if times > 0 {
                said.push_str(&format!("{:x}:{times:x} ", place(i)));
            }
        }
        let hex: String = said.bytes().map(|b| format!("{b:02x}")).collect();
        println!("{id}\tnote\t{hex}");
        flush();
    }
}
