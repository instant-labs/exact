use super::*;

impl Plan {
    /// Whether this plan requires the arm-time expression reader.
    pub fn has_timer_delays(&self) -> bool {
        #[cfg(exact_literal_timers)]
        {
            false
        }
        #[cfg(not(exact_literal_timers))]
        {
            !self.timer_delays.is_empty()
        }
    }

    /// Computed delays are sparse and sorted by the owning timer's plan index.
    #[cfg(not(exact_literal_timers))]
    pub fn delay_for_timer(&self, timer: TimersId) -> Option<Code> {
        let index = self
            .timer_delays
            .binary_search_by_key(&timer.0, |row| row.timer.0)
            .ok()?;
        Some(self.timer_delays[index].delay)
    }

    pub(super) fn validate_timers(&self) -> Result<(), PlanError> {
        #[cfg(not(exact_literal_timers))]
        let mut delays = self.timer_delays.iter().peekable();
        for (i, t) in self.timers.iter().enumerate() {
            if t.change
                && (!t.keyed
                    || !t.once
                    || t.frame
                    || t.interval_ms != 0
                    || t.wait != 0
                    || t.max_ms != 0
                    || t.tolerance_ms != 0)
            {
                return Err(PlanError::TimerWait { timer: i as u32 });
            }
            if (t.tolerance_ms != 0 && (t.wait != 0 || t.frame))
                || t.wait > 5
                || (t.wait != 0 && t.frame)
                || (t.wait == 5 && !t.once)
                || (t.max_ms != 0 && !matches!(t.wait, 3 | 4))
            {
                return Err(PlanError::TimerWait { timer: i as u32 });
            }
            if t.frame && (t.interval_ms != 0 || t.once) {
                return Err(PlanError::FrameTimer { timer: i as u32 });
            }
            if !t.frame && !t.change && t.interval_ms == 0 {
                #[cfg(not(exact_literal_timers))]
                if let Some(row) = delays.next_if(|r| r.timer.0 as usize == i) {
                    if !t.once || !(t.gated || t.keyed) || row.delay.len == 0 {
                        return Err(PlanError::TimerDelay { timer: i as u32 });
                    }
                    continue;
                }
                return Err(PlanError::ZeroInterval { timer: i as u32 });
            }
        }
        #[cfg(not(exact_literal_timers))]
        if let Some(row) = delays.next() {
            return Err(PlanError::TimerDelay { timer: row.timer.0 });
        }
        Ok(())
    }
}
