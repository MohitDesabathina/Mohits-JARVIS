//! The same task done by a larger model at NVIDIA. Only the words of a request go there,
//! with the fixed instructions, and never anything from the screen, a file or the memory.

use std::io::Read as _;
use std::sync::mpsc::{RecvTimeoutError, sync_channel};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig};

use crate::PROMPT;

const ADDRESS: &str = "https://integrate.api.nvidia.com/v1/chat/completions";
const MODEL: &str = "qwen/qwen4-35b-a3b";
/// It usually answers within a second. After this, the model on the computer is quicker.
const PATIENCE: Duration = Duration::from_secs(5);
/// After a failure it isn't asked for a while, so that not every request waits for it.
const PAUSE: Duration = Duration::from_secs(60);
const LONGEST_REPLY: u64 = 100_000;
/// In characters. A command is one short line.
/// In characters. A longer text is more likely a letter or a note than a request.
const LONGEST_REQUEST: usize = 300;
const LONGEST_COMMAND: usize = 300;

/// How the last request went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    NoKey,
    Ready,
    /// It failed just now and is left alone for a moment.
    Resting,
    /// NVIDIA doesn't accept the key.
    Refused,
}

#[derive(Default)]
struct Inner {
    key: Option<String>,
    is_refused: bool,
    rests_until: Option<Instant>,
}

pub struct Online {
    address: String,
    patience: Duration,
    inner: Mutex<Inner>,
}

enum Failure {
    /// The key is wrong, or was deleted.
    Refused,
    Other,
}

impl Online {
    pub fn new(key: Option<String>) -> Self {
        Self::at(ADDRESS.into(), PATIENCE, key)
    }

    fn at(address: String, patience: Duration, key: Option<String>) -> Self {
        let inner = Mutex::new(Inner { key, ..Inner::default() });
        Self { address, patience, inner }
    }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn set_key(&self, key: Option<String>) {
        *self.inner() = Inner { key, ..Inner::default() };
    }

    pub fn state(&self) -> State {
        let inner = self.inner();
        match inner.key {
            None => State::NoKey,
            Some(_) if inner.is_refused => State::Refused,
            Some(_) if inner.rests_until.is_some_and(|until| Instant::now() < until) => {
                State::Resting
            }
            Some(_) => State::Ready,
        }
    }

    /// One line for `jarvis_core::intent::from_command`, or `None` if it can't help now, for
    /// whatever reason: the model on the computer is asked instead.
    pub fn command(&self, text: &str, stopped: &dyn Fn() -> bool) -> Option<String> {
        if self.state() != State::Ready || stopped() || is_private(text) {
            return None;
        }
        let key = self.inner().key.clone()?;
        let (give, answer) = sync_channel(1);
        let (address, body, patience) = (self.address.clone(), body(text), self.patience);
        let authorization = format!("Bearer {key}");
        // A request can't be interrupted, so it has its own thread, which ends in time.
        thread::spawn(move || {
            let _ = give.send(ask(&address, &authorization, &body, patience)); // Or nobody waits.
        });
        let start = Instant::now();
        let answer = loop {
            match answer.recv_timeout(Duration::from_millis(50)) {
                Ok(answer) => break answer,
                Err(RecvTimeoutError::Timeout) if stopped() => return None,
                Err(RecvTimeoutError::Timeout) if start.elapsed() < patience => {}
                Err(_) => break Err(Failure::Other),
            }
        };
        let failure = match answer {
            Ok(line) => return Some(line),
            Err(failure) => failure,
        };
        let mut inner = self.inner();
        if inner.key.as_ref() == Some(&key) {
            inner.is_refused = matches!(failure, Failure::Refused);
            inner.rests_until = Some(Instant::now() + PAUSE);
        }
        None
    }
}

/// Secrets, and what a person wants remembered, which is often about them or their family.
/// NVIDIA's terms allow no personal information either. This catches common words, not all.
fn is_private(text: &str) -> bool {
    const PARTS: [&str; 49] = [
        "password", "passwd", "passcode", "passphrase", "aadhaar", "api key", "account number",
        "nvapi-", "remind", "remember", "forget", "wake me", "alarm", "appointment", "doctor",
        "medicine", "hospital", "salary", "yaad", "bhool", "bhul", "utha dena", "dawai", "gurthu",
        "gurtu", "marchi", "mandulu", "पासवर्ड", "पिन", "ओटीपी", "याद", "रिमाइंड", "भूल", "उठा देना",
        "दवा", "डॉक्टर", "अलार्म", "वेतन", "పాస్వర్డ్", "పిన్", "ఓటీపీ", "గుర్తు", "రిమైండ్", "మర్చి", "మరచి",
        "మందులు", "డాక్టర్", "అలారం", "జీతం",
    ];
    const WORDS: [&str; 6] = ["pin", "otp", "cvv", "ssn", "token", "secret"];
    // Without the joiner that some keyboards put into the Telugu word.
    let text = text.to_lowercase().replace('\u{200c}', "");
    let digits = text.chars().filter(|c| c.is_numeric()).count();
    digits >= 8
        || text.chars().count() > LONGEST_REQUEST
        || PARTS.iter().any(|part| text.contains(part))
        || text
            .split(|c: char| c.is_whitespace() || c.is_ascii_punctuation())
            .any(|word| WORDS.contains(&word.strip_suffix('s').unwrap_or(word)))
}

fn body(text: &str) -> String {
    json!({
        "model": MODEL,
        "temperature": 0,
        "max_tokens": 80,
        // Otherwise it can spend all of them on thinking.
        "chat_template_kwargs": { "enable_thinking": false },
        "messages": [
            {
                "role": "system",
                "content": format!("{PROMPT}\nReply with the command alone, on one line."),
            },
            { "role": "user", "content": format!("{text} =>") },
        ],
    })
    .to_string()
}

fn ask(address: &str, key: &str, body: &str, patience: Duration) -> Result<String, Failure> {
    let tls = TlsConfig::builder().root_certs(RootCerts::PlatformVerifier).build();
    let agent: Agent = Agent::config_builder()
        .tls_config(tls)
        .timeout_global(Some(patience))
        .max_redirects(0) // The key goes to this address only.
        .build()
        .into();
    let reply = agent
        .post(address)
        .header("Authorization", key)
        .header("Content-Type", "application/json")
        .send(body);
    let reply = reply.map_err(|error| match error {
        ureq::Error::StatusCode(401 | 403) => Failure::Refused,
        _ => Failure::Other,
    })?;
    if reply.status() != 200 {
        return Err(Failure::Other);
    }
    let mut text = String::new();
    let mut reader = reply.into_body().into_reader().take(LONGEST_REPLY);
    reader.read_to_string(&mut text).map_err(|_| Failure::Other)?;
    line(&text).ok_or(Failure::Other)
}

/// The command in a reply. Nothing else in it is looked at.
fn line(reply: &str) -> Option<String> {
    let reply: Value = serde_json::from_str(reply).ok()?;
    let text = reply.pointer("/choices/0/message/content")?.as_str()?;
    let line = text.trim().lines().next()?.trim_matches(['`', '"', '\'', ' ']);
    // "Open Chrome" is as good as "open Chrome".
    let mut rest = line.chars();
    let line = rest.next()?.to_lowercase().chain(rest).collect::<String>();
    (is_command(&line) && line.chars().count() <= LONGEST_COMMAND).then_some(line)
}

/// Whether it has the shape of a command. `grammar.gbnf` holds the model on the computer to
/// that, but not this one, and a chatty answer is better replaced than shown as "unknown".
fn is_command(line: &str) -> bool {
    const WHOLE: [&str; 8] =
        ["list windows", "volume up", "volume down", "mute", "unmute", "time", "date", "none"];
    const STARTS: [&str; 11] = [
        "open ", "close ", "switch to ", "check ", "search ", "chatgpt: ", "claude: ",
        "remember: ", "remind in ", "remind today ", "remind tomorrow ",
    ];
    let level = line.strip_prefix("volume ").and_then(|level| level.parse::<u8>().ok());
    level.is_some_and(|level| level <= 100)
        || WHOLE.contains(&line)
        || STARTS.iter().any(|start| line.starts_with(start))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead as _, BufReader, Write as _};
    use std::net::TcpListener;
    use std::sync::mpsc::{Receiver, channel};

    const GO: &dyn Fn() -> bool = &|| false;

    /// A server that gives each request the next of `replies`, and tells what it was sent.
    fn server(replies: Vec<(u16, String)>) -> (String, Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let address = format!("http://{}/", listener.local_addr().expect("its address"));
        let (tell, seen) = channel();
        thread::spawn(move || {
            for (status, reply) in replies {
                let (stream, _) = listener.accept().expect("a request");
                let mut reader = BufReader::new(stream);
                let (mut head, mut length) = (String::new(), 0);
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).expect("a line");
                    let lower = line.to_lowercase();
                    if let Some(value) = lower.strip_prefix("content-length:") {
                        length = value.trim().parse().expect("a length");
                    }
                    head += &line;
                    if line.trim().is_empty() {
                        break;
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).expect("a body");
                let _ = tell.send(head + &String::from_utf8_lossy(&body));
                let mut stream = reader.into_inner();
                let count = reply.len();
                let head = format!("HTTP/1.1 {status} X\r\nContent-Length: {count}\r\n");
                let _ = write!(stream, "{head}Connection: close\r\n\r\n{reply}");
            }
        });
        (address, seen)
    }

    fn says(text: &str) -> String {
        json!({ "choices": [{ "message": { "content": text } }] }).to_string()
    }

    fn at(address: String) -> Online {
        Online::at(address, Duration::from_secs(2), Some("a key".into()))
    }

    #[test]
    fn it_sends_only_the_request_and_reads_one_line() {
        let (address, seen) = server(vec![(200, says("`Open Chrome`\nand more"))]);
        let online = at(address);
        let words = "chrome konchem open chesi pettu";
        assert_eq!(online.command(words, GO).as_deref(), Some("open Chrome"));
        let sent = seen.recv().expect("a request");
        assert!(sent.to_lowercase().contains("authorization: bearer a key"));
        let body: Value =
            serde_json::from_str(sent.split("\r\n\r\n").nth(1).expect("a body")).expect("JSON");
        assert_eq!(body["messages"].as_array().map(Vec::len), Some(2));
        assert_eq!(body["messages"][1]["content"], format!("{words} =>"));
        assert_eq!(online.state(), State::Ready);
    }

    #[test]
    fn any_failure_rests_it_and_a_refused_key_is_told() {
        for (status, reply, state) in [
            (429, String::new(), State::Resting),
            (500, String::new(), State::Resting),
            (302, String::new(), State::Resting),
            (200, says("  "), State::Resting),
            (200, says("Sure! I can help."), State::Resting),
            (200, says("volume louder"), State::Resting),
            (200, says("remind friday 7:00 pm: tea"), State::Resting),
            (200, says(&format!("search {}", "x".repeat(400))), State::Resting),
            (200, "not JSON".into(), State::Resting),
            (401, String::new(), State::Refused),
            (403, String::new(), State::Refused),
        ] {
            let (address, _seen) = server(vec![(status, reply)]);
            let online = at(address);
            assert_eq!(online.command("hello there", GO), None);
            assert_eq!(online.state(), state, "{status}");
            let start = Instant::now();
            assert_eq!(online.command("hello there", GO), None);
            assert!(start.elapsed() < Duration::from_millis(100), "it isn't asked again");
            online.set_key(Some("another".into()));
            assert_eq!(online.state(), State::Ready);
        }
    }

    #[test]
    fn a_silent_server_and_a_stop_end_in_time() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        listener.set_nonblocking(true).expect("no waiting");
        let address = format!("http://{}/", listener.local_addr().expect("its address"));
        let online = at(address);
        let start = Instant::now();
        assert_eq!(online.command("hello there", &|| true), None);
        assert!(start.elapsed() < Duration::from_secs(1));
        assert!(listener.accept().is_err(), "nothing is sent after a stop");
        assert_eq!(online.state(), State::Ready, "a stop is no failure");
        assert_eq!(online.command("hello there", GO), None);
        assert!(start.elapsed() < Duration::from_secs(4));
        assert_eq!(online.state(), State::Resting);
    }

    #[test]
    fn private_words_stay_here() {
        for text in [
            "my PIN is 4321",
            "remember my Passwords",
            "card 4111 1111 1111",
            "मेरा पासवर्ड याद रखो",
            "నా పాస్\u{200c}వర్డ్ గుర్తుపెట్టుకో",
            "use nvapi-abc",
            "don't let me forget to call Mom at 7",
            "my passwd is hunter2",
            "मेरा कार्ड ४१११ ११११",
            "mujhe kal doctor ke paas jaana hai, bhoolna mat",
            "అమ్మకి ఫోన్ చేయాలి మర్చిపోకు",
            "मुझे दवा याद दिलाना",
            "అమ్మ పుట్టినరోజు గుర్తుపెట్టుకో",
        ] {
            assert!(is_private(text), "{text}");
        }
        assert!(!is_private("spin the wheel at 6 30 pm"));
        assert_eq!(Online::new(None).command("hello there", GO), None);
        assert_eq!(Online::new(None).state(), State::NoKey);
    }

    /// Needs the internet and a key: `JARVIS_NVIDIA_KEY=... cargo test -- --ignored`.
    #[test]
    #[ignore = "needs a key"]
    fn the_real_service_answers() {
        let online = Online::new(std::env::var("JARVIS_NVIDIA_KEY").ok());
        let line = online.command("could you get chrome going for me", GO);
        assert_eq!(line.as_deref().map(str::to_lowercase).as_deref(), Some("open chrome"));
        let wrong = Online::new(Some("nvapi-made-up".into()));
        assert_eq!(wrong.command("could you get chrome going for me", GO), None);
        assert_eq!(wrong.state(), State::Refused);
    }
}
