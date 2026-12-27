# OpenUltron and OpenJarvis: source review
Static reading only; nothing was run. "Real" means the code path exists as read, not that it works. U = codeWithNitish01_OpenUltron, J = open-jarvis_OpenJarvis. Paths are relative to each repo; `srv/` = `src/ultron/server/`.

## Lineage
U is a renamed fork of J. U `NOTICE` says so, and the trees confirm it. After normalising product names and whitespace: 2,461 vs 2,255 tracked files; 2,207 shared paths, 1,869 identical, 338 modified, 254 U-only, 48 J-only. History was not compared (only 50 commits seen per clone).

U adds: a voice/tool "brain" (`srv/ultron_brain.py`, 3,539 lines), Windows UI Automation control, Pilot mode, browser/PC tools, self-modification, a secret redactor, owner voice ID, a tray/orb desktop app, a large web HUD, and an Android app. Most other modifications are the rename; the largest real ones are `doctor_cmd.py`, `telegram.py`, `openai_compat_engines.py`.

# OpenJarvis

**Architecture.** Python core (engines, agents, tools, security, memory, learning, channels, server), React + Tauri shell that boots the Python backend (`frontend/src-tauri/src/lib.rs`), and a Rust workspace of 17 crates reached through PyO3 (`src/openjarvis/_rust_bridge.py:31`). It is not a Rust core.

| Feature | Status |
|---|---|
| Local/cloud engines, agents, ~30 channels, connectors | Real by file presence; not audited |
| Model routing | Real, regex/heuristic (`learning/routing/router.py:112-200`) |
| Claude provider | Partial: Agent SDK through Node, passes an API key (`agents/claude_code_runner/index.mjs:48,51-59`) |
| "Codex" provider | Raw HTTP to the Responses API with a bearer token from env (`engine/cloud.py:503-515,604-630`); not the codex CLI |
| Workflow learning | Partial: tool sequences mined from traces into skills (`skills/manager.py:272-298`) |
| Desktop control, wake word, animated assistant | Not found |
| Rust port | Partial (`rust/crates/openjarvis-engine/src/rig_adapter.rs:165` is `unimplemented!`) |

**Strengths.** One tool-execution chokepoint: capability check, taint check, then confirmation, which fails closed without a callback (`tools/_stubs.py:327-420`). Loop guard hashes repeated calls (`agents/loop_guard.py:18`). Broad tests.

**Weaknesses and security.** RBAC is off by default (`core/config.py:1427-1430`), so the capability layer does nothing until enabled. Confirmed shell runs with `shell=True` (`tools/shell_exec.py:99`). The Claude runner sets no permission mode or setting sources (`index.mjs:51-63`), leaving SDK defaults; `allowed_tools` defaults empty (`claude_code.py:186`).

**Performance, maintainability, Windows.** Not profiled. Very wide surface (evals, mining, 30 channels) and two languages for overlapping logic. Native Windows install is advertised (`README.md:48`); shell timeouts have Windows-specific handling (`shell_exec.py:91`).

**Reuse.** The gate order, taint set, loop guard, and largest/smallest router fallbacks. **Improve:** default-deny, typed permissions, one language for the security core.

# OpenUltron

**Architecture.** J's Python server plus one large router. Flow in `reply_events` (`srv/ultron_brain.py:2111-2423`): pending approval, regex "instant" commands, Pilot, then up to 12 LLM tool rounds. Front ends: web HUD (`UltronPage.tsx`, 3,139 lines), Tk desktop app, Tauri shell, Android.

| Feature | Status and evidence |
|---|---|
| Windows control | Real: UI Automation numbered elements, plus vision "set of marks" pointing (`srv/desktop_control.py:845-995,1126-1262`) |
| Pilot mode | Real, Windows only: streams one command per line and executes each as it arrives (`srv/pilot_mode.py:375-391,548-700`) |
| Providers | OpenAI-compatible HTTP with API keys or an OmniRoute gateway (`ultron_brain.py:63-86`); no subscription CLI for chat |
| Claude CLI | Real, only for self-modification, pointed at OmniRoute non-Claude models (`srv/self_dev.py:148-200`) |
| Routing | Partial: one cloud model, then local Ollama without tools (`ultron_brain.py:916-955`) |
| Wake word | Desktop: tiny.en Whisper on each loud burst (`ultron_desktop.py:747-762,838-862`). HUD: regex over the transcript (`UltronPage.tsx:1419-1427`). The header claiming openWakeWord (`ultron_desktop.py:9`) is stale |
| Voice | Real: faster-whisper, browser SpeechRecognition, edge-tts, barge-in, echo filter (`frontend/src/lib/echo.ts`) |
| Voice ID | Real, fails open on short clips (`voice_id.py:30,172`) |
| Workflow learning | Inherited trace mining. New: phone "teach by doing" bridge (`lib/teach.ts`; Kotlin not read) and regex multi-step routines in localStorage (`lib/routines.ts`). No desktop recording |
| Animated UI | Real: WebGL2 orb, ~96k GPU grains (`lib/neuralOrb.ts:443`), 16-parameter state table with exponential easing (`lib/orbStates.ts`) |
| Self-modification | Real, opt-in (`ultron_brain.py:1210-1217`) |

## Strengths and reusable patterns
- **Code, not the model, runs approved actions.** A risky tool returns `{confirm, action, args}`; it is stored, read back by code, expires in 120 s, and only the user's words execute it (`ultron_brain.py:1394-1433,160-164,2400ff`). Pointing re-checks that the target still reads the same after "yes" (`desktop_control.py` `execute`, `_CHANGED`).
- Spoken approvals are re-verified server-side against owner voice (`ultron_brain.py:185`).
- Pilot stop: Esc twice or mouse movement, one-run lock, idle auto-off, stop polled during slow model reads (`pilot_mode.py:36-45,128-145,343-372`).
- Post-action verification: "nothing on the page changed", refuse identical retries, halt after two stalls (`ultron_brain.py:2300-2395`).
- Password-field and secret-screen refusal before typing or sending screenshots (`desktop_control.py` `run`, `_spot`).
- Self-dev: git worktree, secrets stripped from env, argv without shell, tool allowlist, protected paths, second-model review, merge only on user word (`self_dev.py:40-44,148-200,204-240,380-400`).
- Orb state resolver separated from renderer; a Worker ticker keeps animation state moving when hidden (`UltronPage.tsx:1792-1794`).
- Redaction of tool results and the action log (`ultron_safety.py:268`; `ultron_brain.py:1196`).

## Security concerns
1. **Confirmation bypass for URLs.** `open_website` opens without asking if the host's first label is a *substring* of what the user said (`srv/pc_control.py:525`). A host such as `a.attacker.tld/?d=...` matches almost any sentence, which is the exfiltration the next lines try to stop. Read, not reproduced.
2. **Risk is guessed from names.** English regexes over control labels and a few key combos (`desktop_control.py:179-208`). Icon buttons, other languages and unusual wording pass; the code admits this for Enter (`:1099-1100`).
3. **Text parsed into tool calls.** Model prose in tag or bare form becomes a call (`ultron_brain.py:1312-1375`). Gates still apply, but quoted untrusted text could trigger ungated tools.
4. **Prompt injection** defence is a text wrapper (`ultron_brain.py:1223-1225`) plus prompts; J's taint checks are not in the brain's `_run_tool` path (`:1190-1204`).
5. **Privacy claims vs defaults.** HUD default ears is browser recognition, a cloud service (`UltronPage.tsx:106,806`), and edge-tts sends reply text to Microsoft (`ultron_voice.py:108`). Window screenshots go to a cloud vision model (`desktop_control.py:875-885`).
6. Redaction is pattern-based and applied to tool results, not to the user's own messages (as far as read).
7. Tauri CSP allows `'unsafe-inline'` scripts and any http(s) connection; capabilities grant shell spawn/kill/open (`frontend/src-tauri/tauri.conf.json:27`, `capabilities/default.json:16-30`).
8. Self-dev runs model-written tests with `Bash` allowed for pytest, then pytest again with the full parent environment (`self_dev.py:226-232,292-295`). That is arbitrary code execution; a worktree is not a sandbox.
9. `SECURITY-ASSESSMENT.md` says there is no medium-or-higher finding; item 1 contradicts it.

## Performance
Verified designs: instant regex path with no model, streaming execution, prefetch of page elements. Costs by inspection: Whisper run on every loud noise; repeated UIA tree snapshots, up to five 0.5 s polls per click (skipped in Pilot); 96k-grain WebGL scene; 3.7 MB of webp orb frames. Nothing measured; latency figures in comments are unverified.

## Maintainability
A 3,539-line brain and 3,139-line page; behaviour accreted from per-model patches and English regex lists (`ultron_brain.py:1455-1485,1898-1945`); in-memory globals; inherited J code alongside a parallel tool system that bypasses it. Tests for new features do exist (`tests/test_pilot_*`, `test_desktop_*`, `test_self_dev*`); not run or assessed.

## Platform limits
Desktop control and Pilot are Windows only (`ultron_brain.py:674`; `uiautomation`, `ctypes.windll`). `pc_control` has mac/Linux branches but `system_status` hardcodes `C:\`. Self-dev hardcodes `.venv\Scripts`, `taskkill`, and an npm `claude.exe` path (`self_dev.py:33-39,140-146`), so it is Windows only and misses native installs. No macOS Accessibility control layer was found.

## Recommended improvements
Exact-host allowlist matched against parsed user input; typed risk level per tool with default "ask"; drop text-to-call parsing; approvals bound to window handle and element identity; split the brain; local speech by default; OS sandbox for agent-run code.

# License and reuse
Both Apache-2.0. Copying code requires shipping the license, keeping copyright notices, marking modified files, and carrying U's `NOTICE` content for U-derived work; no trademark rights. Do not reuse the names or branding. U's extra assets have own terms: head scan CC BY 3.0, WeSpeaker model CC BY 4.0 (`NOTICE`), Freefall idea credit (MIT, `pilot_mode.py` header), "Open Skydive" borrowings in comments (licence not checked). Verify edge-tts and wake-word model licences separately. Reimplementing patterns is the cleanest route.

# What this means for our design (advice, not verified behaviour)
Neither repo shows subscription-CLI chat. Build a Rust provider trait around `claude -p` and `codex exec` child processes: argv only, scrub API-key variables so billing cannot silently switch, isolate config, disable built-in tools, expose our tools through MCP, and stream structured output. Check current CLI flags and subscription terms first; neither was checked here.

# Not inspected
Android Kotlin/Java; most of `UltronPage.tsx`; shader bodies; `browser_control.py`, `assistant_tools.py`, `bugbounty.py`, `phone_link.py` beyond searches; installers, CI, evals, mining, channels, connectors; J memory, server auth, sandbox, Rust crate internals; dependency vulnerabilities; README claims in general.
