//! Claude and ChatGPT, through the official `claude` and `codex` tools.
//!
//! The user signs in to each tool themselves. JARVIS never reads, stores or
//! passes on a credential: it runs the unmodified tool, checks that the tool
//! reports a subscription sign-in, and refuses to call it otherwise. The tools'
//! own abilities are off, except web search for research, so an answer is text
//! and nothing else.

use std::time::Duration;

use serde_json::Value;

use crate::process::{self, Failure, Output};

const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    NotInstalled,
    SignIn,
    UsageLimit,
    Transient,
    Timeout,
    BadOutput,
    Rejected,
    Stopped,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::NotInstalled => "not_installed",
            Self::SignIn => "sign_in",
            Self::UsageLimit => "usage_limit",
            Self::Transient => "transient",
            Self::Timeout => "timeout",
            Self::BadOutput => "bad_output",
            Self::Rejected => "rejected",
            Self::Stopped => "stopped",
        }
    }
}

#[derive(Debug)]
pub struct ProviderError {
    pub kind: Kind,
    pub message: String,
}

fn fail<T>(kind: Kind, message: impl Into<String>) -> Result<T, ProviderError> {
    Err(ProviderError { kind, message: message.into() })
}

pub type Stop<'a> = &'a dyn Fn() -> bool;

/// Contract: calls return within their timeout, and soon after `stop` turns true.
pub trait Assistant: Send + Sync {
    /// The name used in the store and for the executable.
    fn name(&self) -> &'static str;
    /// Confirms a subscription sign-in. Uses no allowance.
    fn check_sign_in(&self, stop: Stop<'_>) -> Result<(), ProviderError>;
    fn ask(
        &self,
        prompt: &str,
        research: bool,
        timeout: Duration,
        stop: Stop<'_>,
    ) -> Result<String, ProviderError>;
}

fn run(
    name: &str,
    arguments: &[&str],
    input: &str,
    timeout: Duration,
    stop: Stop<'_>,
) -> Result<Output, ProviderError> {
    let Some(program) = process::find(name) else {
        return fail(Kind::NotInstalled, format!("the {name} tool isn't installed"));
    };
    process::run(&program, arguments, input, timeout, stop).or_else(|failure| match failure {
        Failure::Start(error) => fail(Kind::NotInstalled, format!("it didn't start: {error}")),
        Failure::Stopped => fail(Kind::Stopped, "stopped"),
        Failure::TimedOut => {
            fail(Kind::Timeout, format!("no answer in {} seconds", timeout.as_secs()))
        }
        Failure::TooMuchOutput => fail(Kind::BadOutput, "it produced too much output"),
    })
}

fn classify<T>(message: &str, status: Option<u64>) -> Result<T, ProviderError> {
    let words = message.split_whitespace().collect::<Vec<_>>().join(" ");
    let text: String = words.chars().take(300).collect();
    let lower = text.to_lowercase();
    let has = |phrases: &[&str]| phrases.iter().any(|phrase| lower.contains(phrase));
    let kind =
        if has(&["usage limit", "usage credits", "out of credits", "credit balance", "quota"])
            || (lower.contains("hit your") && lower.contains("limit"))
        {
            Kind::UsageLimit
        } else if matches!(status, Some(401 | 403))
            || has(&[
                "not logged in",
                "signed in",
                "authentication",
                "unauthorized",
                "/login",
                "sign in again",
                "invalid api key",
            ])
        {
            Kind::SignIn
        } else if status.is_some_and(|code| code == 429 || code >= 500)
            || has(&[
                "overloaded",
                "high load",
                "high demand",
                "temporarily",
                "rate limit",
                "too many requests",
                "timed out",
                "timeout",
                "connection",
                "network",
                "disconnected",
                "internal server error",
            ])
        {
            Kind::Transient
        } else {
            Kind::Rejected
        };
    fail(kind, if text.is_empty() { "it failed without a message".into() } else { text })
}

pub struct Claude;

fn read_claude(output: &Output) -> Result<String, ProviderError> {
    let Ok(data) = serde_json::from_str::<Value>(&output.stdout) else {
        if output.success {
            return fail(Kind::BadOutput, "its answer wasn't in the expected format");
        }
        return classify(&format!("{} {}", output.stderr, output.stdout), None);
    };
    let result = data["result"].as_str().unwrap_or_default();
    if data["is_error"] != Value::Bool(false) || !output.success {
        return classify(result, data["api_error_status"].as_u64());
    }
    if result.trim().is_empty() {
        return fail(Kind::BadOutput, "its answer was empty");
    }
    Ok(result.to_string())
}

fn read_claude_sign_in(output: &Output) -> Result<(), ProviderError> {
    let data: Value = serde_json::from_str(&output.stdout).unwrap_or_default();
    match data["loggedIn"].as_bool() {
        None => return fail(Kind::SignIn, "it didn't report how it is signed in"),
        Some(false) => return fail(Kind::SignIn, "not signed in. Run `claude auth login`"),
        Some(true) => {}
    }
    if data["authMethod"] != "claude.ai" || data["apiProvider"] != "firstParty" {
        let method: String =
            data["authMethod"].as_str().unwrap_or("unknown").chars().take(40).collect();
        return fail(
            Kind::SignIn,
            format!(
                "it uses \"{method}\" instead of a Claude subscription, which could cost money"
            ),
        );
    }
    Ok(())
}

impl Assistant for Claude {
    fn name(&self) -> &'static str {
        "claude"
    }

    fn check_sign_in(&self, stop: Stop<'_>) -> Result<(), ProviderError> {
        let arguments = ["auth", "status", "--json"];
        read_claude_sign_in(&run("claude", &arguments, "", SIGN_IN_TIMEOUT, stop)?)
    }

    fn ask(
        &self,
        prompt: &str,
        research: bool,
        timeout: Duration,
        stop: Stop<'_>,
    ) -> Result<String, ProviderError> {
        let mut arguments = vec![
            "-p",
            "--output-format",
            "json",
            "--restricted",
            "--safe-mode",
            "--strict-mcp-config",
            "--no-session-persistence",
            "--permission-prompts",
            "none",
        ];
        if research {
            arguments.extend(["--tools", "WebSearch", "--allowedTools", "WebSearch"]);
        } else {
            arguments.extend(["--tools", ""]);
        }
        read_claude(&run("claude", &arguments, prompt, timeout, stop)?)
    }
}

pub struct Codex;

fn read_codex(output: &Output) -> Result<String, ProviderError> {
    let (mut answer, mut completed, mut failure) = (String::new(), false, String::new());
    for line in output.stdout.lines() {
        let Ok(event) = serde_json::from_str::<Value>(line) else { continue };
        match event["type"].as_str() {
            Some("turn.completed") => completed = true,
            Some("turn.failed") => {
                failure = event["error"]["message"].as_str().unwrap_or("the turn failed").into();
            }
            Some("error") if failure.is_empty() => {
                failure = event["message"].as_str().unwrap_or_default().into();
            }
            Some("item.completed") if event["item"]["type"] == "agent_message" => {
                answer = event["item"]["text"].as_str().unwrap_or_default().into();
            }
            _ => {}
        }
    }
    if completed && output.success {
        if answer.trim().is_empty() {
            return fail(Kind::BadOutput, "its answer was empty");
        }
        return Ok(answer);
    }
    if failure.is_empty() && output.success {
        return fail(Kind::BadOutput, "it stopped before it finished");
    }
    if failure.is_empty() {
        // The tool prints warnings first and the error last.
        let error = output.stderr.lines().rfind(|line| !line.trim().is_empty());
        failure = error.unwrap_or_default().into();
    }
    classify(&failure, None)
}

fn read_codex_sign_in(output: &Output) -> Result<(), ProviderError> {
    let mut lines = output.stdout.lines().chain(output.stderr.lines()).map(str::trim);
    match lines.find(|line| line.starts_with("Logged in")) {
        Some(line) if line.starts_with("Logged in using ChatGPT") => Ok(()),
        Some(_) => {
            fail(Kind::SignIn, "it isn't using your ChatGPT subscription, which could cost money")
        }
        None => fail(Kind::SignIn, "not signed in. Run `codex login`"),
    }
}

impl Assistant for Codex {
    fn name(&self) -> &'static str {
        "codex"
    }

    fn check_sign_in(&self, stop: Stop<'_>) -> Result<(), ProviderError> {
        read_codex_sign_in(&run("codex", &["login", "status"], "", SIGN_IN_TIMEOUT, stop)?)
    }

    fn ask(
        &self,
        prompt: &str,
        research: bool,
        timeout: Duration,
        stop: Stop<'_>,
    ) -> Result<String, ProviderError> {
        let mut arguments = vec![
            "exec",
            "--json",
            "--sandbox",
            "read-only",
            "--skip-git-repo-check",
            "--ephemeral",
            "--ignore-user-config",
            "--ignore-rules",
            "--no-subagents",
            "--color",
            "never",
            "--web-search",
            if research { "live" } else { "disabled" },
        ];
        for feature in [
            "shell_tool",
            "unified_exec",
            "apps",
            "plugins",
            "hooks",
            "browser_use",
            "computer_use",
            "image_generation",
        ] {
            arguments.extend(["--disable", feature]);
        }
        arguments.push("-");
        read_codex(&run("codex", &arguments, prompt, timeout, stop)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn output(success: bool, stdout: &str, stderr: &str) -> Output {
        Output { success, stdout: stdout.into(), stderr: stderr.into() }
    }

    fn kind<T>(result: Result<T, ProviderError>) -> Option<Kind> {
        result.err().map(|error| error.kind)
    }

    #[test]
    fn claude_answers_and_failures() {
        let read = |text: &str| read_claude(&output(true, text, ""));
        assert_eq!(read(r#"{"is_error":false,"result":"Hi"}"#).expect("an answer"), "Hi");
        for (text, expected) in [
            // From claude 2.1.358 with nobody signed in; the exit code is a failure too.
            (
                r#"{"is_error":true,"subtype":"success","api_error_status":null,"result":"Not logged in · Please run /login"}"#,
                Kind::SignIn,
            ),
            (
                r#"{"is_error":true,"result":"You've hit your session limit · resets 3pm"}"#,
                Kind::UsageLimit,
            ),
            (
                r#"{"is_error":true,"api_error_status":429,"result":"Request rejected (429)"}"#,
                Kind::Transient,
            ),
            (
                r#"{"is_error":true,"api_error_status":400,"result":"Prompt is too long"}"#,
                Kind::Rejected,
            ),
            (r#"{"is_error":false,"result":""}"#, Kind::BadOutput),
            (r#"{"result":"no error field"}"#, Kind::Rejected),
            ("plain text", Kind::BadOutput),
        ] {
            assert_eq!(kind(read(text)), Some(expected), "{text}");
        }
    }

    #[test]
    fn codex_answers_and_failures() {
        let good = "{\"type\":\"thread.started\"}\nnoise\n\
            {\"type\":\"item.completed\",\"item\":{\"type\":\"agent_message\",\"text\":\"Hi\"}}\n\
            {\"type\":\"turn.completed\"}";
        assert_eq!(read_codex(&output(true, good, "")).expect("an answer"), "Hi");
        let cut_short = good.replace("turn.completed", "turn.other");
        assert_eq!(kind(read_codex(&output(true, &cut_short, ""))), Some(Kind::BadOutput));
        let limit = r#"{"type":"turn.failed","error":{"message":"You've hit your usage limit."}}"#;
        assert_eq!(kind(read_codex(&output(false, limit, ""))), Some(Kind::UsageLimit));
        // From codex-cli 0.180.0 with nobody signed in.
        let stderr = "WARNING: proceeding, even though we could not create PATH aliases\n\
            Error: Not logged in. Run `codex login` or set CODEX_API_KEY.";
        let error = read_codex(&output(false, "", stderr)).expect_err("a failure");
        assert_eq!(error.kind, Kind::SignIn);
        assert!(error.message.starts_with("Error: Not logged in"));
    }

    #[test]
    fn only_a_subscription_sign_in_is_accepted() {
        let claude = |text: &str| read_claude_sign_in(&output(true, text, "")).is_ok();
        assert!(claude(r#"{"loggedIn":true,"authMethod":"claude.ai","apiProvider":"firstParty"}"#));
        for text in [
            r#"{"loggedIn":true,"authMethod":"api_key","apiProvider":"firstParty"}"#,
            r#"{"loggedIn":true,"authMethod":"claude.ai","apiProvider":"bedrock"}"#,
            r#"{"loggedIn":true}"#,
            r#"{"loggedIn":false,"authMethod":"none"}"#,
            "",
        ] {
            assert!(!claude(text), "{text}");
        }
        let codex = |text: &str| read_codex_sign_in(&output(true, "", text)).is_ok();
        assert!(codex("WARNING: something\nLogged in using ChatGPT"));
        assert!(!codex("Logged in using an API key - sk-***"));
        assert!(!codex("Not logged in"));
    }

    proptest! {
        #[test]
        fn no_output_panics_a_reader(success: bool, stdout in "\\PC{0,200}", stderr in "\\PC{0,200}") {
            let output = output(success, &stdout, &stderr);
            let _ = (read_claude(&output), read_codex(&output));
            prop_assert!(read_claude_sign_in(&output).is_err());
        }
    }
}
