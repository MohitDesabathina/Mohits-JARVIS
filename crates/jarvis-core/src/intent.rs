//! Turns a request into a typed intent without an AI.
//!
//! Patterns match the whole request, never a word inside it, so a question that
//! mentions "volume" is still a question. What nothing matches is a question.

use jiff::{ToSpan, Zoned, civil::Time};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Route {
    Automatic,
    Claude,
    ChatGpt,
    /// Nothing leaves the computer.
    Local,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Volume {
    Set(u8),
    Up,
    Down,
    Mute,
    Unmute,
}

/// Something that changes the computer. Only the engine may run one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", tag = "kind", content = "target")]
pub enum Action {
    Open(String),
    Close(String),
    Volume(Volume),
}

impl Action {
    /// Closing can lose unsaved work, so it waits for a yes.
    pub fn needs_approval(&self) -> bool {
        match self {
            Self::Close(_) => true,
            Self::Open(_) | Self::Volume(_) => false,
        }
    }

    pub fn describe(&self) -> String {
        match self {
            Self::Open(name) => format!("Open {name}"),
            Self::Close(name) => format!("Close every {name} window"),
            Self::Volume(Volume::Set(level)) => format!("Set the volume to {level}%"),
            Self::Volume(Volume::Up) => "Turn the volume up".into(),
            Self::Volume(Volume::Down) => "Turn the volume down".into(),
            Self::Volume(Volume::Mute) => "Mute the sound".into(),
            Self::Volume(Volume::Unmute) => "Unmute the sound".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Intent {
    Stop,
    Act(Action),
    Say(String),
    Remember(String),
    Recall(String),
    Remind { text: String, at: Zoned },
    Prefer(Route),
    Status,
    Research { question: String, route: Option<Route> },
    Ask { question: String, route: Option<Route> },
}

/// The text after the first matching prefix, ignoring ASCII case.
fn strip<'a>(text: &'a str, prefixes: &[&str]) -> Option<&'a str> {
    prefixes.iter().find_map(|prefix| {
        let (head, rest) = text.split_at_checked(prefix.len())?;
        (head.eq_ignore_ascii_case(prefix) && !rest.trim().is_empty()).then(|| rest.trim())
    })
}

fn without_name(text: &str) -> &str {
    let mut text = text.trim();
    for word in ["hey", "ok", "okay", "jarvis", "please"] {
        if let Some((head, rest)) = text.split_at_checked(word.len())
            && head.eq_ignore_ascii_case(word)
            && rest.starts_with([' ', ','])
        {
            text = rest.trim_start_matches([' ', ',']);
        }
    }
    text
}

fn provider(name: &str) -> Option<Route> {
    match name.to_ascii_lowercase().as_str() {
        "claude" | "claude code" => Some(Route::Claude),
        "chatgpt" | "codex" | "basic chatgpt" | "gpt" => Some(Route::ChatGpt),
        "local" | "local only" | "local ai" | "local ai only" => Some(Route::Local),
        "automatic" | "any provider" | "either" => Some(Route::Automatic),
        _ => None,
    }
}

/// "use claude to explain X", "ask chatgpt X", "use claude".
fn provider_request(text: &str) -> Option<Intent> {
    let rest = strip(text, &["use ", "ask "])?;
    if let Some(route) = provider(rest.trim_end_matches(['.', '!', '?', ' '])) {
        return Some(Intent::Prefer(route));
    }
    // Longest first, so "claude code" is not read as "claude".
    for (index, _) in rest.rmatch_indices([' ', ':', ',']) {
        if let Some(route) = provider(&rest[..index]) {
            // "use local variables" is not about a provider.
            let names_one = matches!(route, Route::Claude | Route::ChatGpt);
            if !names_one && strip(&rest[index..], &[" to ", " for ", ":", ","]).is_none() {
                continue;
            }
            let question = rest[index..].trim_start_matches([' ', ':', ',']);
            let question = strip(question, &["to ", "for "]).unwrap_or(question);
            return match question.trim_end_matches(['.', '!']).to_ascii_lowercase().as_str() {
                "" => None,
                "this" | "this question" => Some(Intent::Prefer(route)),
                _ => Some(match research(question) {
                    Some(question) => Intent::Research { question, route: Some(route) },
                    None => Intent::Ask { question: question.into(), route: Some(route) },
                }),
            };
        }
    }
    None
}

fn research(text: &str) -> Option<String> {
    let prefixes =
        ["research ", "search the web for ", "search online for ", "search for ", "look up "];
    // "Google Chrome is slow" is not a search.
    let google = || {
        strip(text, &["google "]).filter(|rest| {
            !rest.split(' ').next().is_some_and(|word| word.eq_ignore_ascii_case("chrome"))
        })
    };
    strip(text, &prefixes).or_else(google).map(Into::into)
}

fn volume(text: &str) -> Option<Volume> {
    match text {
        "mute" | "mute the volume" | "mute the sound" => return Some(Volume::Mute),
        "unmute" | "unmute the volume" | "unmute the sound" => return Some(Volume::Unmute),
        "volume up" | "turn up the volume" | "turn the volume up" | "louder" => {
            return Some(Volume::Up);
        }
        "volume down" | "turn down the volume" | "turn the volume down" | "quieter" => {
            return Some(Volume::Down);
        }
        _ => {}
    }
    let level = strip(text, &["set the volume to ", "set volume to ", "volume to ", "volume "])?;
    let level = level.trim_end_matches("percent").trim_end_matches('%').trim();
    level.parse().ok().filter(|level| *level <= 100).map(Volume::Set)
}

/// A time that can mean only one thing: "6 pm" or "18:00", but not "6".
fn clock_time(text: &str) -> Option<Time> {
    let text = text.trim().to_ascii_lowercase().replace('.', "");
    let (digits, half) = if let Some(digits) = text.strip_suffix("am") {
        (digits.trim(), Some(0))
    } else if let Some(digits) = text.strip_suffix("pm") {
        (digits.trim(), Some(12))
    } else {
        (text.as_str(), None)
    };
    let (hour, minute) = digits.split_once(':').unwrap_or((digits, "0"));
    let (hour, minute): (i8, i8) = (hour.parse().ok()?, minute.parse().ok()?);
    let hour = match half {
        Some(offset) if (1..=12).contains(&hour) => hour % 12 + offset,
        Some(_) => return None,
        None if (1..=12).contains(&hour) => return None,
        None => hour,
    };
    Time::new(hour, minute, 0, 0).ok()
}

fn delay(text: &str) -> Option<i64> {
    let (count, unit) = text.trim().split_once(' ')?;
    let count = match count {
        "a" | "an" | "one" => 1,
        _ => count.parse::<i64>().ok().filter(|n| (1..=10_000).contains(n))?,
    };
    match unit.trim_end_matches('s') {
        "minute" | "min" => Some(count),
        "hour" | "hr" => Some(count * 60),
        "day" => Some(count * 60 * 24),
        _ => None,
    }
}

/// Words that name a day or a repeat, which a bare "at 5 pm" would lose.
const DAYS: &str = " monday tuesday wednesday thursday friday saturday sunday mon tue tues wed \
    weds thu thur thurs fri sat sun day daily everyday week weekly weekday weekend fortnight \
    fortnightly month monthly quarterly year yearly annually every each hourly nightly tomorrow \
    tmr tmrw january february march april may june july august september october november december \
    jan feb mar apr jun jul aug sep sept oct nov dec christmas easter ";

const ORDINALS: &str = " first second third fourth fifth sixth seventh eighth ninth tenth eleventh \
    twelfth thirteenth fourteenth fifteenth sixteenth seventeenth eighteenth nineteenth twentieth \
    thirtieth last ";

/// Whether the text names a day, as in "on Friday", "on the 5th" or "every day".
/// "Friday's cake" does not.
fn names_a_day(text: &str) -> bool {
    let text = text.to_ascii_lowercase().replace('\u{2019}', "'");
    let listed = |list: &str, word: &str| !word.is_empty() && list.contains(&format!(" {word} "));
    let words: Vec<_> = text
        .split([' ', ','])
        .map(|word| word.trim_matches(|c: char| !c.is_alphanumeric()))
        .filter(|word| !word.is_empty() && !word.contains('\''))
        .collect();
    let on_the_nth = words.windows(3).any(|three| {
        three[..2] == ["on", "the"] && three[2].split('-').any(|word| listed(ORDINALS, word))
    });
    on_the_nth
        || words.iter().any(|word| {
            let digits = word.trim_end_matches(|c: char| c.is_ascii_alphabetic());
            let is_nth = digits.parse::<u32>().is_ok()
                && ["st", "nd", "rd", "th"].contains(&&word[digits.len()..]);
            let is_date = word.chars().all(|c| c.is_ascii_digit() || "/-.".contains(c))
                && (word.contains(['/', '-']) || word.matches('.').count() == 2);
            is_nth
                || is_date
                || word.split('-').any(|part| {
                    listed(DAYS, part) || part.strip_suffix('s').is_some_and(|p| listed(DAYS, p))
                })
        })
}

/// `what` is the rest of the reminder. If it names a day there is no answer, because
/// a reminder on the wrong day is worse than a question.
fn moment(when: &str, what: &str, now: &Zoned) -> Option<Zoned> {
    if names_a_day(what) {
        return None;
    }
    if let Some(minutes) = strip(when, &["in "]).and_then(delay) {
        return now.checked_add(minutes.minutes()).ok();
    }
    let (when, last) = match when.strip_suffix(" tomorrow") {
        Some(when) => (when, true),
        None => (when, false),
    };
    let (when, today) = match when.strip_suffix(" today").or(when.strip_suffix(" tonight")) {
        Some(when) => (when, true),
        None => (when, false),
    };
    let (tomorrow, time) = match strip(when, &["tomorrow at ", "tomorrow "]) {
        Some(time) => (true, time),
        None => (last, strip(when, &["at "])?),
    };
    let at = now.with().time(clock_time(time)?).build().ok()?;
    if tomorrow {
        return at.checked_add(1.day()).ok();
    }
    if at > *now {
        return Some(at);
    }
    let what = what.to_ascii_lowercase();
    let must_be_today =
        today || ["today", "tonight", "this "].iter().any(|word| what.contains(word));
    if must_be_today { None } else { at.checked_add(1.day()).ok() }
}

/// "remind me to X in 5 minutes", "remind me at 6pm to X".
fn reminder(text: &str, now: &Zoned) -> Option<Intent> {
    let rest = strip(text, &["remind me "])?;
    if strip(
        rest,
        &["what ", "what's ", "how ", "why ", "who ", "who's ", "whose ", "where ", "which "],
    )
    .is_some()
    {
        return None; // "remind me how tides work" asks for an answer.
    }
    Some(parse_reminder(rest, now).unwrap_or_else(|| {
        Intent::Say(
            "When should I remind you? Include a time, such as \"in 20 minutes\", \"at 6 pm\" or \
             \"tomorrow at 9 am\". I can't set other days or repeats yet."
                .into(),
        )
    }))
}

fn parse_reminder(rest: &str, now: &Zoned) -> Option<Intent> {
    let build = |what: &str, when: &str| {
        let text = strip(what, &["to ", "that "]).unwrap_or(what.trim());
        let at = moment(&when.trim().to_ascii_lowercase(), what, now)?;
        (!text.is_empty()).then(|| Intent::Remind { text: text.into(), at })
    };
    if let Some(split) = rest.find(" to ")
        && let Some(intent) = build(&rest[split + 1..], &rest[..split])
    {
        return Some(intent);
    }
    [" tomorrow ", " in ", " at "]
        .iter()
        .filter_map(|word| rest.rfind(word))
        .find_map(|split| build(&rest[..split], &rest[split + 1..]))
}

fn fixed_reply(text: &str, now: &Zoned) -> Option<Intent> {
    let reply = match text {
        "stop" | "cancel" | "stop everything" | "stop now" | "emergency stop" => {
            return Some(Intent::Stop);
        }
        "status" | "system status" | "how are you running" => return Some(Intent::Status),
        "what do you remember" | "what do you remember about me" => {
            return Some(Intent::Recall(String::new()));
        }
        "what time is it" | "what's the time" | "what is the time" | "time" => {
            now.strftime("It's %-I:%M %p.").to_string()
        }
        "what's the date"
        | "what is the date"
        | "what day is it"
        | "what's today's date"
        | "what is today's date" => now.strftime("It's %A, %B %-d, %Y.").to_string(),
        "don't spend any additional money" | "don't spend any money" => {
            "I won't use a paid API key, only your Claude and ChatGPT subscriptions. If you turned \
             on paid extra usage in either account, turn it off there too, because I can't see it."
                .into()
        }
        "use the provider with more remaining allowance"
        | "use whichever subscription has more allowance" => {
            "I don't know which has more left. Neither tool tells me its remaining allowance, and \
             the two can't be compared directly. On automatic, I try Claude first and switch when \
             it says you've reached a limit."
                .into()
        }
        _ => return None,
    };
    Some(Intent::Say(reply))
}

pub fn parse(text: &str, now: &Zoned) -> Intent {
    let full = without_name(text);
    let short = full.trim_end_matches(['.', '!', '?', ' ']);
    let lower = short.to_ascii_lowercase().replace('\u{2019}', "'");
    if let Some(intent) = fixed_reply(&lower, now) {
        return intent;
    }
    if let Some(change) = volume(&lower) {
        return Intent::Act(Action::Volume(change));
    }
    let sum = strip(short, &["what is ", "what's ", "calculate ", "compute "]).unwrap_or(short);
    let is_phrase = matches!(sum.trim(), "9/11" | "24/7" | "50/50");
    if !is_phrase && let Some(answer) = crate::arithmetic::answer(sum) {
        return Intent::Say(answer);
    }
    let is_question = full.trim_end().ends_with('?');
    if !is_question && let Some(fact) = strip(short, &["remember that ", "remember "]) {
        return Intent::Remember(fact.into());
    }
    if let Some(topic) = strip(short, &["what do you remember about "]) {
        return Intent::Recall(topic.into());
    }
    if let Some(intent) = reminder(short, now).or_else(|| provider_request(full)) {
        return intent;
    }
    if let Some(question) = research(short) {
        return Intent::Research { question, route: None };
    }
    if is_question || strip(short, &["open source "]).is_some() {
        return Intent::Ask { question: full.into(), route: None };
    }
    let app = |name: &str| {
        let name = strip(name, &["the ", "my "]).unwrap_or(name);
        // Names are short; a longer phrase is a question that starts with "open".
        (name.split_whitespace().count() <= 4).then(|| name.to_string())
    };
    if let Some(name) = strip(short, &["open ", "launch "]).and_then(app) {
        return Intent::Act(Action::Open(name));
    }
    if let Some(name) = strip(short, &["close "]).and_then(app) {
        return Intent::Act(Action::Close(name));
    }
    Intent::Ask { question: full.into(), route: None }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn now() -> Zoned {
        "2026-12-27T17:30:00[America/New_York]".parse().expect("a valid time")
    }

    fn ask(question: &str, route: Option<Route>) -> Intent {
        Intent::Ask { question: question.into(), route }
    }

    #[test]
    fn commands() {
        let open = |name: &str| Intent::Act(Action::Open(name.into()));
        for (text, expected) in [
            ("Hey JARVIS, open Google Chrome.", open("Google Chrome")),
            ("open my downloads", open("downloads")),
            ("JARVIS, stop.", Intent::Stop),
            ("close Notepad", Intent::Act(Action::Close("Notepad".into()))),
            ("set the volume to 40%", Intent::Act(Action::Volume(Volume::Set(40)))),
            ("What is 2+2?", Intent::Say("4".into())),
            ("what\u{2019}s the time?", Intent::Say("It's 5:30 PM.".into())),
            ("JARVIS, remember that I prefer Java.", Intent::Remember("I prefer Java".into())),
            ("JARVIS, use ChatGPT.", Intent::Prefer(Route::ChatGpt)),
            ("JARVIS, use local AI only.", Intent::Prefer(Route::Local)),
            ("JARVIS, use basic ChatGPT for this question.", Intent::Prefer(Route::ChatGpt)),
            ("use claude code to explain monads", ask("explain monads", Some(Route::Claude))),
            (
                "search the web for Chrome 143 release notes",
                Intent::Research { question: "Chrome 143 release notes".into(), route: None },
            ),
            ("use Claude to explain monads", ask("explain monads", Some(Route::Claude))),
            ("JARVIS, what is dependency injection?", ask("what is dependency injection?", None)),
            (
                "JARVIS, research the latest Java release.",
                Intent::Research { question: "the latest Java release".into(), route: None },
            ),
        ] {
            assert_eq!(parse(text, &now()), expected, "{text}");
        }
    }

    #[test]
    fn questions_that_mention_commands_stay_questions() {
        for text in [
            "how do I turn the volume up on a Mac?",
            "open source licenses compared for a small company",
            "why does my program close itself?",
            "volume 130",
            "use a hammer safely",
            "Google Chrome keeps crashing",
            "remind me how photosynthesis works",
            "remind me why we chose SQLite",
            "close enough?",
            "quit smoking tips",
            "open source vs closed source?",
            "open source licenses",
            "start with the basics",
            "use local variables in bash?",
            "remember the Titans plot?",
            "what is 9/11?",
        ] {
            assert_eq!(parse(text, &now()), ask(text, None), "{text}");
        }
    }

    #[test]
    fn reminders() {
        for (text, what, at) in [
            ("remind me to stretch in 5 minutes", "stretch", "2026-12-27T17:35"),
            ("remind me in an hour to call Sam", "call Sam", "2026-12-27T18:30"),
            ("remind me to go to bed at 11pm", "go to bed", "2026-12-27T23:00"),
            ("remind me at 9:15 am to stand up", "stand up", "2026-12-28T09:15"),
            ("remind me to renew it tomorrow at 12am", "renew it", "2026-12-28T00:00"),
            ("remind me to call Sam at 5pm tomorrow", "call Sam", "2026-12-28T17:00"),
            ("remind me to call Sam at 6pm today", "call Sam", "2026-12-27T18:00"),
            (
                "remind me to buy Friday's cake tomorrow at 9am",
                "buy Friday's cake",
                "2026-12-28T09:00",
            ),
            (
                "remind me to buy 2 cakes on the way at 6pm",
                "buy 2 cakes on the way",
                "2026-12-27T18:00",
            ),
            ("remind me to call Sam at 18:15", "call Sam", "2026-12-27T18:15"),
        ] {
            let at = format!("{at}:00[America/New_York]").parse().expect("a valid time");
            assert_eq!(parse(text, &now()), Intent::Remind { text: what.into(), at }, "{text}");
        }
    }

    #[test]
    fn an_unclear_reminder_asks_when() {
        for text in [
            "remind me tomorrow to call Sam",
            "remind me at 6 to call mom",
            "remind me to eat",
            // The clock says Sunday, 5:30 pm.
            "remind me to call Sam on Friday at 6pm",
            "remind me friday to call Sam at 6pm",
            "remind me to pay rent next week at 9am",
            "remind me to pay rent on the 5th at 9am",
            "remind me to pay rent on 1/5 at 9am",
            "remind me to call Sam in 2 days at 6pm",
            "remind me to take my pills every day at 9am",
            "remind me tomorrow to call Sam at 6pm",
            "remind me to call Sam the day after tomorrow at 9am",
            "remind me to swim on mondays at 6pm",
            "remind me to pay rent on the fifth at 6pm",
            "remind me to pay rent on 2026-12-30 at 6pm",
            "remind me to pay rent on 12-30 at 6pm",
            "remind me to call Sam tmr at 6pm",
            "remind me to stretch every day in 5 minutes",
            "remind me on Friday to call Sam in 20 minutes",
            "remind me to stretch every day tomorrow at 9am",
            "remind me to call Sam this evening at 5pm",
            "remind me to call Sam at 5pm today",
            "remind me to call Sam today at 5pm",
        ] {
            let Intent::Say(reply) = parse(text, &now()) else { panic!("{text}") };
            assert!(reply.starts_with("When"), "{text}");
        }
    }

    proptest! {
        #[test]
        fn never_panics(text in "\\PC{0,120}") {
            let _ = parse(&text, &now());
        }
        #[test]
        fn never_panics_after_a_command_word(
            head in "(remind me |use |ask |volume |open |hey |remember |remind me to x (in|at) )",
            tail in "\\PC{0,40}",
        ) {
            let _ = parse(&format!("{head}{tail}"), &now());
        }
    }
}
