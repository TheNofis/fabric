//! One move of four numbers (a colour, a rectangle) along the MOTION curve.

use crate::theme::MOTION;
use iced::time::{Duration, Instant};

#[derive(Debug, Clone, Copy)]
pub(crate) struct Tween {
    from: [f32; 4],
    pub to: [f32; 4],
    start: Instant,
    /// The frame being drawn: `draw` gets no clock of its own.
    pub now: Instant,
    length: Duration,
    linear: bool,
}

impl Tween {
    pub fn still(at: [f32; 4], now: Instant) -> Self {
        Self { from: at, to: at, start: now, now, length: Duration::ZERO, linear: false }
    }

    /// Draws the frame of `now` on the way to `target`; true: more frames are needed. The first show lands at once.
    pub fn frame(slot: &mut Option<Self>, target: [f32; 4], now: Instant) -> bool {
        let tween = slot.get_or_insert_with(|| Self::still(target, now));
        tween.now = now;
        if tween.to != target {
            tween.go(target);
        }
        tween.running()
    }

    /// Eases to a new target from wherever it is drawn now.
    pub fn go(&mut self, to: [f32; 4]) {
        *self = Self { from: self.current(), to, start: self.now, length: MOTION, linear: false, ..*self };
    }

    /// A leg of a chase: legs as long as the gap between targets chain into a steady speed.
    pub fn chase(&mut self, to: [f32; 4], gap: Duration) {
        self.go(to);
        self.length = gap.clamp(Duration::from_millis(16), MOTION);
        self.linear = true;
    }

    pub fn running(&self) -> bool {
        self.now < self.start + self.length
    }

    pub fn current(&self) -> [f32; 4] {
        if !self.running() {
            return self.to;
        }
        let passed = (self.now - self.start).as_secs_f32() / self.length.as_secs_f32();
        let share = if self.linear { passed } else { ease(passed) };
        std::array::from_fn(|i| self.from[i] + (self.to[i] - self.from[i]) * share)
    }
}

/// cubic-bezier(0.32, 0.72, 0, 1)
fn ease(time: f32) -> f32 {
    let bezier = |s: f32, a: f32, b: f32| 3.0 * (1.0 - s).powi(2) * s * a + 3.0 * (1.0 - s) * s * s * b + s.powi(3);
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..12 {
        let middle = (low + high) / 2.0;
        if bezier(middle, 0.32, 0.0) < time { low = middle } else { high = middle }
    }
    bezier(low, 0.72, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retargeting_continues_from_the_drawn_place() {
        let start = Instant::now();
        let mut tween = Tween::still([0.0; 4], start);
        assert!(!tween.running());
        tween.go([100.0; 4]);
        tween.now = start + Duration::from_millis(50);
        let drawn = tween.current();
        assert!(drawn[0] > 50.0 && drawn[0] < 100.0, "decelerating: more than half in the first quarter, {drawn:?}");
        tween.go([0.0; 4]);
        assert_eq!(tween.current(), drawn);
        tween.now += MOTION;
        assert_eq!((tween.current(), tween.running()), ([0.0; 4], false));
    }

    /// A held arrow key: the thumb stays less than a row behind.
    #[test]
    fn a_chase_keeps_up() {
        let (mut tween, repeat) = (Tween::still([0.0; 4], Instant::now()), Duration::from_millis(33));
        tween.go([1.0; 4]);
        for row in 2..30 {
            tween.now += repeat;
            let behind = (row - 1) as f32 - tween.current()[0];
            assert!(behind < 1.0, "row {row}: {behind} behind");
            if tween.running() { tween.chase([row as f32; 4], repeat) } else { tween.go([row as f32; 4]) }
        }
    }
}
