//! Locks that keep working after a panic (launch review M9). With `lock().unwrap()`, one panic while a lock is held
//! "poisons" it, and every later `unwrap()` panics too: commands fail, the ticker dies and downloads stop until a
//! restart. The data behind WinDM's locks stays usable after such a panic (a task list, settings, caches), so take it
//! anyway.

use std::sync::{Mutex, MutexGuard};

pub trait Lock<T: ?Sized> {
    fn locked(&self) -> MutexGuard<'_, T>;
}

impl<T: ?Sized> Lock<T> for Mutex<T> {
    fn locked(&self) -> MutexGuard<'_, T> {
        self.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::Lock;
    use std::sync::{Arc, Mutex};

    #[test]
    fn a_panic_inside_the_lock_doesnt_break_it() {
        let m = Arc::new(Mutex::new(1));
        let m2 = m.clone();
        let _ = std::thread::spawn(move || {
            let _g = m2.locked();
            panic!("boom");
        })
        .join();
        assert!(m.is_poisoned());
        *m.locked() += 1;
        assert_eq!(*m.locked(), 2);
    }
}
