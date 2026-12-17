//! "Prioritize smoothness": while an application of another device is shown (here or there), the system's side
//! links are held paused (`platform::LinkPriority`), so the picture does not stall. The rule is one line, in
//! `Smooth::recompute`, and it runs on every change that can alter its answer.

use super::mirror::{Mirrors, Served};
use crate::platform::LinkPriority;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};

pub struct Smooth {
    link: Arc<dyn LinkPriority>,
    mirrors: Arc<Mirrors>,
    served: Arc<Served>,
    /// The person's choice (`Preferences::smooth_mirror`).
    wanted: AtomicBool,
    /// The app is quitting: nothing is held again.
    closed: AtomicBool,
    hold: Mutex<Option<Box<dyn Send>>>,
}

impl Smooth {
    pub fn new(link: Arc<dyn LinkPriority>, mirrors: Arc<Mirrors>, served: Arc<Served>, wanted: bool) -> Arc<Self> {
        let smooth = Arc::new(Self { link, mirrors, served, wanted: AtomicBool::new(wanted), closed: AtomicBool::new(false), hold: Mutex::default() });
        smooth.recompute();
        smooth
    }

    /// Whether the side links are held now.
    #[cfg(test)]
    pub fn holding(&self) -> bool {
        self.hold.lock().map(|hold| hold.is_some()).unwrap_or(false)
    }

    /// Mirrors that this device shows or serves now, in either role.
    fn live(&self) -> usize {
        self.mirrors.len() + self.served.total()
    }

    /// The choice changed.
    pub fn set_wanted(&self, on: bool) {
        self.wanted.store(on, Ordering::SeqCst);
        self.recompute();
    }

    /// Holds while the person wants it, the one-time step is done, and a mirror is live. Call it whenever a mirror
    /// starts or ends, and when the choice changes. Releasing waits until the links are back.
    pub fn recompute(&self) {
        let Ok(mut hold) = self.hold.lock() else { return };
        let wanted = self.wanted.load(Ordering::SeqCst) && !self.closed.load(Ordering::SeqCst) && self.live() > 0 && self.link.ready();
        match (wanted, hold.is_some()) {
            (true, false) => *hold = self.link.hold().ok(),
            (false, true) => drop(hold.take()),
            _ => {}
        }
    }

    /// The app quits: the links come back and stay free.
    pub fn release(&self) {
        self.closed.store(true, Ordering::SeqCst);
        self.recompute();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{platform::fake, remote::mirror::idle_live};
    use std::sync::atomic::Ordering::SeqCst;

    struct Rig {
        link: Arc<fake::LinkPriority>,
        mirrors: Arc<Mirrors>,
        served: Arc<Served>,
    }

    fn rig() -> Rig {
        Rig { link: Arc::default(), mirrors: Arc::default(), served: Arc::default() }
    }

    impl Rig {
        fn smooth(&self, wanted: bool) -> Arc<Smooth> {
            Smooth::new(self.link.clone(), self.mirrors.clone(), self.served.clone(), wanted)
        }

        fn live(&self) -> usize {
            self.link.live.load(SeqCst)
        }
    }

    #[test]
    fn nothing_is_held_without_a_live_mirror() {
        let rig = rig();
        let smooth = rig.smooth(true);
        assert_eq!(rig.live(), 0);
        assert!(!smooth.holding());
    }

    #[test]
    fn a_served_application_holds_and_its_end_releases() {
        let rig = rig();
        let smooth = rig.smooth(true);
        let slot = Served::take(&rig.served, "peer", 4).unwrap();
        smooth.recompute();
        assert_eq!(rig.live(), 1);
        // A second mirror never takes a second hold.
        let second = Served::take(&rig.served, "peer", 4).unwrap();
        smooth.recompute();
        assert_eq!((rig.live(), rig.link.started.load(SeqCst)), (1, 1));
        drop(slot);
        smooth.recompute();
        assert_eq!(rig.live(), 1);
        drop(second);
        smooth.recompute();
        assert_eq!(rig.live(), 0);
        assert!(!smooth.holding());
    }

    #[test]
    fn a_mirror_shown_here_holds_and_its_end_releases() {
        let rig = rig();
        let smooth = rig.smooth(true);
        let live = idle_live("d", "com.apple.TextEdit");
        rig.mirrors.insert(live.clone(), 0);
        smooth.recompute();
        assert_eq!(rig.live(), 1);
        // A mirror here and one served at once still make one hold.
        let slot = Served::take(&rig.served, "peer", 4).unwrap();
        smooth.recompute();
        assert_eq!((rig.live(), rig.link.started.load(SeqCst)), (1, 1));
        assert!(rig.mirrors.remove(&live));
        smooth.recompute();
        assert_eq!(rig.live(), 1);
        drop(slot);
        smooth.recompute();
        assert_eq!(rig.live(), 0);
    }

    #[test]
    fn the_choice_decides_and_changing_it_recomputes() {
        let rig = rig();
        let smooth = rig.smooth(false);
        let _slot = Served::take(&rig.served, "peer", 4).unwrap();
        smooth.recompute();
        assert_eq!(rig.live(), 0);
        smooth.set_wanted(true);
        assert_eq!(rig.live(), 1);
        smooth.set_wanted(false);
        assert_eq!(rig.live(), 0);
    }

    #[test]
    fn a_choice_made_before_launch_holds_when_the_first_mirror_comes() {
        let rig = rig();
        let _slot = Served::take(&rig.served, "peer", 4).unwrap();
        // The app starts with a mirror already counted: the hold starts with it.
        let smooth = rig.smooth(true);
        assert_eq!(rig.live(), 1);
        drop(smooth);
    }

    #[test]
    fn nothing_is_held_while_the_one_time_step_is_missing() {
        let rig = rig();
        rig.link.ready.store(false, SeqCst);
        let smooth = rig.smooth(true);
        let _slot = Served::take(&rig.served, "peer", 4).unwrap();
        smooth.recompute();
        assert_eq!(rig.live(), 0);
        // Once it is done, the next change holds.
        rig.link.ready.store(true, SeqCst);
        smooth.recompute();
        assert_eq!(rig.live(), 1);
    }

    #[test]
    fn quitting_releases_and_nothing_holds_again() {
        let rig = rig();
        let smooth = rig.smooth(true);
        let _slot = Served::take(&rig.served, "peer", 4).unwrap();
        smooth.recompute();
        assert_eq!(rig.live(), 1);
        smooth.release();
        assert_eq!(rig.live(), 0);
        smooth.recompute();
        assert_eq!(rig.live(), 0);
    }
}
