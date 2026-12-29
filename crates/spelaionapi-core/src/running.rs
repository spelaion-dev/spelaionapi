//! Whether other copies of the app run with the same personal folder. An update replaces the
//! program of all of them, and on Windows its installer closes them without asking: it is
//! installed only when there is one.

use std::fs::{File, TryLockError};
use std::io;
use std::path::Path;

/// In the personal folder. Every copy that runs has it locked, shared with the others.
const LOCK: &str = "api/running.lock";

/// This copy, which counts for the others until this goes, or the program ends however it ends.
pub struct Running {
    lock: File,
}

impl Running {
    /// One that starts while another is `Alone` does not count.
    pub fn new(personal: &Path) -> io::Result<Self> {
        let file = personal.join(LOCK);
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(file)?;
        let _ = lock.try_lock_shared();
        Ok(Self { lock })
    }

    /// `None` when another copy runs. A disk that has no locks cannot tell, and is not a reason
    /// to have no update ever.
    pub fn alone(&self) -> Option<Alone<'_>> {
        // A lock that is shared is not made exclusive: it is let go and taken again.
        let _ = self.lock.unlock();
        let another = matches!(self.lock.try_lock(), Err(TryLockError::WouldBlock));
        // Going, it shares the lock again.
        let this = Alone { lock: &self.lock };
        (!another).then_some(this)
    }
}

/// No other copy runs, nor counts if it starts, until this goes.
pub struct Alone<'a> {
    lock: &'a File,
}

impl Drop for Alone<'_> {
    fn drop(&mut self) {
        let _ = self.lock.unlock();
        let _ = self.lock.try_lock_shared();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_is_alone_only_while_no_other_runs() {
        let personal = tempfile::tempdir().unwrap();
        let one = Running::new(personal.path()).unwrap();
        assert!(one.alone().is_some());

        let other = Running::new(personal.path()).unwrap();
        // Asking changes nothing for either, however many times.
        for _ in 0..2 {
            assert!(one.alone().is_none());
            assert!(other.alone().is_none());
        }
        drop(other);
        assert!(one.alone().is_some());
    }

    #[test]
    fn a_copy_that_was_alone_counts_again() {
        let personal = tempfile::tempdir().unwrap();
        let one = Running::new(personal.path()).unwrap();
        drop(one.alone());
        let other = Running::new(personal.path()).unwrap();
        assert!(other.alone().is_none());
    }

    #[test]
    fn the_copies_of_another_folder_do_not_count() {
        let (here, there) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let one = Running::new(here.path()).unwrap();
        let _other = Running::new(there.path()).unwrap();
        assert!(one.alone().is_some());
    }
}
