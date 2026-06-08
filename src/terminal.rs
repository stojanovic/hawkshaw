//! Terminal lifecycle guard.
//!
//! The single guarantee this module provides: once the alternate screen / raw
//! mode is entered, it is **always** left again — on normal exit and on panic
//! unwinding alike (pseudocode §2: "a tool that leaves the terminal in raw mode
//! on crash is the fastest way to lose trust").
//!
//! The real crossterm calls live in the coverage-excluded binary (`main.rs`);
//! here everything is generic over a [`TerminalControl`] so the restore-on-drop
//! behaviour is unit-tested with a fake that records the call sequence.

use std::io;

/// Abstraction over entering/leaving raw mode + the alternate screen.
pub trait TerminalControl {
    /// Enter raw mode and the alternate screen.
    fn enter(&mut self) -> io::Result<()>;
    /// Leave the alternate screen and disable raw mode.
    fn leave(&mut self) -> io::Result<()>;
}

/// RAII guard around a [`TerminalControl`]. Constructed via [`TerminalGuard::enter`];
/// leaves on [`TerminalGuard::leave`] or, failing that, on `Drop`.
pub struct TerminalGuard<C: TerminalControl> {
    control: C,
    active: bool,
}

impl<C: TerminalControl> TerminalGuard<C> {
    /// Enter the alternate screen. If entering fails, no leave is attempted.
    pub fn enter(mut control: C) -> io::Result<Self> {
        control.enter()?;
        Ok(Self {
            control,
            active: true,
        })
    }

    /// Leave now and mark inactive so `Drop` will not leave a second time.
    /// Idempotent: calling again after a successful leave is a no-op. If the
    /// leave fails, the guard stays active so `Drop` makes a best-effort retry.
    pub fn leave(&mut self) -> io::Result<()> {
        if self.active {
            self.control.leave()?;
            self.active = false;
        }
        Ok(())
    }
}

impl<C: TerminalControl> Drop for TerminalGuard<C> {
    fn drop(&mut self) {
        if self.active {
            // Best-effort on drop: nothing useful to do with an error while
            // unwinding, and we must not panic in a Drop.
            let _ = self.control.leave();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::panic::{catch_unwind, AssertUnwindSafe};
    use std::rc::Rc;

    /// Records enter/leave calls; optionally fails one of them.
    struct FakeControl {
        log: Rc<RefCell<Vec<&'static str>>>,
        fail_enter: bool,
        fail_leave: bool,
    }

    impl FakeControl {
        fn new(log: Rc<RefCell<Vec<&'static str>>>) -> Self {
            Self {
                log,
                fail_enter: false,
                fail_leave: false,
            }
        }
    }

    impl TerminalControl for FakeControl {
        fn enter(&mut self) -> io::Result<()> {
            self.log.borrow_mut().push("enter");
            if self.fail_enter {
                return Err(io::Error::other("enter failed"));
            }
            Ok(())
        }
        fn leave(&mut self) -> io::Result<()> {
            self.log.borrow_mut().push("leave");
            if self.fail_leave {
                return Err(io::Error::other("leave failed"));
            }
            Ok(())
        }
    }

    #[test]
    fn enters_then_leaves_on_drop() {
        let log = Rc::new(RefCell::new(Vec::new()));
        {
            let _g = TerminalGuard::enter(FakeControl::new(log.clone())).unwrap();
            assert_eq!(*log.borrow(), vec!["enter"]);
        }
        assert_eq!(*log.borrow(), vec!["enter", "leave"]);
    }

    #[test]
    fn explicit_leave_is_not_repeated_on_drop() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let mut g = TerminalGuard::enter(FakeControl::new(log.clone())).unwrap();
        g.leave().unwrap();
        // Second explicit leave is a no-op.
        g.leave().unwrap();
        drop(g);
        assert_eq!(*log.borrow(), vec!["enter", "leave"]);
    }

    #[test]
    fn enter_failure_does_not_leave() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let mut ctl = FakeControl::new(log.clone());
        ctl.fail_enter = true;
        // Avoid unwrap_err (would require Debug on the guard); match instead.
        let result = TerminalGuard::enter(ctl);
        assert!(result.is_err());
        assert_eq!(result.err().unwrap().to_string(), "enter failed");
        assert_eq!(*log.borrow(), vec!["enter"]); // entered, never left
    }

    #[test]
    fn leave_error_is_surfaced_by_explicit_leave() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let mut ctl = FakeControl::new(log.clone());
        ctl.fail_leave = true;
        let mut g = TerminalGuard::enter(ctl).unwrap();
        let err = g.leave().unwrap_err();
        assert_eq!(err.to_string(), "leave failed");
    }

    #[test]
    fn leaves_during_panic_unwind() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let prev_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {})); // silence the expected panic
        let result = catch_unwind(AssertUnwindSafe(|| {
            let _g = TerminalGuard::enter(FakeControl::new(log.clone())).unwrap();
            panic!("boom");
        }));
        std::panic::set_hook(prev_hook);
        assert!(result.is_err());
        assert_eq!(*log.borrow(), vec!["enter", "leave"]);
    }
}
