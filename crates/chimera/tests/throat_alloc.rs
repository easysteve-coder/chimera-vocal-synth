//! A throat dial is turned on the audio thread: once warm, `Engine::set_throat` and rendering
//! through the pharynx's glide must not allocate (nor asking whether a rebuild is wanted).
use chimera::anatomy::human::BodyMix;
use chimera::engine::Engine;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct Counting;

thread_local! {
    static ALLOCS: Cell<usize> = const { Cell::new(0) };
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        ALLOCS.with(|n| n.set(n.get() + 1));
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        ALLOCS.with(|c| c.set(c.get() + 1));
        unsafe { System.realloc(p, l, n) }
    }
}

#[global_allocator]
static A: Counting = Counting;

fn allocs() -> usize {
    ALLOCS.with(|n| n.get())
}

#[test]
fn turning_the_throat_allocates_nothing() {
    for body in [BodyMix::MALE, BodyMix::new(0.4, 0.3)] {
        let mut e = Engine::new(48000.0);
        e.set_body(body);
        e.set_gate(1.0);
        let mut block = [0.0f32; 128];
        for _ in 0..200 {
            e.render(&mut block);
        }
        let before = allocs();
        let mut wanted = 0;
        for i in 0..1500 {
            // a dial swept up and down the whole range, a step per block
            let u = (i % 300) as f64 / 300.0;
            let t = BodyMix::THROAT_RANGE.0 + (BodyMix::THROAT_RANGE.1 - BodyMix::THROAT_RANGE.0) * if u < 0.5 { 2.0 * u } else { 2.0 - 2.0 * u };
            e.set_throat(t);
            wanted += e.wants_rebuild() as usize;
            e.render(&mut block);
        }
        assert_eq!(allocs() - before, 0, "{body:?}: turning the throat allocated");
        assert!(block.iter().all(|x| x.is_finite()));
        assert!(wanted > 0);
    }
}
