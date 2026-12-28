//! Notices Escape pressed twice, which stops what JARVIS is doing.

use std::time::{Duration, Instant};

/// The longest time between the two presses.
const TWICE_WITHIN: Duration = Duration::from_millis(600);

/// Whether Escape is held down, or was pressed since the last look, in any window.
pub fn is_escape_down() -> bool {
    #[cfg(windows)]
    return crate::windows::is_escape_down();
    #[cfg(not(windows))]
    false
}

/// Turns looks at the key into double presses. Holding the key is one press.
#[derive(Default)]
pub struct EscapeTwice {
    was_down: bool,
    first: Option<Instant>,
}

impl EscapeTwice {
    /// Takes one look, and tells whether it completes a double press.
    pub fn look(&mut self, is_down: bool, now: Instant) -> bool {
        let is_press = is_down && !self.was_down;
        self.was_down = is_down;
        if !is_press {
            return false;
        }
        let is_second = self.first.is_some_and(|first| now - first <= TWICE_WITHIN);
        self.first = if is_second { None } else { Some(now) };
        is_second
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How many double presses are seen, with a look every 30 ms.
    fn count(presses: &[(u64, u64)]) -> usize {
        let start = Instant::now();
        let mut keys = EscapeTwice::default();
        (0..3_000)
            .step_by(30)
            .filter(|at| {
                let is_down = presses.iter().any(|(from, to)| (from..to).contains(&at));
                keys.look(is_down, start + Duration::from_millis(*at))
            })
            .count()
    }

    #[test]
    fn only_two_quick_presses_of_escape_count() {
        assert_eq!(count(&[(0, 90), (240, 330)]), 1);
        assert_eq!(count(&[(0, 90)]), 0, "one press closes menus elsewhere");
        assert_eq!(count(&[(0, 2_000)]), 0, "holding it is one press");
        assert_eq!(count(&[(0, 90), (1_200, 1_290)]), 0, "too far apart");
        assert_eq!(count(&[(0, 90), (240, 330), (480, 570)]), 1, "a third press starts again");
        assert_eq!(count(&[(0, 90), (1_200, 1_290), (1_500, 1_590)]), 1);
    }
}
