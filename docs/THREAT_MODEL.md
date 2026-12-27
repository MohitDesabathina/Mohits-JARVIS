# Threat model

**Protects:** Mohit's files, accounts, private text, money and control of the
computer. **Trusts:** Mohit, the operating system, and the official `claude` and
`codex` tools. **Does not trust:** AI answers, web pages, window titles, tool
output, or files in the current folder. Malware already running as Mohit is out
of scope: it can do anything JARVIS can.

| Threat | Control | Tested |
| --- | --- | --- |
| An answer or web page tells JARVIS to act | Answers are only displayed; no path leads to `Desktop::run` | `an_answer_cannot_start_an_action` |
| A web page misleads the AI during research | The tool has web search only: no files, shell or JARVIS data beyond the prompt | Flags only |
| Research leaks memories through a search | Research sends only the question, without memories or earlier messages | `research_sends_only_the_question` |
| Script or tracking in an answer | No raw HTML, no images, https links only, strict content security policy | `an answer can't run script…` |
| Paid API use | API-key variables removed; a non-subscription sign-in is refused. Remaining risk: paid extra usage turned on in the account, which only Mohit can turn off | `only_a_subscription_sign_in_is_accepted` |
| Runaway use | Daily limit counted before each call, bounded retries, circuit breaker | `calls_need_permission…`, `a_brief_fault…` |
| A planted program runs | Only absolute PATH folders are searched, never the current one | By reading |
| Command injection | No shell; prompts go to standard input | By reading |
| An approval is reused or altered | The stored action runs, once, within 10 minutes | `an_approval_works_once_and_expires` |
| A secret is saved as a memory | Obvious passwords and keys are refused. This catches common forms, not all | `memories_are_found…` |
| Someone reads the data file | Per-user folder. It is **not encrypted**; use BitLocker or FileVault | No |
| A bad dependency | Lockfiles, pinned build actions, npm and Rust dependency audits in CI | CI |
