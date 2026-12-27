//! Decides when a person has finished speaking. Counts frames of 32 ms.

const PAUSE: u32 = 28; // 0.9 seconds
const PATIENCE: u32 = 250; // 8 seconds
const LONGEST: u32 = 900; // 28.8 seconds: the model reads at most 30

#[derive(Debug, PartialEq)]
pub enum Turn {
    Listening,
    Over,
    /// Nobody spoke.
    Nothing,
}

#[derive(Default)]
pub struct Endpoint {
    frames: u32,
    quiet: u32,
    heard: bool,
}

impl Endpoint {
    pub fn heard(&self) -> bool {
        self.heard
    }

    pub fn push(&mut self, speech: bool) -> Turn {
        self.frames += 1;
        self.quiet = if speech { 0 } else { self.quiet + 1 };
        self.heard |= speech;
        match self.heard {
            true if self.quiet >= PAUSE || self.frames >= LONGEST => Turn::Over,
            false if self.frames >= PATIENCE => Turn::Nothing,
            _ => Turn::Listening,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(speech: impl Iterator<Item = bool>) -> (u32, Turn) {
        let mut endpoint = Endpoint::default();
        let mut count = 0;
        for frame in speech {
            count += 1;
            let turn = endpoint.push(frame);
            if turn != Turn::Listening {
                return (count, turn);
            }
        }
        (count, Turn::Listening)
    }

    #[test]
    fn a_pause_ends_a_request_but_a_breath_does_not() {
        let say = |count| std::iter::repeat_n(true, count);
        let hush = |count| std::iter::repeat_n(false, count);
        assert_eq!(run(say(30).chain(hush(27)).chain(say(5))), (62, Turn::Listening));
        assert_eq!(run(hush(100).chain(say(30)).chain(hush(100))), (158, Turn::Over));
        assert_eq!(run(hush(1000)), (PATIENCE, Turn::Nothing));
        assert_eq!(run(say(2000)), (LONGEST, Turn::Over));
    }
}
