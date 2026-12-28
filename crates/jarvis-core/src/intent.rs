//! Turns a request into a typed intent without an AI.
//!
//! Patterns match the whole request, never a word inside it, so a question that
//! mentions "volume" is still a question. What nothing matches is [`Intent::Unknown`].

use jiff::{Timestamp, ToSpan, Zoned, civil::Time, tz::TimeZone};
use serde::{Deserialize, Serialize};

use crate::retype::Side;

/// An AI app that a question can be handed to. The person sends it there themselves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Assistant {
    ChatGpt,
    Claude,
}

impl Assistant {
    /// The app's name in the Start menu.
    pub fn app(self) -> &'static str {
        match self {
            Self::ChatGpt => "ChatGPT",
            Self::Claude => "Claude",
        }
    }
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
    /// Brings the app's window to the front, or opens the app if it has none.
    Show(String),
    Volume(Volume),
    /// A web search in the person's own browser.
    Search(String),
    /// Opens the app with the question copied, ready to paste.
    Ask {
        assistant: Assistant,
        question: String,
    },
    /// Presses the button, link, tab or box with this name.
    Press {
        control: String,
        app: String,
    },
    /// Enters text in an empty field. Without a field's name, in the only one there is.
    Enter {
        text: String,
        field: String,
        app: String,
    },
    /// Writes over the one line of text that the field with this name holds.
    Replace {
        text: String,
        field: String,
        app: String,
    },
    Scroll {
        app: String,
        down: bool,
    },
    /// Reads the text of the window on this side and enters it in the other one.
    Retype(Side),
    /// Compares the window on this side with what was typed into the other one.
    Compare(Side),
    /// A reminder whose wording left a doubt about the time. A clear one is set at once.
    Remind {
        text: String,
        /// Milliseconds since 1970.
        at: i64,
    },
    /// Something to remember that the language model suggested.
    Remember(String),
    /// Something harmless when asked for, but that the language model only guessed at.
    Suggested(Box<Action>),
}

/// Always with the day, so a wrong one is noticed.
pub(crate) fn local_time(ms: i64) -> String {
    let time = Timestamp::from_millisecond(ms).unwrap_or(Timestamp::UNIX_EPOCH);
    let time = time.to_zoned(TimeZone::system());
    let today = Zoned::now().date();
    let format = if time.date() == today {
        "today at %-I:%M %p"
    } else if today.tomorrow().is_ok_and(|tomorrow| time.date() == tomorrow) {
        "tomorrow at %-I:%M %p"
    } else {
        "on %a, %b %-d at %-I:%M %p"
    };
    time.strftime(format).to_string()
}

impl Action {
    /// Closing can lose unsaved work, a button can send or delete something, and a doubtful
    /// time can be wrong, so they wait for a yes.
    pub fn needs_approval(&self) -> bool {
        match self {
            Self::Close(_)
            | Self::Press { .. }
            | Self::Enter { .. }
            | Self::Replace { .. }
            | Self::Remind { .. }
            | Self::Remember(_)
            | Self::Suggested(_) => true,
            Self::Open(_)
            | Self::Show(_)
            | Self::Scroll { .. }
            | Self::Volume(_)
            | Self::Search(_)
            | Self::Ask { .. }
            | Self::Retype(_)
            | Self::Compare(_) => false,
        }
    }

    pub fn describe(&self) -> String {
        match self {
            Self::Open(name) => format!("Open {name}"),
            Self::Show(name) => format!("Bring {name} to the front"),
            Self::Close(name) => format!("Close every {name} window"),
            Self::Search(query) => format!("Search the web for {query}"),
            Self::Ask { assistant, .. } => {
                format!("Open {} with your question copied", assistant.app())
            }
            Self::Press { control, app } => format!("Press \"{control}\" in {app}"),
            Self::Enter { text, field, app } if field.is_empty() => {
                format!("Type \"{text}\" in {app}")
            }
            Self::Enter { text, field, app } => {
                format!("Type \"{text}\" in the {field} field in {app}")
            }
            Self::Replace { text, field, app } => {
                format!("Replace what is in the {field} field in {app} with \"{text}\"")
            }
            Self::Scroll { app, down } => {
                format!("Scroll {} in {app}", if *down { "down" } else { "up" })
            }
            Self::Retype(from) => format!(
                "Type the text of the {} window into the {} one",
                from.name(),
                from.other().name()
            ),
            Self::Compare(from) => format!(
                "Check the text of the {} window against the {} one",
                from.other().name(),
                from.name()
            ),
            Self::Remember(fact) => format!("Remember this: {fact}"),
            Self::Suggested(action) => action.describe(),
            Self::Remind { text, at } => format!("Remind you {}: {text}", local_time(*at)),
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
    Remind {
        text: String,
        at: Zoned,
    },
    /// Typing in an app, without saying what. The next request may be the text.
    TypeWhat {
        app: String,
    },
    /// Reading an app's window.
    Read {
        app: String,
        question: String,
    },
    /// What can be pressed and filled in.
    Controls {
        app: String,
    },
    /// What is open on the screen, or whether one app is.
    Look {
        app: Option<String>,
        /// The question as asked, for when it isn't about an app, as in "is the bank open".
        question: String,
    },
    /// An answer to "Close Notepad?", if something is waiting for one.
    Yes,
    No,
    Unknown(String),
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

fn assistant(name: &str) -> Option<Assistant> {
    match name.to_ascii_lowercase().as_str() {
        "claude" | "cloud" => Some(Assistant::Claude), // As speech recognition often hears it.
        "chatgpt" | "chat gpt" | "chat g p t" | "gpt" => Some(Assistant::ChatGpt),
        _ => None,
    }
}

/// "ask ChatGPT to explain X", "use Claude".
fn ask(text: &str) -> Option<Action> {
    let rest = strip(text, &["use ", "ask ", "tell "])?;
    let uses = strip(text, &["use "]).is_some();
    if let Some(assistant) = assistant(rest.trim_end_matches(['.', '!', '?', ' '])) {
        return Some(Action::Open(assistant.app().into()));
    }
    // Longest first, so "chat gpt" is not read as something else.
    rest.rmatch_indices([' ', ':', ',']).find_map(|(index, _)| {
        let name = &rest[..index];
        if uses && name.eq_ignore_ascii_case("cloud") {
            return None; // "use cloud storage"
        }
        let assistant = assistant(name)?;
        let question = rest[index..].trim_start_matches([' ', ':', ',']);
        let question = strip(question, &["to ", "for ", "about "]).unwrap_or(question);
        (!question.is_empty()).then(|| Action::Ask { assistant, question: question.into() })
    })
}

fn search(text: &str) -> Option<String> {
    let prefixes = [
        "research ", "search the web for ", "search the internet for ", "search online for ",
        "search google for ", "search for ", "search ", "look up ",
    ];
    // "Google Chrome is slow" is not a search.
    let google = || {
        strip(text, &["google "]).filter(|rest| {
            !rest.split(' ').next().is_some_and(|word| word.eq_ignore_ascii_case("chrome"))
        })
    };
    strip(text, &prefixes).or_else(google).map(Into::into)
}

/// Whether a question that nothing matched may be a request, as in "can u move my mouse". Its
/// words must not go to a web search unless the person says so.
fn is_for_jarvis(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    let words: Vec<_> = text.split(|c: char| !c.is_alphanumeric() && c != '\'').collect();
    let has = |list: &[&str]| words.iter().any(|word| list.contains(word));
    let asks_for_facts = [
        "what ", "what's ", "who ", "who's ", "whose ", "when ", "where ", "where's ", "why ",
        "how ", "which ", "explain ", "tell me about ", "define ",
    ];
    if strip(without_manners(&text), &asks_for_facts).is_some() {
        // "How do you make tea" isn't about JARVIS.
        return has(&["screen", "desktop", "jarvis"]) && has(&["my", "you", "u", "this"])
            || ["are you", "are u", "you doing", "u doing", "your name", "you see", "you hear"]
                .iter()
                .any(|part| text.contains(part));
    }
    has(&["you", "u", "ur", "your", "my", "me", "i", "we", "this", "it", "jarvis"])
        && !text.starts_with("is it ")
        && !text.starts_with("will it ")
}

fn is_question(text: &str) -> bool {
    let starts = [
        "what ", "what's ", "who ", "who's ", "whose ", "when ", "where ", "where's ", "why ",
        "how ", "which ", "is ", "are ", "was ", "were ", "do ", "does ", "did ", "can ", "could ",
        "should ", "will ", "would ", "explain ", "tell me about ", "define ",
    ];
    text.trim_end().ends_with('?') || strip(text, &starts).is_some()
}

fn volume(text: &str) -> Option<Volume> {
    match text {
        "mute" | "mute the volume" | "mute the sound" | "mute it" | "turn off the sound" => {
            return Some(Volume::Mute);
        }
        "unmute" | "unmute the volume" | "unmute the sound" | "unmute it" | "turn on the sound" => {
            return Some(Volume::Unmute);
        }
        "volume up"
        | "turn up the volume"
        | "turn the volume up"
        | "turn volume up"
        | "turn it up"
        | "increase the volume"
        | "increase volume"
        | "raise the volume"
        | "louder"
        | "make it louder" => {
            return Some(Volume::Up);
        }
        "volume down"
        | "turn down the volume"
        | "turn the volume down"
        | "turn volume down"
        | "turn it down"
        | "decrease the volume"
        | "decrease volume"
        | "lower the volume"
        | "reduce the volume"
        | "quieter"
        | "make it quieter" => {
            return Some(Volume::Down);
        }
        _ => {}
    }
    let level = strip(
        text,
        &[
            "set the volume to ", "set a volume to ", // As speech recognition often hears it.
            "set the volume at ", "set volume to ", "turn the volume to ", "change the volume to ",
            "volume to ", "volume ",
        ],
    )?;
    let level = level.trim_end_matches("percent").trim_end_matches('%').trim();
    small_number(level)
        .and_then(|level| u8::try_from(level).ok())
        .filter(|level| *level <= 100)
        .map(Volume::Set)
}

/// Digits, or a word that speech recognition may write out.
fn small_number(text: &str) -> Option<i64> {
    let words = [
        "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
        "eleven", "twelve",
    ];
    let more = [
        ("fifteen", 15),
        ("twenty", 20),
        ("thirty", 30),
        ("forty", 40),
        ("fifty", 50),
        ("sixty", 60),
        ("seventy", 70),
        ("eighty", 80),
        ("ninety", 90),
        ("a hundred", 100),
    ];
    let spelled = words.iter().position(|word| *word == text).and_then(|n| i64::try_from(n).ok());
    text.parse().ok().or(spelled).or(more.iter().find(|(word, _)| *word == text).map(|(_, n)| *n))
}

/// A time that can mean only one thing: "6 pm" or "18:00", but not "6".
fn clock_time(text: &str) -> Option<Time> {
    let text = text.trim().to_ascii_lowercase().replace('.', "");
    match text.as_str() {
        "noon" => return Time::new(12, 0, 0, 0).ok(),
        "midnight" => return Time::new(0, 0, 0, 0).ok(),
        _ => {}
    }
    let (digits, half) = if let Some(digits) = text.strip_suffix("am") {
        (digits.trim(), Some(0))
    } else if let Some(digits) = text.strip_suffix("pm") {
        (digits.trim(), Some(12))
    } else {
        (text.as_str(), None)
    };
    let (hour, minute) = digits.split_once(':').unwrap_or((digits, "0"));
    let (hour, minute): (i8, i8) = (i8::try_from(small_number(hour)?).ok()?, minute.parse().ok()?);
    let hour = match half {
        Some(offset) if (1..=12).contains(&hour) => hour % 12 + offset,
        Some(_) => return None,
        None if (1..=12).contains(&hour) => return None,
        None => hour,
    };
    Time::new(hour, minute, 0, 0).ok()
}

fn delay(text: &str) -> Option<i64> {
    if text.trim() == "half an hour" {
        return Some(30);
    }
    // "1 hour and 30 minutes"
    if let Some((hours, minutes)) = text.trim().split_once(" hour")
        && let Some((_, minutes)) = minutes.split_once(' ')
    {
        let minutes = minutes.strip_prefix("and ").unwrap_or(minutes);
        let is_minutes = minutes.split(' ').nth(1).is_some_and(|unit| unit.starts_with("min"));
        return delay(&format!("{hours} hour"))?
            .checked_add(delay(minutes).filter(|_| is_minutes)?);
    }
    let (count, unit) = text.trim().split_once(' ')?;
    let count = match count {
        "a" | "an" | "one" => 1,
        _ => small_number(count).filter(|n| (1..=10_000).contains(n))?,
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
    jan feb mar apr jun jul aug sep sept oct nov dec christmas easter diwali holi ";

const ORDINALS: &str = " first second third fourth fifth sixth seventh eighth ninth tenth eleventh \
    twelfth thirteenth fourteenth fifteenth sixteenth seventeenth eighteenth nineteenth twentieth \
    thirtieth last ";

/// Whether the text names a day, as in "on Friday", "on the 5th" or "every day".
/// "Friday's cake" does not.
pub(crate) fn names_a_day(text: &str) -> bool {
    let text = text.to_ascii_lowercase().replace('\u{2019}', "'");
    let listed = |list: &str, word: &str| !word.is_empty() && list.contains(&format!(" {word} "));
    let words: Vec<_> = text
        .split([' ', ','])
        .map(|word| word.trim_matches(|c: char| !c.is_alphanumeric()))
        .filter(|word| !word.is_empty() && !word.contains('\''))
        .collect();
    let on_the_nth = words.windows(3).any(|three| {
        three[..2] == ["on", "the"] && three[2].split('-').any(|word| listed(ORDINALS, word))
    }) || words.windows(4).any(|four| {
        // "on the thirty first"
        four[..2] == ["on", "the"] && small_number(four[2]).is_some() && listed(ORDINALS, four[3])
    });
    on_the_nth
        || text.contains("new year")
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

/// Whether the text has a time of its own, as in "at 5 pm and". Setting only the other
/// one would be wrong.
fn holds_a_time(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    let words: Vec<_> = text.split_whitespace().map(|word| word.trim_matches([',', '.'])).collect();
    let has_time = |at: usize| {
        let next = |count: usize| words.get(at + 1..at + 1 + count).map(|some| some.join(" "));
        let clock = |time: String| {
            let clear = time.contains(':') || time.ends_with(['m', 'n', 't']);
            clear && clock_time(&time).is_some()
        };
        // "at 5 and at 6 pm"
        let bare = words.get(at + 2) == Some(&"and")
            && words.get(at + 1).is_some_and(|hour| small_number(hour).is_some());
        match words[at] {
            "at" => bare || (1..=2).filter_map(next).any(clock),
            "in" => (2..=3).filter_map(next).any(|time| delay(&time).is_some()),
            _ => false,
        }
    };
    (0..words.len()).any(has_time)
}

/// Whether "at 6 pm" was the second of two, as in "9 am and" or "at 5, or".
fn ends_with_another(text: &str) -> bool {
    let text = text.trim().to_ascii_lowercase();
    let has_number = text
        .split([' ', ',', ':'])
        .any(|word| word.starts_with(|c: char| c.is_ascii_digit()) || small_number(word).is_some());
    has_number && [",", " and", " or", " then"].iter().any(|end| text.ends_with(end))
}

/// Such as "10 minutes before the show".
fn holds_a_gap(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    let words: Vec<_> = text.split_whitespace().collect();
    words.windows(3).any(|three| {
        delay(&three[..2].join(" ")).is_some()
            && ["before", "after", "until", "past"].contains(&three[2])
    })
}

/// Whether what is left of a reminder may still say when, as in "pay rent twenty fifth" or
/// "before the show". Nobody can list every wording, so a reminder is set at once only if
/// nothing in it looks like a time, and asked about otherwise.
fn may_say_when(what: &str, time_first: bool) -> bool {
    const TIMES: &str = " before after until till prior from since starting by around alternate \
        other next last following morning mornings afternoon afternoons evening evenings night \
        nights noon midday midnight weekend weekends xmas eve later hour hours minute minutes ";
    // With the time first, as in "at 6 pm to look at 20 photos", the rest is what to do.
    const REPEATS: &str = " until till from since starting onwards alternate every each \
        mornings afternoons evenings nights weekend weekends xmas christmas following ";
    let what = what.to_ascii_lowercase();
    let words: Vec<_> = what
        .split([' ', '-', ','])
        .map(|word| word.trim_matches(['.', '\'', '"', '(', ')', '!', '?']))
        .filter(|word| !word.is_empty())
        .collect();
    let listed = |list: &str, word: &str| list.contains(&format!(" {word} "));
    let is_number = |word: &str| {
        word.contains(|c: char| c.is_ascii_digit())
            || word != "one" && small_number(word).is_some()
            || listed(ORDINALS, word)
    };
    words.iter().enumerate().any(|(index, word)| {
        if time_first {
            let is_date = ["on", "by", "the", "before"].contains(word)
                && words[index + 1..].iter().take(2).any(|w| is_number(w));
            return is_date || listed(REPEATS, word) || listed(ORDINALS, word);
        }
        is_number(word) || listed(TIMES, word)
    })
}

/// Sets a clear reminder and asks about a doubtful one.
pub(crate) fn remind(text: &str, at: Zoned, in_doubt: bool) -> Intent {
    if in_doubt {
        let at = at.timestamp().as_millisecond();
        return Intent::Act(Action::Remind { text: text.into(), at });
    }
    Intent::Remind { text: text.into(), at }
}

/// "pay rent on the 25", which leaves only the time after it.
fn ends_with_a_date(text: &str) -> bool {
    let text = text.trim().to_ascii_lowercase();
    let mut words = text.rsplit(' ');
    let is_number = words.next().is_some_and(|word| small_number(word).is_some());
    let before = words.next();
    is_number && (before == Some("on") || before == Some("the") && words.next() == Some("on"))
}

/// `what` is the rest of the reminder. If it names a day there is no answer, because
/// a reminder on the wrong day is worse than a question.
fn moment(when: &str, what: &str, now: &Zoned) -> Option<Zoned> {
    if names_a_day(what) || holds_a_time(what) || ends_with_a_date(what) {
        return None;
    }
    if let Some(minutes) = strip(when, &["in ", "after "]).and_then(delay) {
        return now.checked_add(minutes.minutes()).ok();
    }
    if holds_a_gap(what) {
        return None;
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

pub(crate) const WHEN: &str = "When should I remind you? Include a time, such as \"in 20 \
    minutes\", \"at 6 pm\" or \"tomorrow at 9 am\". I can't set other days or repeats yet.";

/// "remind me to X in 5 minutes", "remind me at 6pm to X", "wake me up at 6 am".
fn reminder(text: &str, now: &Zoned) -> Option<Intent> {
    let timed = |starts: &[&str], what: &str| strip(text, starts).map(|t| format!("{what} {t}"));
    let rest = strip(text, &["remind me "])
        .map(Into::into)
        .or_else(|| {
            timed(
                &[
                    "set a reminder ", "set reminder ", "don't let me forget ", "don't forget ",
                    "remember to ",
                ],
                "",
            )
        })
        .or_else(|| {
            timed(&["set a timer for ", "set timer for ", "start a timer for "], "Timer in")
        })
        .or_else(|| timed(&["set an alarm for ", "set alarm for "], "Alarm at"))
        .or_else(|| timed(&["wake me up ", "wake me "], "Wake up"))?;
    let rest = rest.trim();
    let asks = ["what ", "what's ", "how ", "why ", "who ", "who's ", "whose ", "where ", "which "];
    if strip(rest, &asks).is_some() {
        return None; // "remind me how tides work" asks for an answer.
    }
    Some(parse_reminder(rest, now).unwrap_or_else(|| Intent::Say(WHEN.into())))
}

fn parse_reminder(rest: &str, now: &Zoned) -> Option<Intent> {
    let build = |what: &str, when: &str, time_first: bool| {
        if ends_with_another(what) {
            return None;
        }
        let text = strip(what, &["to ", "that "]).unwrap_or(what.trim());
        let at = moment(&when.trim().to_ascii_lowercase(), what, now)?;
        // Asked about too if the day is only a guess, because the time has passed today. No
        // list of words can tell that "call mom on Eid" or "on payday" means another day.
        let when = when.trim().to_ascii_lowercase();
        let says_day = when.contains("tomorrow") || strip(&when, &["in ", "after "]).is_some();
        let is_guess =
            at.date() != now.date() && !says_day && !["Wake up", "Alarm"].contains(&text);
        (!text.is_empty()).then(|| remind(text, at, is_guess || may_say_when(what, time_first)))
    };
    if let Some(split) = rest.find(" to ")
        && let Some(intent) = build(&rest[split + 1..], &rest[..split], true)
    {
        return Some(intent);
    }
    [" tomorrow ", " in ", " after ", " at "]
        .iter()
        .filter_map(|word| rest.rfind(word))
        .find_map(|split| build(&rest[..split], &rest[split + 1..], false))
}

pub(crate) const HELP: &str = "Try one of these:\n- Open Chrome\n- Close Notepad\n- What's on my \
    screen?\n- Turn the \
    volume up\n- Remind me to stretch in 20 minutes\n- Remember that I prefer Java\n- Search for \
    cricket scores\n- Ask ChatGPT to explain recursion\n- Type the text \
    from the right window into the left one\n\nHindi and Telugu work too, such as \
    \"Chrome kholo\" or \"Chrome open cheyyi\".";

fn fixed_reply(text: &str, now: &Zoned) -> Option<Intent> {
    let reply = match text {
        "stop" | "cancel" | "stop everything" | "stop now" | "emergency stop" | "never mind"
        | "nevermind" | "forget it" => {
            return Some(Intent::Stop);
        }
        "yes" | "yeah" | "yep" | "yes do it" | "do it" | "go ahead" | "yes go ahead" | "sure"
        | "okay" | "ok" | "yes yes" => {
            return Some(Intent::Yes);
        }
        "no" | "nope" | "no don't" | "don't" | "don't do it" => return Some(Intent::No),
        "hello" | "hi" | "hey" | "jarvis" => "Hello. What can I do for you?".into(),
        "thanks" | "thank you" => "You're welcome.".into(),
        "help" | "what can you do" => HELP.into(),
        "what do you remember" | "what do you remember about me" => {
            return Some(Intent::Recall(String::new()));
        }
        "what time is it" | "what's the time" | "what is the time" | "tell me the time"
        | "time" => now.strftime("It's %-I:%M %p.").to_string(),
        "what's the date"
        | "what is the date"
        | "what day is it"
        | "what's today's date"
        | "what is today's date" => now.strftime("It's %A, %B %-d, %Y.").to_string(),
        _ => return None,
    };
    Some(Intent::Say(reply))
}

/// "what's on my screen", "which apps are open": every word has to fit.
fn asks_what_is_open(words: &[&str]) -> bool {
    const START: &str = " what what's whats which list show tell ";
    const ABOUT: &str = " open opened running screen see looking ";
    const FITS: &str = " what what's whats which list show tell is are do you can i i've have got \
        me the my all on at am up there of currently else everything that's open opened running \
        screen see looking apps app applications application programs program windows window \
        desktop computer pc ";
    let listed = |list: &str, word: &str| list.contains(&format!(" {word} "));
    words.first().is_some_and(|word| listed(START, word))
        && words.iter().all(|word| listed(FITS, word))
        && (words.iter().any(|word| listed(ABOUT, word))
            || words[0] == "list" && words.last().is_some_and(|word| *word == "windows"))
}

/// "see my screen", as what is left of "can you see my screen": every word has to fit.
fn looks_at_the_screen(words: &[&str]) -> bool {
    const FITS: &str = " do are you u see seeing look looking at view read reading check watch \
        watching show tell me what's what is on my the this whole entire full screen desktop \
        display monitor laptop computer's pc's ";
    const SEES: &str = " see seeing look looking view read reading check watch watching ";
    const SCREEN: &str = " screen desktop display monitor ";
    let any = |list: &str| words.iter().any(|word| list.contains(&format!(" {word} ")));
    any(SEES) && any(SCREEN) && words.iter().all(|word| FITS.contains(&format!(" {word} ")))
}

/// "is Notepad open", "do you see Chrome on my screen". The app, or `None` for all.
fn look(short: &str) -> Option<Option<String>> {
    let lower = short.to_ascii_lowercase();
    let lower = lower.trim_end_matches(['?', '.', ' ']);
    if looks_at_the_screen(&lower.split_whitespace().collect::<Vec<_>>()) {
        return Some(None);
    }
    if asks_what_is_open(&lower.split_whitespace().collect::<Vec<_>>()) {
        return Some(None);
    }
    let places = [
        " on the screen", " on my screen", " on screen", " on the desktop", " on my desktop",
        " on my computer", " on my pc", " anywhere", " there",
    ];
    let place = places.iter().find_map(|place| lower.strip_suffix(place));
    let rest = place.unwrap_or(lower);
    let state = [" open", " opened", " running", " up", " visible"];
    let state = state.iter().find_map(|state| rest.strip_suffix(state));
    let sees = ["see ", "do you see ", "can you see ", "are you seeing "];
    let has =
        ["is there ", "are there ", "do i have ", "have i got ", "did i leave ", "is ", "are "];
    let name = if let Some(name) = strip(rest, &sees) {
        let name = state.and_then(|state| strip(state, &sees)).unwrap_or(name);
        // "see you" and "see what happens" aren't about the screen.
        place.or(state).is_some().then_some(name)?
    } else {
        let is_window = [" window", " windows"].iter().any(|end| rest.ends_with(end));
        let rest = state.or((place.is_some() || is_window).then_some(rest))?;
        strip(rest, &has)?
    };
    let name = strip(name, &["a ", "an ", "any ", "the ", "my "]).unwrap_or(name);
    let name =
        [" window", " windows"].iter().find_map(|end| name.strip_suffix(end)).unwrap_or(name);
    let name = [" still", " already", " currently", " also"]
        .iter()
        .find_map(|end| name.strip_suffix(end))
        .unwrap_or(name);
    if ["anything", "something", "any apps", "apps"].contains(&name) {
        return Some(None);
    }
    let not_a_name = ["it", "this", "that", "you", "he", "she", "they", "there", "what", "who"];
    app(name, 4).filter(|name| !not_a_name.contains(&name.as_str())).map(Some)
}

/// "switch to Excel", "bring Chrome to the front".
fn show(short: &str) -> Option<String> {
    let to = [
        "switch to ", "switch back to ", "switch over to ", "go back to ", "take me back to ",
        "focus on ",
    ];
    let front = [" to the front", " to front", " forward", " in front"];
    let brought = || {
        let rest = strip(short, &["bring ", "put "])?;
        let lower = rest.to_ascii_lowercase();
        front.iter().find(|end| lower.ends_with(*end)).map(|end| &rest[..rest.len() - end.len()])
    };
    strip(short, &to).or_else(brought).and_then(|name| app(name, 3))
}

/// Removes the polite words around a request.
fn without_manners(text: &str) -> &str {
    let mut text = without_name(text);
    let starts = [
        "can you ", "could you ", "would you ", "will you ", "can u ", "could u ", "would u ",
        "will u ", "are you able to ", "are u able to ", "i want you to ", "i need you to ",
        "i would like you to ", "i'd like you to ", "please ", "just ", "go ahead and ", "kindly ",
        "now ",
    ];
    while let Some(rest) = strip(text, &starts) {
        text = rest;
    }
    let mut text = text.trim_end_matches(['.', '!', '?', ',', ' ']);
    for end in [" please", " for me", " right now", " now", " thanks", " thank you", " jarvis"] {
        if let Some((head, tail)) = text.split_at_checked(text.len().saturating_sub(end.len()))
            && tail.eq_ignore_ascii_case(end)
        {
            text = head.trim_end_matches([',', ' ']);
        }
    }
    text
}

/// The app in "open X". Names are short: a longer phrase is something else.
fn app(name: &str, longest: usize) -> Option<String> {
    let name = strip(name, &["up ", "the ", "my "]).unwrap_or(name);
    let name = strip(name, &["the ", "my "]).unwrap_or(name);
    let name = [" app", " application", " program"]
        .iter()
        .find_map(|end| name.strip_suffix(end))
        .unwrap_or(name);
    let starts_a_sentence =
        strip(name, &["with ", "a ", "an ", "by ", "over ", "to ", "from ", "it "]).is_some();
    (name.split_whitespace().count() <= longest && !starts_a_sentence).then(|| name.into())
}

const WHERE_TO_TYPE: &str = "What should I type, and in which app? For example, say \"type hello \
    in Notepad\".";

/// "click Save in Notepad", "type milk in the search box in Chrome", "scroll Chrome down",
/// "what can I press in Excel". The app is always named: JARVIS doesn't guess which one.
fn use_control(short: &str) -> Option<Intent> {
    const IN: &[&str] = &[" in ", " into ", " on ", " of "];
    let short = short.trim_end_matches(['.', '\u{2026}', '?', '!', ' ']);
    if strip(short, &["enter key "]).is_some() {
        return None;
    }
    let split = |text: &str| {
        let lower = text.to_ascii_lowercase();
        let (at, word) = IN.iter().filter_map(|w| Some((lower.rfind(w)?, w))).max()?;
        let named = app(text[at + word.len()..].trim(), 4)?;
        let named = named.strip_suffix(" window").unwrap_or(&named).to_string();
        Some((text[..at].trim().to_string(), named))
    };
    let lists = [
        "what can i press", "what can i click", "what buttons are there", "what buttons are",
        "which buttons are", "show the buttons", "show me the buttons", "list the buttons",
        "list the controls",
    ];
    if let Some((what, app)) = split(short)
        && lists.iter().any(|list| what.eq_ignore_ascii_case(list))
    {
        return Some(Intent::Controls { app });
    }
    if let Some(rest) = strip(short, &["scroll "]) {
        let lower = rest.to_ascii_lowercase();
        let words: Vec<_> = lower.split(' ').collect();
        let (down, name) = match words[..] {
            [way @ ("up" | "down"), "in" | "on", ..] if words.len() > 2 => {
                (way == "down", rest.splitn(3, ' ').nth(2)?)
            }
            [.., way @ ("up" | "down")] if words.len() > 1 => {
                (way == "down", rest.rsplit_once(' ')?.0)
            }
            _ => return None,
        };
        return Some(Intent::Act(Action::Scroll { app: app(name, 4)?, down }));
    }
    if let Some(rest) =
        strip(short, &["click on ", "click ", "press on ", "press ", "tap on ", "tap "])
    {
        let trim = |control: &str| {
            let control = strip(control, &["the "]).unwrap_or(control);
            let ends = [" button", " link", " tab", " checkbox", " check box", " menu", " icon"];
            let found = ends.iter().find_map(|end| {
                let at = control.len().checked_sub(end.len())?;
                control.get(at..)?.eq_ignore_ascii_case(end).then(|| &control[..at])
            });
            found.unwrap_or(control).trim_matches(['"', '\'', ' ']).to_string()
        };
        return match split(rest) {
            Some((control, app)) if !trim(&control).is_empty() => {
                Some(Intent::Act(Action::Press { control: trim(&control), app }))
            }
            _ if strip(short, &["click "]).is_some() || rest.ends_with(" button") => {
                Some(Intent::Say(format!(
                    "In which app? Say it with the name, such as \"click {} in Notepad\".",
                    trim(rest)
                )))
            }
            _ => None,
        };
    }
    if let Some(rest) = strip(short, &["read out ", "read aloud ", "read "]) {
        let name = ["what's in ", "what is in ", "the text in ", "the text of ", "text in "];
        let name = strip(rest, &name).unwrap_or(rest);
        let name = [" window", " screen"].iter().find_map(|end| name.strip_suffix(end));
        let app = app(name.unwrap_or(rest), 3)?;
        return Some(Intent::Read { app, question: short.into() });
    }
    // "Start typing on my notepad" lacks only the text.
    let nothing = [
        "type", "typing", "write", "writing", "start typing", "start writing", "begin typing",
        "begin writing", "start to type", "type something", "write something", "type a text",
        "type some text", "write some text", "type it", "type here", "type for me", "type text",
        "do some typing", "help me type", "help me write",
    ];
    let is_nothing = |what: &str| nothing.iter().any(|each| what.eq_ignore_ascii_case(each));
    if is_nothing(short) {
        return Some(Intent::Say(WHERE_TO_TYPE.into()));
    }
    if let Some((what, app)) = split(short)
        && is_nothing(&what)
    {
        return Some(Intent::TypeWhat { app });
    }
    if let Some(rest) = strip(short, &["replace ", "change "]) {
        return replace(rest);
    }
    let rest = strip(short, &["type ", "enter "])
        // "Write a poem" is a wish for a poem, not for these words.
        .or_else(|| {
            strip(short, &["write "])
                .filter(|rest| strip(rest, &["a ", "an ", "me ", "to ", "about ", "my "]).is_none())
        })?;
    let (what, app) = split(rest)?;
    let ends = [" box", " field", " bar"];
    if ends.iter().any(|end| app.to_ascii_lowercase().ends_with(end)) {
        return Some(Intent::Say(WHERE_TO_TYPE.into()));
    }
    let field = split(&what).and_then(|(text, place)| {
        let lower = place.to_ascii_lowercase();
        let ends = [" box", " field", " bar"];
        let end = ends.iter().find(|end| lower.ends_with(**end))?;
        Some((text, place[..place.len() - end.len()].to_string()))
    });
    let (text, field) = field.unwrap_or((what, String::new()));
    let text = text.trim_matches(['"', ' ']).to_string();
    (!text.is_empty()).then_some(Intent::Act(Action::Enter { text, field, app }))
}

/// "the text in the City field in Excel with Delhi", after "replace". It always names the field.
fn replace(rest: &str) -> Option<Intent> {
    let rest =
        strip(rest, &["the text in ", "the text of ", "what's in ", "what is in "]).unwrap_or(rest);
    let rest = strip(rest, &["the "]).unwrap_or(rest);
    let lower = rest.to_ascii_lowercase();
    let ends = [" box in ", " field in ", " bar in "];
    let (at, end) = ends.iter().filter_map(|end| Some((lower.find(end)?, end))).min()?;
    let after = at + end.len();
    let (to, word) =
        [" with ", " to "].iter().filter_map(|w| Some((lower[after..].find(w)?, w))).min()?;
    let app = app(&rest[after..after + to], 4)?;
    let quotes = ['"', '\u{201c}', '\u{201d}', ' '];
    let text = rest[after + to + word.len()..].trim_matches(quotes).to_string();
    let field = rest[..at].trim_matches(quotes).to_string();
    // "The color of the search bar" is no field.
    let is_plain = [" in ", " of "].iter().all(|word| !lower[..at].contains(word));
    (!text.is_empty() && !field.is_empty() && is_plain).then_some(Intent::Act(Action::Replace {
        text,
        field,
        app,
    }))
}

/// The same words with the person's own capitals and signs, if they can be found again.
fn as_written(plain: &str, whole: &str) -> String {
    let words: Vec<_> = whole.split_whitespace().collect();
    let length = plain.split(' ').count();
    let mut runs = words.windows(length).map(|run| run.join(" "));
    runs.find(|run| crate::indic::plain(run) == plain).unwrap_or_else(|| plain.into())
}

pub fn parse(text: &str, now: &Zoned) -> Intent {
    // Tidy the apostrophe first: phones and speech recognition write it either way.
    let tidy = text.replace('\u{2019}', "'");
    let full = without_name(&tidy);
    let short = without_manners(&tidy);
    let refusal = strip(short, &["do not ", "dont "]).map(|rest| format!("don't {rest}"));
    let short = refusal.as_deref().unwrap_or(short);
    let lower = short.to_ascii_lowercase();
    let asks = full.trim_end().ends_with('?') && short.len() + 1 >= full.trim_end().len();
    match fixed_reply(&lower.replace(',', ""), now) {
        Some(Intent::Yes) if asks => return Intent::Unknown(full.into()), // "Sure?" isn't a yes.
        Some(intent) => return intent,
        None => {}
    }
    if let Some(change) = volume(&lower) {
        return Intent::Act(Action::Volume(change));
    }
    let sum = strip(short, &["what is ", "what's ", "calculate ", "compute "]).unwrap_or(short);
    let is_phrase = matches!(sum.trim(), "9/11" | "24/7" | "50/50");
    if !is_phrase && let Some(answer) = crate::arithmetic::answer(sum) {
        return Intent::Say(answer);
    }
    if !asks
        && strip(short, &["remember to "]).is_none()
        && let Some(fact) = strip(short, &["remember that ", "remember ", "don't forget that "])
    {
        return Intent::Remember(fact.into());
    }
    if let Some(topic) = strip(short, &["what do you remember about "]) {
        return Intent::Recall(topic.into());
    }
    if let Some(intent) = reminder(short, now) {
        return intent;
    }
    // Commands are short, and the limit keeps "don't don't don't ..." from nesting deeply.
    let refused =
        strip(short, &["don't ", "never "]).filter(|rest| rest.len() < 200).is_some_and(|rest| {
            match parse(rest, now) {
                Intent::Act(Action::Search(_)) => search(rest).is_some(),
                Intent::Act(_) | Intent::Remind { .. } => true,
                _ => false,
            }
        });
    if refused || crate::indic::is_refusal(&tidy) {
        return Intent::No;
    }
    if let Some(from) = crate::retype::parse(short) {
        return Intent::Act(Action::Retype(from));
    }
    if let Some(from) = crate::retype::parse_check(short) {
        return Intent::Act(Action::Compare(from));
    }
    if looks_at_the_screen(&lower.split_whitespace().collect::<Vec<_>>()) {
        return Intent::Look { app: None, question: short.into() };
    }
    if let Some(intent) = use_control(short) {
        return intent;
    }
    if let Some(action) = ask(short) {
        return Intent::Act(action);
    }
    // "Google kholo" opens Google. "Google cricket score" searches.
    if strip(short, &["google "]).is_some()
        && let Some(intent @ Intent::Act(Action::Open(_) | Action::Close(_))) =
            crate::indic::parse(&tidy, now)
    {
        return intent;
    }
    if let Some(query) = search(short) {
        return Intent::Act(Action::Search(query));
    }
    if let Some(intent) = crate::indic::parse(&tidy, now) {
        return match intent {
            Intent::Act(Action::Enter { text, field, app }) => {
                let text = as_written(&text, &tidy);
                Intent::Act(Action::Enter { text, field, app })
            }
            other => other,
        };
    }
    if let Some(app) = look(short) {
        return Intent::Look { app, question: short.into() };
    }
    if let Some(name) = show(short) {
        return Intent::Act(Action::Show(name));
    }
    if !asks && strip(short, &["open source "]).is_none() {
        let opened = strip(short, &["open ", "launch ", "bring up "])
            .and_then(|name| app(name, 4))
            .or_else(|| strip(short, &["start ", "run "]).and_then(|name| app(name, 2)));
        if let Some(name) = opened {
            return Intent::Act(Action::Open(name));
        }
        let closed = strip(short, &["close "])
            .and_then(|name| app(name, 4))
            .or_else(|| strip(short, &["quit ", "exit "]).and_then(|name| app(name, 1)));
        if let Some(name) = closed {
            return Intent::Act(Action::Close(name));
        }
    }
    if is_question(short) && !is_for_jarvis(full) {
        return Intent::Act(Action::Search(short.into()));
    }
    Intent::Unknown(full.into())
}

/// Whether [`parse`] only searched because nothing else fitted, and the words may be a
/// request, as in "could you see to it that Chrome closes?".
pub(crate) fn may_be_a_request(text: &str, intent: &Intent) -> bool {
    let Intent::Act(Action::Search(query)) = intent else { return false };
    let tidy = text.replace('\u{2019}', "'");
    let whole = without_manners(&tidy);
    let asks_for_facts = [
        "what ", "what's ", "who ", "who's ", "whose ", "when ", "where ", "where's ", "why ",
        "how ", "which ", "explain ", "define ", "tell me about ",
    ];
    query.split_whitespace().count() == whole.split_whitespace().count()
        && strip(whole, &asks_for_facts).is_none()
}

/// Reads a command that the language model made out of `heard`. The model can be wrong,
/// so what it writes is only a suggestion: anything unexpected is `None`, the person's own
/// words are what gets saved or searched for, and every reminder is asked about.
pub(crate) fn from_command(command: &str, heard: &str, now: &Zoned) -> Option<Intent> {
    let heard = heard.trim();
    let after = |start: &str| command.strip_prefix(start).map(str::trim).filter(|t| !t.is_empty());
    let name = |start: &str| {
        let name = after(start)?;
        let name = name.strip_suffix(" from screen").unwrap_or(name);
        let ends = [" window", " sheet", " page"];
        app(ends.iter().find_map(|end| name.strip_suffix(end)).unwrap_or(name), 4)
    };
    let change = match command {
        "volume up" => Some(Volume::Up),
        "volume down" => Some(Volume::Down),
        "mute" => Some(Volume::Mute),
        "unmute" => Some(Volume::Unmute),
        _ => after("volume ")
            .and_then(|level| level.parse().ok())
            .filter(|level| *level <= 100)
            .map(Volume::Set),
    };
    // "Don't open Chrome", also in Telugu, where the verb itself says so: "teravaku". What
    // only asks the person needs no such care.
    let lower = format!(" {} ", refusal_words(heard));
    let says = |words: &[&str]| words.iter().any(|word| lower.contains(word));
    let not = [
        "don't", "don\u{2019}t", "do not", "dont ", "never ", " mat ", "\u{092e}\u{0924}",
        "\u{0c35}\u{0c26}\u{0c4d}\u{0c26}\u{0c41}", "vaddu", "oddu", "oddhu", " avoid ",
    ];
    let no = [" not ", " nahi", "\u{0928}\u{0939}\u{0940}", " no "];
    let refuses = says(&not) || lower.split_whitespace().any(is_telugu_refusal);
    let act = if let Some(change) = change {
        Action::Volume(change)
    } else if let Some(name) = name("open ") {
        Action::Open(name)
    } else if let Some(name) = name("switch to ") {
        Action::Show(name)
    } else if let Some(name) = name("close ") {
        return Some(Intent::Act(Action::Close(name)));
    } else if let Some(name) = name("check ") {
        return Some(Intent::Look { app: Some(name), question: heard.into() });
    } else if let Some((control, name)) = after("press ").and_then(|t| t.rsplit_once(" in ")) {
        Action::Press { control: control.trim().into(), app: app(name, 4)? }
    } else if let Some(name) = name("scroll down in ") {
        Action::Scroll { app: name, down: true }
    } else if let Some(name) = name("scroll up in ") {
        Action::Scroll { app: name, down: false }
    } else if let Some((name, text)) = after("type in ").and_then(|t| t.split_once(": ")) {
        // Only the person's own words, as they wrote them, never the model's.
        let words = text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
        let own = heard.split_whitespace().collect::<Vec<_>>();
        let count = words.split(' ').count();
        let is_whole = |at: usize| own.get(at + count).is_none_or(|next| follows_text(next));
        let mut runs = own.windows(count).enumerate();
        let (_, said) =
            runs.find(|(at, run)| run.join(" ").to_lowercase() == words && is_whole(*at))?;
        Action::Enter { text: said.join(" "), field: String::new(), app: app(name, 4)? }
    } else if let Some(question) = after("chatgpt: ").or_else(|| after("claude: ")) {
        // The model mixes them up, so the person's own words decide which one.
        let gpt = says(&["gpt", "जीपीटी", "జీపీటీ", "జిపిటి"]);
        let claude = says(&["claude", "क्लॉड", "क्लाउड", "क्लोड", "క్లాడ్", "క్లౌడ్"]);
        let assistant = match (gpt, claude) {
            (true, false) => Assistant::ChatGpt,
            (false, true) => Assistant::Claude,
            _ => return None,
        };
        Action::Ask { assistant, question: question.into() }
    } else {
        return match command {
            "list windows" => Some(Intent::Look { app: None, question: heard.into() }),
            "time" | "date" => fixed_reply(
                if command == "time" { "what time is it" } else { "what's the date" },
                now,
            ),
            // These would send the words out or keep them, so the person decides.
            _ if refuses => None,
            _ if after("search ").is_some() => suggested(Action::Search(heard.into())),
            _ if after("remember: ").is_some() => Some(Intent::Act(Action::Remember(heard.into()))),
            _ => suggested_reminder(command, now),
        };
    };
    // "I can't hear it, nahi" may be about the sound, which is easy to turn back.
    let refuses = refuses
        || !matches!(act, Action::Volume(_)) && says(&no)
        || uses_control(&act) && refuses_control(&lower, &act);
    if refuses {
        return None;
    }
    if matches!(act, Action::Ask { .. }) { suggested(act) } else { Some(Intent::Act(act)) }
}

fn uses_control(act: &Action) -> bool {
    matches!(act, Action::Press { .. } | Action::Enter { .. } | Action::Scroll { .. })
}

/// Whether anything in `heard` may mean "don't", as in "stop scrolling Chrome" or "save na
/// dabana". Using a control can't be taken back, so a doubt is enough. A button can be called
/// "Stop" or "Cancel", though, and typed text can hold any word.
fn refuses_control(heard: &str, act: &Action) -> bool {
    let own = match act {
        Action::Press { control: own, .. } | Action::Enter { text: own, .. } => own.to_lowercase(),
        _ => String::new(),
    };
    let own: Vec<_> = own.split_whitespace().collect();
    heard.split_whitespace().filter(|word| !own.contains(word)).any(|word| {
        word.ends_with("n't")
            || ["stop", "cancel", "without", "na", "naa", "\u{0928}", "\u{0928}\u{093e}"]
                .contains(&word)
    })
}

/// Whether the person's text can end before this word. The model must not cut it short.
fn follows_text(next: &str) -> bool {
    const AFTER: &[&str] = &[
        "in", "into", "on", "onto", "to", "down", "inside", "please", "likho", "likh", "likhna",
        "likhdo", "type", "rayi", "raayi", "ani", "लिखो", "लिख", "लिखना", "टाइप", "రాయి", "అని", "టైప్",
    ];
    AFTER.contains(&next.trim_matches(['"', ',', '.']).to_lowercase().as_str())
}

/// `heard` in lower case, without what only looks like a refusal: "don't forget" is a wish to
/// be reminded, and a mat is also a thing.
fn refusal_words(heard: &str) -> String {
    const FORGET: &[&str] = &[
        "don't let me forget", "do not let me forget", "dont let me forget", "don't forget",
        "do not forget", "dont forget", "never forget", "never let me forget", "bhoolna mat",
        "bhulna mat", "bhool mat", "mat bhoolna", "mat bhulna", "भूलना मत", "मत भूलना", "मत भूलिए",
        "marchipoku", "marchipovaddu", "maravaku", "మర్చిపోకు", "మరచిపోకు", "మర్చిపోవద్దు", "మరవకు",
        " a mat", " the mat",
    ];
    let lower = heard.to_lowercase().replace('\u{2019}', "'");
    let lower = FORGET.iter().fold(lower, |text, forget| text.replace(forget, " "));
    let words = lower.split_whitespace().map(|word| word.trim_matches([',', '.', '!', '?', '।']));
    words.filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ")
}

/// "Teravaku" and the polite "teravakandi": don't open. The same "-ku" is also "to", as in
/// "pillalaku", to the children, and "varaku" is "up to".
fn is_telugu_refusal(word: &str) -> bool {
    let to = [
        "naku", "naaku", "maku", "maaku", "neeku", "meeku", "ammaku", "nannaku", "manaku",
        "varaku", "varuku", "bayataku", "మనకు", "వరకు", "బయటకు",
    ];
    let to_ends = ["lalaku", "ulaku", "kkadaku", "క్కడకు"];
    // "Vethakandi" is "search, please".
    let search = ["vetak", "vethak", "వెతక"].iter().any(|start| word.starts_with(start));
    if to.contains(&word) || search || to_ends.iter().any(|end| word.ends_with(end)) {
        return false;
    }
    // "నొక్కొద్దు": don't press. A kiss, a time of day and a border end the same way.
    if word.ends_with("ద్దు") && !["ముద్దు", "పొద్దు", "హద్దు"].contains(&word)
    {
        return true;
    }
    if ["aku", "akandi", "akura", "odhu", "vaddhu"].iter().any(|end| word.ends_with(end)) {
        return true;
    }
    // In Telugu letters a verb's last consonant comes right before it, without a sign:
    // "తెరవకు" against "క్రోమ్\u{200c}కు", "20కు" and "నాకు". "పిల్లలకు" is a plural.
    let stem = ["కు", "కండి", "కురా"].iter().find_map(|end| word.strip_suffix(end));
    stem.is_some_and(|stem| {
        let mut last = stem.chars().rev();
        let is_verb = matches!(last.next(), Some('\u{0c15}'..='\u{0c39}'));
        let is_plural = stem.ends_with('ల') && last.next() != Some('\u{0c4d}');
        is_verb && !is_plural
    })
}

fn suggested(action: Action) -> Option<Intent> {
    Some(Intent::Act(Action::Suggested(Box::new(action))))
}

/// "remind in 10 minutes: tea" or "remind tomorrow 8:00 am: meeting".
fn suggested_reminder(command: &str, now: &Zoned) -> Option<Intent> {
    let (when, text) = command.strip_prefix("remind ")?.split_once(": ")?;
    let text = text.trim();
    let at = if let Some(wait) = when.strip_prefix("in ") {
        now.checked_add(delay(wait)?.minutes()).ok()?
    } else {
        let (day, time) = when.split_once(' ')?;
        let at = now.with().time(clock_time(time)?).build().ok()?;
        match day {
            "tomorrow" => at.checked_add(1.day()).ok()?,
            "today" if at > *now => at,
            // "At 7" late in the evening means the next morning.
            "today" => at.checked_add(1.day()).ok()?,
            _ => return None,
        }
    };
    (!text.is_empty()).then(|| remind(text, at, true))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn now() -> Zoned {
        "2026-12-27T17:30:00[America/New_York]".parse().expect("a valid time")
    }

    fn search(query: &str) -> Intent {
        Intent::Act(Action::Search(query.into()))
    }

    /// Mohit's own words, from screenshots, and others like them.
    #[test]
    fn requests_that_once_failed() {
        let all = |text: &str| matches!(parse(text, &now()), Intent::Look { app: None, .. });
        for text in [
            "Can u see my screen",
            "can you see my screen?",
            "Do you see my screen",
            "are you able to see my screen?",
            "look at my screen",
            "see the screen",
            "Can you read my screen?",
            "क्या तुम मेरी स्क्रीन देख सकते हो?",
            "मेरी स्क्रीन देखो",
            "meri screen dekho",
            "kya tum meri screen dekh sakte ho",
            "naa screen chudagalava",
            "నా స్క్రీన్ చూడగలవా?",
            "నా స్క్రీన్ కనిపిస్తోందా",
            "na screen kanipistunda",
        ] {
            assert!(all(text), "{text}: {:?}", parse(text, &now()));
        }
        for (text, app) in [
            ("Can you start typing on my notepad?", "notepad"),
            ("type in Notepad", "Notepad"),
            ("start typing in the Notepad window", "Notepad"),
            ("write something in Word", "Word"),
            ("Notepad mein type karo", "notepad"),
            ("नोटपैड में टाइप करो", "नोटपैड"),
            ("notepad me likhna shuru karo", "notepad"),
            ("Notepad lo type cheyyi", "notepad"),
            ("నోట్‌ప్యాడ్‌లో టైప్ చెయ్యి", "నోట్ప్యాడ్"),
            ("నోట్‌ప్యాడ్ లో టైప్ చేయగలవా", "నోట్ప్యాడ్"),
        ] {
            assert_eq!(parse(text, &now()), Intent::TypeWhat { app: app.into() }, "{text}");
        }
        for (text, app) in [
            ("Can you read Citrix Workspace", "Citrix Workspace"),
            ("read Notepad", "Notepad"),
            ("Citrix Workspace padho", "citrix workspace"),
            ("सिट्रिक्स पढ़ सकते हो", "सिट्रिक्स"),
            ("Citrix chaduvu", "citrix"),
            ("సిట్రిక్స్ చదవగలవా", "సిట్రిక్స్"),
        ] {
            let read = parse(text, &now());
            assert!(matches!(&read, Intent::Read { app: a, .. } if a == app), "{text}: {read:?}");
        }
        for (text, app, what) in [
            ("write hello in Notepad", "Notepad", "hello"),
            ("Notepad mein Namaste Ravi! type karo", "notepad", "Namaste Ravi!"),
            ("నోట్‌ప్యాడ్ లో హలో టైప్ చెయ్యి", "నోట్ప్యాడ్", "హలో"),
        ] {
            let enter = Action::Enter { text: what.into(), field: String::new(), app: app.into() };
            assert_eq!(parse(text, &now()), Intent::Act(enter), "{text}");
        }
        // Never a web search that nobody asked for.
        for text in [
            "Can u move my mouse", "can you fix this?", "will you help me", "do you like me",
            "are you there?", "could u make it bigger", "what are you doing",
            "is my screen locked", "kya tum meri madad kar sakte ho", "क्या तुम मेरा काम कर सकते हो",
            "నువ్వు నాకు సహాయం చేయగలవా", "write a poem in Notepad", "Something else?",
        ] {
            let intent = parse(text, &now());
            assert!(!matches!(intent, Intent::Act(_)), "{text}: {intent:?}");
        }
    }

    #[test]
    fn using_buttons_and_fields() {
        let act = Intent::Act;
        let press = |control: &str, app: &str| {
            act(Action::Press { control: control.into(), app: app.into() })
        };
        let enter = |text: &str, field: &str, app: &str| {
            act(Action::Enter { text: text.into(), field: field.into(), app: app.into() })
        };
        let replace = |text: &str, field: &str, app: &str| {
            act(Action::Replace { text: text.into(), field: field.into(), app: app.into() })
        };
        let scroll = |app: &str, down| act(Action::Scroll { app: app.into(), down });
        for (text, expected) in [
            ("Click Save in Notepad.", press("Save", "Notepad")),
            ("press the OK button in the Settings window", press("OK", "Settings")),
            ("please click on \"Sign in\" in Chrome", press("Sign in", "Chrome")),
            ("type Hello, Ravi in Notepad", enter("Hello, Ravi", "", "Notepad")),
            ("type milk in the search box in Chrome", enter("milk", "search", "Chrome")),
            ("enter \"a in b\" into the Name field in Excel", enter("a in b", "Name", "Excel")),
            (
                "replace the text in the City field in Excel with New Delhi",
                replace("New Delhi", "City", "Excel"),
            ),
            (
                "change the Name field in Excel to \u{201c}Buy now\u{201d}",
                replace("Buy now", "Name", "Excel"),
            ),
            (
                "Change the search box in Chrome to \"oat milk\".",
                replace("oat milk", "search", "Chrome"),
            ),
            ("scroll down in Chrome", scroll("Chrome", true)),
            ("scroll Chrome up", scroll("Chrome", false)),
            ("What can I press in Excel?", Intent::Controls { app: "Excel".into() }),
            ("don't click Save in Notepad", Intent::No),
            (
                "Type the text from the right window into the left one",
                act(Action::Retype(Side::Right)),
            ),
        ] {
            assert_eq!(parse(text, &now()), expected, "{text}");
        }
        assert!(
            matches!(parse("click save", &now()), Intent::Say(why) if why.contains("which app"))
        );
        for text in [
            "press releases from Apple?", "type 2 diabetes?", "scroll", "change my mind",
            "change the color of the search bar in Chrome to blue",
        ] {
            let intent = parse(text, &now());
            let uses = matches!(
                intent,
                Intent::Act(Action::Press { .. } | Action::Enter { .. } | Action::Replace { .. })
            );
            assert!(!uses, "{text}: {intent:?}");
        }
    }

    #[test]
    fn commands() {
        let open = |name: &str| Intent::Act(Action::Open(name.into()));
        let close = |name: &str| Intent::Act(Action::Close(name.into()));
        let volume = |change| Intent::Act(Action::Volume(change));
        let ask = |assistant, question: &str| {
            Intent::Act(Action::Ask { assistant, question: question.into() })
        };
        for (text, expected) in [
            ("Hey JARVIS, open Google Chrome.", open("Google Chrome")),
            ("Could you please open Chrome for me?", open("Chrome")),
            ("Can you open up the calculator app?", open("calculator")),
            ("start Chrome", open("Chrome")),
            ("open my downloads", open("downloads")),
            ("use ChatGPT", open("ChatGPT")),
            ("open ChatGPT", open("ChatGPT")),
            ("JARVIS, stop.", Intent::Stop),
            ("Never mind.", Intent::Stop),
            ("Yes.", Intent::Yes),
            ("no", Intent::No),
            ("close Notepad", close("Notepad")),
            ("quit Notepad please", close("Notepad")),
            ("set the volume to 40%", volume(Volume::Set(40))),
            ("Set a volume to forty percent.", volume(Volume::Set(40))),
            ("turn it down", volume(Volume::Down)),
            ("Can you make it louder?", volume(Volume::Up)),
            ("What is 2+2?", Intent::Say("4".into())),
            ("what\u{2019}s the time?", Intent::Say("It's 5:30 PM.".into())),
            ("JARVIS, remember that I prefer Java.", Intent::Remember("I prefer Java".into())),
            ("ask Claude to explain monads", ask(Assistant::Claude, "explain monads")),
            ("ask chat GPT about monads", ask(Assistant::ChatGpt, "monads")),
            ("JARVIS, what is dependency injection?", search("what is dependency injection")),
            ("JARVIS, research the latest Java release.", search("the latest Java release")),
            ("search the web for Chrome 143 notes", search("Chrome 143 notes")),
            ("Chrome kholo", open("chrome")),
            (
                "Type the text from the right window into the left one?",
                Intent::Act(Action::Retype(Side::Right)),
            ),
            (
                "Look at the right window and check if everything types is correct or not",
                Intent::Act(Action::Compare(Side::Right)),
            ),
            ("Google kholo", open("google")),
            ("google ko band karo", close("google")),
            ("google cricket score", search("cricket score")),
            ("don't close Chrome", Intent::No),
            ("don't type the right window into the left window", Intent::No),
            ("Please do not close Chrome.", Intent::No),
            ("search mat karo", Intent::No),
            ("do not remind me at 6 pm to call Sam", Intent::No),
            ("do not search for cats", Intent::No),
            ("do not disturb", Intent::Unknown("do not disturb".into())),
            ("Yes, do it.", Intent::Yes),
            ("don't forget that I like tea", Intent::Remember("I like tea".into())),
            ("don't know what to do", Intent::Unknown("don't know what to do".into())),
            ("never gonna give you up", Intent::Unknown("never gonna give you up".into())),
            ("sure?", Intent::Unknown("sure?".into())),
            ("use cloud storage", Intent::Unknown("use cloud storage".into())),
            ("ask cloud to explain monads", ask(Assistant::Claude, "explain monads")),
        ] {
            assert_eq!(parse(text, &now()), expected, "{text}");
        }
    }

    #[test]
    fn questions_about_the_screen() {
        for (text, app) in [
            ("Can you see notepad on the screen?", Some("notepad")),
            ("Can you see Chrome on my screen", Some("chrome")),
            ("do you see spotify anywhere?", Some("spotify")),
            ("is Notepad open?", Some("notepad")),
            ("is my calculator still running", Some("calculator")),
            ("do I have Excel open?", Some("excel")),
            ("did I leave Word open", Some("word")),
            ("is there a calculator window anywhere", Some("calculator")),
            ("Is Chrome open right now?", Some("chrome")),
            ("what's on my screen?", None),
            ("What can you see on the screen?", None),
            ("what can you see", None),
            ("what do I have open", None),
            ("which apps are running right now", None),
            ("tell me what's open", None),
            ("list all windows", None),
            ("is anything open?", None),
        ] {
            let Intent::Look { app: found, .. } = parse(text, &now()) else {
                panic!("{text}: {:?}", parse(text, &now()));
            };
            assert_eq!(found.as_deref(), app, "{text}");
        }
        for (text, name) in [
            ("switch to Chrome", "Chrome"),
            ("take me back to notepad", "notepad"),
            ("could you bring Excel to the front", "Excel"),
        ] {
            assert_eq!(parse(text, &now()), Intent::Act(Action::Show(name.into())), "{text}");
        }
        for text in [
            "what can you do", "what is a window", "see you", "is it open", "are you there",
            "switch to a new job next year", "what is running", "see what happens",
        ] {
            let looks =
                matches!(parse(text, &now()), Intent::Look { .. } | Intent::Act(Action::Show(_)));
            assert_eq!(looks, text == "what is running", "{text}");
        }
    }

    #[test]
    fn a_question_that_mentions_a_command_only_searches() {
        for text in [
            "how do I turn the volume up on a Mac?", "why does my program close itself?",
            "what is 9/11?", "do penguins fly?",
        ] {
            assert_eq!(parse(text, &now()), search(text.trim_end_matches('?')), "{text}");
        }
        // Not plainly a question about facts, so it isn't searched for unasked.
        for text in [
            "close enough?", "open source vs closed source?", "use local variables in bash?",
            "remember the Titans plot?", "remind me how photosynthesis works?",
        ] {
            assert!(matches!(parse(text, &now()), Intent::Unknown(_)), "{text}");
        }
    }

    #[test]
    fn a_statement_that_mentions_a_command_does_nothing() {
        for text in [
            "open source licenses compared for a small company", "volume 130",
            "use a hammer safely", "Google Chrome keeps crashing", "quit smoking tips",
            "open source licenses", "start with the basics", "run to the shop",
        ] {
            assert_eq!(parse(text, &now()), Intent::Unknown(text.into()), "{text}");
        }
    }

    #[test]
    fn reminders() {
        for (text, what, at) in [
            ("remind me to stretch in 5 minutes", "stretch", "2026-12-27T17:35"),
            ("set a timer for ten minutes", "Timer", "2026-12-27T17:40"),
            ("wake me up at 6 a.m.", "Wake up", "2026-12-28T06:00"),
            ("set a reminder to call Sam at six pm", "call Sam", "2026-12-27T18:00"),
            ("remind me to stretch in half an hour", "stretch", "2026-12-27T18:00"),
            ("remind me in an hour to call Sam", "call Sam", "2026-12-27T18:30"),
            ("remind me to go to bed at 11pm", "go to bed", "2026-12-27T23:00"),
            ("remind me to renew it tomorrow at 12am", "renew it", "2026-12-28T00:00"),
            ("remind me to call Sam at 5pm tomorrow", "call Sam", "2026-12-28T17:00"),
            ("remind me to call Sam at 6pm today", "call Sam", "2026-12-27T18:00"),
            (
                "remind me to buy Friday's cake tomorrow at 9am", "buy Friday's cake",
                "2026-12-28T09:00",
            ),
            ("remind me to call Sam at 18:15", "call Sam", "2026-12-27T18:15"),
            ("don't forget to call mom at 9 pm", "call mom", "2026-12-27T21:00"),
            ("remember to call mom at 6 pm", "call mom", "2026-12-27T18:00"),
            ("do not forget to call mom at 9 pm", "call mom", "2026-12-27T21:00"),
            ("remind me at 6 pm to look at 20 photos", "look at 20 photos", "2026-12-27T18:00"),
            (
                "remind me in 5 minutes to take medicine 30 minutes before food",
                "take medicine 30 minutes before food", "2026-12-27T17:35",
            ),
            ("remind me to eat in 2 hours 30 minutes", "eat", "2026-12-27T20:00"),
            ("set a timer for 1 hour and 30 minutes", "Timer", "2026-12-27T19:00"),
            ("remind me to eat after 10 minutes", "eat", "2026-12-27T17:40"),
        ] {
            let at = format!("{at}:00[America/New_York]").parse().expect("a valid time");
            assert_eq!(parse(text, &now()), Intent::Remind { text: what.into(), at }, "{text}");
        }
    }

    #[test]
    fn a_doubtful_reminder_asks_first() {
        for (text, what, at) in [
            ("remind me at 5:30 to call Sam at 6 pm", "at 5:30 to call Sam", "2026-12-27T18:00"),
            ("remind me at 5 to call Sam at 6 pm", "at 5 to call Sam", "2026-12-27T18:00"),
            ("remind me before my flight at 6 pm", "before my flight", "2026-12-27T18:00"),
            (
                "remind me to buy 2 cakes on the way at 6pm", "buy 2 cakes on the way",
                "2026-12-27T18:00",
            ),
            (
                "remind me to pay rent twenty fifth at 6 pm", "pay rent twenty fifth",
                "2026-12-27T18:00",
            ),
            (
                "remind me to pay rent on Twenty-Five at 9 am", "pay rent on Twenty-Five",
                "2026-12-28T09:00",
            ),
            ("remind me at 9:15 am to stand up", "stand up", "2026-12-28T09:15"),
            ("remind me at 6 pm to join the 7 pm call", "join the 7 pm call", "2026-12-27T18:00"),
            ("remind me to eat at noon", "eat", "2026-12-28T12:00"),
            (
                "remind me at 9 am to pay rent twenty fifth", "pay rent twenty fifth",
                "2026-12-28T09:00",
            ),
            ("remind me at 9 am to pay rent by the 25", "pay rent by the 25", "2026-12-28T09:00"),
            ("remind me at 9 am to open gifts on xmas", "open gifts on xmas", "2026-12-28T09:00"),
            ("remind me at 9 am to call mom on Eid", "call mom on Eid", "2026-12-28T09:00"),
            ("remind me at 9 am to take pills mornings", "take pills mornings", "2026-12-28T09:00"),
            ("remind me to call mom on payday at 9 am", "call mom on payday", "2026-12-28T09:00"),
            ("remind me at 6 pm to take pills mornings", "take pills mornings", "2026-12-27T18:00"),
            ("remind me to pay rent on 25.12 at 9am", "pay rent on 25.12", "2026-12-28T09:00"),
            ("remind me to call Xmas morning at 9 am", "call Xmas morning", "2026-12-28T09:00"),
            (
                "remind me to water plants on alternate evenings at 6 pm",
                "water plants on alternate evenings", "2026-12-27T18:00",
            ),
            (
                "remind me at 6 pm to take medicine till the 25", "take medicine till the 25",
                "2026-12-27T18:00",
            ),
            (
                "remind me a few minutes before the call at 6 pm", "a few minutes before the call",
                "2026-12-27T18:00",
            ),
        ] {
            let at: Zoned = format!("{at}:00[America/New_York]").parse().expect("a time");
            let at = at.timestamp().as_millisecond();
            let expected = Intent::Act(Action::Remind { text: what.into(), at });
            assert_eq!(parse(text, &now()), expected, "{text}");
            assert!(Action::Remind { text: what.into(), at }.needs_approval());
        }
    }

    #[test]
    fn an_unclear_reminder_asks_when() {
        for text in [
            "remind me to pay rent on the 25 at 9am", "remind me to pay rent on 25 at 9am",
            "remind me to pay rent on the thirty first at 9am", "remind me to pay on 30 at 6 pm",
            "remember to call mom", "remind me tomorrow to call Sam", "remind me at 6 to call mom",
            "remind me to eat",
            // The clock says Sunday, 5:30 pm.
            "remind me to call Sam on Friday at 6pm", "remind me friday to call Sam at 6pm",
            "remind me to pay rent next week at 9am", "remind me to pay rent on the 5th at 9am",
            "remind me to pay rent on 1/5 at 9am", "remind me to call Sam in 2 days at 6pm",
            "remind me to take my pills every day at 9am", "remind me tomorrow to call Sam at 6pm",
            "remind me to call Sam the day after tomorrow at 9am",
            "remind me to swim on mondays at 6pm", "remind me to pay rent on the fifth at 6pm",
            "remind me to pay rent on 2026-12-30 at 6pm", "remind me to pay rent on 12-30 at 6pm",
            "remind me to call Sam tmr at 6pm", "remind me to stretch every day in 5 minutes",
            "remind me on Friday to call Sam in 20 minutes",
            "remind me to stretch every day tomorrow at 9am",
            "remind me to call Sam this evening at 5pm", "remind me to call Sam at 5pm today",
            "remind me to call Sam today at 5pm", "remind me 10 minutes before the show at 6 pm",
            "remind me to call Sam at 5 pm and at 9 pm",
            "remind me to call Sam at 18:30 and at 9 pm",
            "remind me to take medicine 9 am and at 9 pm", "remind me to eat at 5 or at 6 pm",
            "remind me to eat at 5, at 6 pm", "remind me to eat at 5 then at 6 pm",
            "remind me to eat at 5 o'clock and at 6 pm",
            "remind me to call Sam at noon and at 8 pm", "remind me to call Sam at 5 and at 6 pm",
            "remind me to call Sam at 7 pm, at 9 pm", "remind me to eat in an hour and at 9 pm",
            "remind me to eat in 10 minutes and in 20 minutes",
            "remind me to call Sam on New Year's Eve at 6 pm",
        ] {
            let Intent::Say(reply) = parse(text, &now()) else { panic!("{text}") };
            assert!(reply.starts_with("When"), "{text}");
        }
    }

    #[test]
    fn a_suggested_command_is_read_strictly() {
        let read = |command: &str, heard: &str| from_command(command, heard, &now());
        let act = |action| Some(Intent::Act(action));
        assert_eq!(read("open Chrome", "get chrome going"), act(Action::Open("Chrome".into())));
        assert_eq!(read("close Excel window", "shut it"), act(Action::Close("Excel".into())));
        assert_eq!(read("switch to Word", "word please"), act(Action::Show("Word".into())));
        assert_eq!(read("volume 60", "around sixty"), act(Action::Volume(Volume::Set(60))));
        assert_eq!(read("volume 600", "louder"), None);
        assert_eq!(
            read("press Reload in Chrome", "give chrome a reload"),
            act(Action::Press { control: "Reload".into(), app: "Chrome".into() })
        );
        assert_eq!(
            read("scroll down in Excel sheet", "further down the excel sheet"),
            act(Action::Scroll { app: "Excel".into(), down: true })
        );
        let typed = |text: &str| {
            let app = "Notepad".into();
            act(Action::Enter { text: text.into(), field: String::new(), app })
        };
        assert_eq!(
            read("type in Notepad: hello ravi", "put Hello Ravi into notepad"),
            typed("Hello Ravi")
        );
        for (command, heard) in [
            ("press Save in Word", "word mein save na dabana"),
            ("press Save in Word", "वर्ड में सेव न दबाना"),
            ("press Save in Word", "వర్డ్‌లో సేవ్ నొక్కొద్దు"),
            ("press Save in Word", "వర్డ్‌లో సేవ్ నొక్కద్దు"),
            ("scroll down in Chrome", "క్రోమ్‌లో కిందకి స్క్రోల్ చేయొద్దు"),
            ("scroll down in Chrome", "please stop scrolling chrome"),
            ("press Save in Word", "you shouldn\u{2019}t press save in word"),
            ("press Send in Outlook", "cancel the send in outlook"),
            ("press Save in Word", "I didn't press save in word"),
            ("type in Notepad: hello", "notepad mein hello na likhna"),
            ("type in Notepad: the meeting is", "put the meeting is cancelled into notepad"),
        ] {
            assert_eq!(read(command, heard), None, "{heard}");
        }
        assert!(read("press Stop in VLC", "hit the stop button in vlc").is_some());
        assert_eq!(
            read(
                "type in Notepad: the meeting is cancelled",
                "put the meeting is cancelled into notepad"
            ),
            typed("the meeting is cancelled")
        );
        assert_eq!(read("type in Notepad: Dear sir", "write a letter in notepad"), None);
        assert_eq!(read("type in Notepad: ", "write in notepad"), None);
        assert_eq!(read("press Save", "hit save"), None, "in which app?");
        assert_eq!(read("press Send in Outlook", "don't hit send in outlook"), None);
        assert_eq!(read("open Chrome", "whatever, don't open chrome"), None);
        assert_eq!(read("none", "I love you"), None);
        assert_eq!(read("format disk", "x"), None);
        assert_eq!(read("", ""), None);
        assert_eq!(
            read("remember: a car", "my car is on level 4, keep it in mind"),
            act(Action::Remember("my car is on level 4, keep it in mind".into())),
            "the person's own words are kept"
        );
        assert_eq!(
            read("search x", "biryani recipe wanted"),
            act(Action::Suggested(Box::new(Action::Search("biryani recipe wanted".into()))))
        );
        for (command, heard) in [
            ("search x", "never mind looking up divorce lawyers"),
            ("remember: x", "don't save that I was late"),
            ("open Chrome", "chrome teravaku"),
            ("open Chrome", "chrome open cheyyaku"),
            ("open Chrome", "క్రోమ్ తెరవకు"),
            ("open Chrome", "chrome kholna mat"),
            ("open Chrome", "chrome teravaku please"),
            ("open Chrome", "chrome open cheyakandi"),
            ("open Chrome", "Mat kholo Chrome"),
            ("open Chrome", "Chrome teravaku babu"),
            ("open Chrome", "క్రోమ్ తెరవకు బాబు"),
            ("open Chrome", "chrome ni teravakandi sir"),
            ("open Chrome", "Chrome teravoddhu"),
            ("open Chrome", "chrome open cheyakura"),
            ("open Chrome", "please avoid opening chrome"),
            ("open Chrome", "मुझे क्रोम नहीं चाहिए"),
        ] {
            assert_eq!(read(command, heard), None, "{heard}");
        }
        for (command, heard) in [
            ("remember: x", "my car is parked on level 4, don't forget"),
            ("remind in 15 minutes: oven", "in 15 minutes I check the oven, don't let me forget"),
            ("remind today 8:00 pm: maa", "8 baje maa ko call karna hai, bhoolna mat"),
            ("remind today 8:00 pm: x", "రాత్రి 8 గంటలకు అమ్మకి ఫోన్ చేయాలి మర్చిపోకు"),
            ("open Chrome", "chrome kavali naaku"),
            ("search x", "what is a mat made of"),
            ("mute", "mute button nokku"),
            ("mute", "మ్యూట్ నొక్కు"),
            ("search x", "biryani recipe వెతుకు"),
        ] {
            assert!(read(command, heard).is_some(), "{heard}");
        }
        // The model named the wrong one, or nobody named one.
        let ask = |assistant| {
            let ask = Action::Ask { assistant, question: "a haiku".into() };
            act(Action::Suggested(Box::new(ask)))
        };
        assert_eq!(
            read("claude: a haiku", "get ChatGPT to write a haiku"),
            ask(Assistant::ChatGpt)
        );
        assert_eq!(read("claude: a haiku", "write a haiku"), None);
        for (command, at) in [
            ("remind in 45 minutes: tea", "2026-12-27T18:15"),
            ("remind today 9:00 pm: tea", "2026-12-27T21:00"),
            ("remind today 7:30 am: tea", "2026-12-28T07:30"),
            ("remind tomorrow 12:00 pm: tea", "2026-12-28T12:00"),
        ] {
            let at: Zoned = format!("{at}:00[America/New_York]").parse().expect("a time");
            let at = at.timestamp().as_millisecond();
            let expected = act(Action::Remind { text: "tea".into(), at });
            assert_eq!(read(command, "tea later"), expected, "{command}");
        }
        assert_eq!(read("remind in 0 minutes: tea", "x"), None);
        assert_eq!(read("remind yesterday 9:00 pm: tea", "x"), None);
    }

    #[test]
    fn only_an_implied_search_may_be_a_request() {
        for (text, expected) in [
            ("could anyone see that chrome closes?", true),
            ("is it possible to have chrome", true),
            ("who won the match?", false),
            ("what is recursion", false),
            ("search for could it be", false),
            ("open Chrome", false),
        ] {
            assert_eq!(may_be_a_request(text, &parse(text, &now())), expected, "{text}");
        }
    }

    #[test]
    fn repeated_words_do_not_nest() {
        let _ = parse(&"please don't ".repeat(4_000), &now());
    }

    proptest! {
        #[test]
        fn never_panics(text in "\\PC{0,120}") {
            let _ = parse(&text, &now());
            let _ = from_command(&text, &text, &now());
        }
        #[test]
        fn never_panics_after_a_command_word(
            head in "(remind me |use |ask |volume |open |hey |remember |remind me to x (in|at) )",
            tail in "\\PC{0,40}",
        ) {
            let _ = parse(&format!("{head}{tail}"), &now());
        }
    }

    #[test]
    fn telugu_refusals_differ_from_to() {
        let now = Zoned::now();
        let quieter = "వాల్యూమ్ 20కు తగ్గించు";
        let found = from_command("volume 20", quieter, &now);
        assert_eq!(found, Some(Intent::Act(Action::Volume(Volume::Set(20)))));
        for heard in [
            "volume ni 50 varaku penchu", "వాల్యూమ్ 50 వరకు పెంచు", "వాల్యూమ్ 20 కు తగ్గించు",
            "క్రోమ్\u{200c}కు మారు", "క్రోమ్కు మారు", "పిల్లలకు క్రోమ్ కావాలి", "pillalaku chrome kavali",
            "క్రోమ్ మీద నొక్కండి",
        ] {
            assert!(from_command("open Chrome", heard, &now).is_some(), "{heard}");
        }
        for heard in [
            "chrome teravaku", "chrome teravaku ra babu please", "chrome teravaddhu",
            "chrome open cheyyavaddhu", "chrome open cheyyodhu", "క్రోమ్ తెరవకు", "క్రోమ్ తెరవకండి",
            "chrome open cheyyaku ippudu nenu pani lo unnanu", "క్రోమ్ ఓపెన్ చేయకురా",
        ] {
            assert_eq!(from_command("open Chrome", heard, &now), None, "{heard}");
        }
    }
}
