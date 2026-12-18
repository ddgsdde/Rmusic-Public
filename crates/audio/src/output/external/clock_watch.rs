use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct ProgrammeWatch {
    played: u64,
    waiting_since: Option<Instant>,
    last_restart: Option<(Instant, u64)>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum ProgrammeStall {
    Restart,
    Failed,
}

impl ProgrammeWatch {
    pub fn observe(&mut self, now: Instant, ready: bool, played: u64) -> Option<ProgrammeStall> {
        let advanced = played != self.played;
        self.played = played;
        if !ready || advanced {
            self.waiting_since = None;
            return None;
        }
        let since = self.waiting_since.get_or_insert(now);
        if now.saturating_duration_since(*since) < Duration::from_millis(750) {
            return None;
        }
        if self.last_restart.is_some_and(|(last, cursor)| {
            cursor == played || now.saturating_duration_since(last) < Duration::from_secs(5)
        }) {
            return Some(ProgrammeStall::Failed);
        }
        self.last_restart = Some((now, played));
        self.waiting_since = None;
        Some(ProgrammeStall::Restart)
    }
}

#[derive(Default)]
pub(super) struct ClockWatch {
    stale_since: Option<Instant>,
}

impl ClockWatch {
    pub fn stalled(&mut self, now: Instant, clock_age: Option<Duration>) -> bool {
        if clock_age.is_some_and(|age| age <= Duration::from_millis(500)) {
            self.stale_since = None;
            return false;
        }
        // A delayed output worker can read the previous callback just before HAL resumes.
        // Require a full observation window without a fresh callback before teardown.
        let since = self.stale_since.get_or_insert(now);
        now.saturating_duration_since(*since) >= Duration::from_secs(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delayed_worker_can_observe_the_next_callback_before_stopping_output() {
        let now = Instant::now();
        let mut watch = ClockWatch::default();
        assert!(!watch.stalled(now, Some(Duration::from_secs(1))));
        assert!(!watch.stalled(now + Duration::from_millis(10), Some(Duration::from_millis(2))));
        assert!(!watch.stalled(now + Duration::from_secs(3), Some(Duration::from_secs(1))));
    }

    #[test]
    fn absent_callbacks_have_a_bounded_deadline_and_a_fresh_callback_resets_it() {
        let now = Instant::now();
        let mut watch = ClockWatch::default();
        assert!(!watch.stalled(now, None));
        assert!(!watch.stalled(now + Duration::from_millis(999), None));
        assert!(watch.stalled(now + Duration::from_secs(1), None));
        assert!(!watch.stalled(now + Duration::from_secs(2), Some(Duration::ZERO)));
        assert!(!watch.stalled(now + Duration::from_secs(3), None));
    }

    #[test]
    fn queued_programme_must_advance_even_when_the_callback_clock_is_fresh() {
        let mut watch = ProgrammeWatch::default();
        let now = Instant::now();
        let moment = |ms| now + Duration::from_millis(ms);
        assert_eq!(watch.observe(moment(0), false, 0), None);
        assert_eq!(watch.observe(moment(1000), true, 0), None);
        assert_eq!(watch.observe(moment(1749), true, 0), None);
        assert_eq!(watch.observe(moment(1750), true, 0), Some(ProgrammeStall::Restart));
        assert_eq!(watch.observe(moment(1800), true, 0), None);
        assert_eq!(watch.observe(moment(2550), true, 0), Some(ProgrammeStall::Failed));
        assert_eq!(watch.observe(moment(2600), true, 512), None);
        assert_eq!(watch.observe(moment(5000), false, 512), None);
        assert_eq!(watch.observe(moment(5900), true, 512), None);
        assert_eq!(watch.observe(moment(6650), true, 512), Some(ProgrammeStall::Failed));
        assert_eq!(watch.observe(moment(6750), true, 512), Some(ProgrammeStall::Restart));
        assert_eq!(watch.observe(moment(12000), true, 512), None);
        assert_eq!(watch.observe(moment(12750), true, 512), Some(ProgrammeStall::Failed));
    }
}
