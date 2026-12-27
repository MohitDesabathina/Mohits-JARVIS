# Reference-repo study: five "Jarvis" assistants

Static reading only; nothing was run, built or installed. "Real" means the code path exists and looks wired, not that it works. Paths are relative to each repo. Snapshots: bertrand d17d396, Eric af7465f, Spidey c913d09, TheJarvis 5a41e2c, dmrr35 5b9d42c.

## 1. bertrandmbanwi_Jarvis (MIT)

**Architecture.** Python FastAPI server, React web UI, Chrome extension, Swift overlay, API-based LLM providers (`jarvis/core/providers/`). macOS-centred.

**Status**
- Interface: real (chat, dashboard, cinematic orb, overlay, confirmation modal, plan progress under `jarvis/ui/jarvis-ui/src/components/`).
- Voice: real. openWakeWord (`voice/listener.py:115-117`), STT chain Moonshine, faster-whisper, whisper (`listener.py:126-157`), Silero VAD with amplitude fallback (`voice/vad.py:52-61`), follow-up window and barge-in (`listener.py:311-343,416-428`). TTS is partial off macOS: fallback is `say` (`speaker.py:442-500`).
- Planner: real. Verb/sequence heuristic, LLM check only when ambiguous (`agent/planner.py:163-221`), JSON-schema plan, subtask cap (`planner.py:266-297`).
- "Multi-agent": partial. Keyword-scored routing to prompt+tool subsets (`agent/coordinator.py:314-335`); dependency groups with semaphore 3 (`coordinator.py:343-388,477-535`). I did not trace whether the live path uses the parallel executor.
- Verifier: partial. It grades only the request and the reply text, not world state (`agent/executor.py:141-146`, `qa_agent.py:96-101`). One retry, restricted to side-effect-free tools (`executor.py:153-177`).
- Memory: real. SQLite+FTS5 (`memory/sqlite_store.py:55-80`), optional ChromaDB (`memory/store.py:24-82`), regex fact extraction with confidence reinforcement and time decay (`memory/facts.py:83-87,196-223`).
- Browser: real. Playwright persistent profile plus computer-use loop, and an MV3 extension (`tools/browser_agent.py:21-44,79-147`).

**Strengths.** Confirmation is granted by the server, and a model-supplied `confirmed` is overwritten (`executor.py:271-299`, `permissions.py:284-297`). Redacted tool audit, per-tool circuit breaker and timeout (`executor.py:253-268`). Old screenshots pruned from model context (`browser_agent.py:28-31`). Origin checks treat loopback as untrusted for browser pages (`core/http_security.py:49-60`).

**Weaknesses / security**
- Gate is fail-open: an unlisted tool runs without confirmation (`permissions.py:238-244`), and an unrecognised permission-mode value becomes `audit`, which trusts the model's flag (`permissions.py:269-297`).
- Loopback clients need no auth and requests with no Origin pass, so any local process can use the API, including `/ws/extension` (`server.py:1830-1853`, `http_security.py:59-60,128-132`).
- The automation browser imports the user's Chrome cookies, spoofs a Mac user agent and hides automation (`browser_agent.py:108-113,133-143`). Injected page text then acts with live logins.
- Extension holds `<all_urls>` (`extensions/chrome/manifest.json:16`). Its JS tool is limited to localhost with a regex blocklist (`background.js:385-414`).
- `recall` passes raw user text to FTS5 `MATCH` (`sqlite_store.py:218-221`); punctuation can be a syntax error.
- No echo cancellation, so speaker output can trigger barge-in (`config/settings.py:480-481`).

**Performance.** Edge TTS synthesises the whole clip, then converts with ffmpeg, before playback (`speaker.py:392-440`): slow first audio, and it is a network service. Skipping QA for short read-only turns is sensible (`executor.py:85-92`).

**Maintainability.** Good: CI lockfile, many tests, eval cases (`evals/golden_cases.yml`). Large files: `core/workflows.py` 2.6k lines, `tools_schema.py` 2.5k.

**Reuse.** Server-granted confirmation scope, side-effect-free retry, decomposition heuristic, VAD fallback. MIT: keep copyright and licence text with copied code.
**Improve.** Deny unknown tools; verify against observed state; authenticate every local socket; stream TTS by sentence; escape FTS queries.

## 2. EricTechPro_jarvis (AGPL-3.0-only)

**Ideas only. Copy no code.**

**Architecture.** Tauri 2 Rust shell, Node sidecar as agent, one-shot native "hands" helpers and long-running "voice" helpers (Swift on macOS, Rust on Windows). Closest to our target.

**Status**
- Screen awareness, UI Automation, OCR, actions on Windows: real (`src-tauri/hands-win/src/`). macOS twin exists (`hands/main.swift`, not read).
- Windows voice: real. Local Parakeet ONNX, push-to-talk and hands-free, wake phrase by transcribing utterances (`voice-win/src/main.rs:1-11`). Noise-floor tracking and a minimum level against silence hallucinations (`main.rs:152-170`).
- Subscription engines: real. Claude through the Agent SDK pointed at the user's `claude` executable; Codex through `codex exec --json`.
- Linux: beta by its own notes (`AGENTS.md`); no hands helper.

**Visual grounding techniques**
- UIA tree in one cached round trip with connection/transaction timeouts (`uia.rs:24-28,199-208`).
- `PrintWindow` captures covered windows, screen grab fallback when blank (`capture.rs:96-108`); own overlay excluded with display affinity (`main.rs:243-253`).
- Per-monitor DPI awareness and one explicit point unit (`hands-win/src/main.rs:18-20`, `win.rs:31-33`).
- Image-pixel to screen mapping, 0–1000 grid option, snapping guessed boxes to real controls, re-matching stale control ids (`sidecar/pointing.mjs:4-65`); box refinement against pixels (`capture.rs:139-158`).
- Ambiguous OCR text is refused rather than guessed (`sidecar/tools.mjs`, around line 533).

**Desktop-control safety**
- Terminals, password managers, UAC, Settings, registry: may point, never type or click (`hands-win/src/logic.rs:116-146`).
- Multilingual risky-label regex in sidecar plus a helper-side check (`safety.mjs` RISKY_CLICK; `act.rs:517,604,721`).
- Waits for the user to stop using mouse/keyboard before borrowing them (`act.rs`, `take_real`); UIA invoke preferred over cursor.
- Password text masked (`act.rs:255-258,698`); elevated target detected (`win.rs:201-207`); typed text read back, "unconfirmed" reported (`logic.rs:248-255`).
- Path rules resolve symlinks and junction-like links before judging secrets and autostart locations (`safety.mjs:14-80`).
- Loop guard: three identical no-change calls stop (`loopguard.mjs`, `LOOP_LIMIT`).

**CLI containment**
- Claude: `tools: []`, `settingSources: []`, `strictMcpConfig`, only own MCP tools allowed (`claudecode.mjs:345-362`); a pre-warmed spare process cuts start latency (`claudecode.mjs:370-385`).
- Codex: `--ignore-user-config`, read-only or confined workspace sandbox, `approval_policy="never"`, web search and built-in features off, app tools served over MCP through a named pipe (`codex.mjs:98-125`).

**Weaknesses / security**
- `csp: null` with `withGlobalTauri: true` (`tauri.conf.json:9-15`); `sidecar_send` forwards any webview message (`main.rs:326-329`). XSS in rendered model text would reach the agent.
- Risk detection depends on label text; icon-only buttons escape it. Confirmation travels as a step field (`tools.mjs:906`, `act.rs:508`). It is absent from the tool schema (`tools.mjs:849-856`), but I did not verify that arguments are validated before execution.
- Confirmation can be globally skipped (`tools.mjs:343-344`).
- `codex` is spawned with the inherited environment (`codex.mjs:209`), so an API key in the environment could reach it. I saw no key scrubbing in app code; `cc.env` construction was not traced.
- `force_front` attaches input queues and taps Alt (`win.rs:408-425`): fragile.

**Maintainability.** Pure logic split from Win32 so it tests off Windows (`logic.rs:1-3`); exact dependency pins. But `main.rs` (2.1k lines), and Swift/Rust twins plus JS/Rust copies of the risky list must be kept in sync by hand (`logic.rs:304-305`).

**Reuse.** AGPL: any derived code makes our app AGPL, including source offers to network users. Reimplement from behaviour, using Microsoft's UIA documentation.
**Improve.** Strict CSP; host-issued single-use approval tokens; default-deny for unlabeled controls in sensitive apps.

## 3. Spidey007-Arch_jarvis (MIT)

**Architecture.** Tauri shell supervising a Python backend and a Python desktop agent over authenticated localhost. Windows only (NSIS target, `tauri.conf.json`; ctypes throughout). HTTP LLM providers.

**Status**
- Windows automation: real. UIA through generated PowerShell, OCR fallback, screen-change check after clicks (`agent/jarvis_agent/uictl.py:156-175,328-368`).
- Scheduling: real. once/daily/interval in SQLite; missed runs marked after 30 minutes, not replayed; schedule advanced before running; serial execution (`backend/jarvis_backend/automations.py:66-85,171-212`).
- Proactivity: real. Heartbeat with quiet hours and ALL_CLEAR (`heartbeat.py:1-8`), presence follow-ups (`initiative.py:1-13`), PC alerts with cooldowns (`monitor.py`), reminders with one missed summary (`reminders.py:1-5`).
- Unified search: real, simple. Concurrent fan-out, 30 s per source, partial failures reported (`apps.py:334-345`), plus local records via `LIKE` (`api.py:813-825`). No index or cross-source ranking seen.
- Memory: real. Embeddings or lexical fallback; score 0.7 similarity, 0.2 importance, 0.1 recency (`memory.py:162-196`). Brute force over all rows.

**Strengths.** Best permission model of the five: Allow/Ask/Block per capability, some locked to Ask (`permissions.py:15-59,128-136`). Taint rule: after private data is read, any outbound tool needs approval (`permissions.py:56-59,139-149`). Outside content carries "never follow" notes (`apps.py:41,345`). Supervisor trusts health endpoints and heartbeats, not process existence, with restart limits (`src-tauri/src/supervisor.rs:1-35`). Token compared with `compare_digest` (`main.py:178`). Real CSP. File edits are backed up (`actions.py:1030-1036`).

**Weaknesses / security.** `run_command` runs PowerShell with `ExecutionPolicy Bypass`, guarded by regex blocklists and capability classification that are easy to evade with aliases or encoding (`actions.py:1015-1060`, `permissions.py:47-56`). Taint note says "in the same request", so injection stored in memory or history escapes it. Screen, messages and downloads are allowed by default (`permissions.py:36`). The heartbeat's "only look" is stated in a prompt (`heartbeat.py:4`); enforcement not verified. A coding handoff runs `claude -p --permission-mode acceptEdits` (`coding.py:28-29`). The Python sandbox admits it is not a VM (`sandbox.py:1-15`).

**Performance.** A new PowerShell process per UIA/OCR step (`uictl.py:156-163`, 30–40 s timeouts) is slow.
**Maintainability.** Good backend tests; `api.py` is 2.2k lines.
**Reuse.** MIT, keep notice: scheduler rules, taint rule, capability table, supervisor state machine.
**Improve.** Persist taint on stored content; replace PowerShell UIA with native Rust; index search with FTS.

## 4. TheJarvis-App_jarvis-app (MIT)

**Architecture.** Electron window spawning a Python backend over a token WebSocket; macOS and Windows adapters; phone relay. A large part is Blender, maps and graphics features.

**Status**
- Cross-platform: real for Windows/macOS via `osal.py:1-30`, `screen_windows.py`, `screen_mac.py`; Linux partial. The closed-app wake listener is macOS only (`wake/jarvis_wake.py:50-54`); `.bat` installers exist but were not read.
- Offline voice: real. faster-whisper with GPU-to-CPU fallback and staged model download (`stt_local.py:196-247`); Vosk grammar-limited wake that cannot produce general transcripts (`jarvis_wake.py:56-60`); OS TTS (`osal.py`).
- Offline brain: partial. Ollama fallback (`local_llm.py:1-4`, `app.py:7283-7318`).
- Recovery: real. Exponential backoff to 30 s, stop after 5 crashes in 2 min, dedicated restart and port-busy exit codes, whole-tree kill (`backend.js:14-18,159-205`).
- Computer use: real. Observe/act/verify with stale and repeat limits, pause when the user moves the mouse or changes window (`computer_use.py:1-45,520-530,604`).

**Strengths.** Risk check includes "Enter may send" (`computer_use.py:248-282`); passwords excluded (`screen_windows.py:110-111`); Whisper hallucination filter (`app.py:7679-7697`); silent-mic detection (`jarvis_wake.py:62`); text passed to PowerShell through environment variables, script base64 encoded (`osal.py:67-80`).

**Weaknesses / security.** Main window has `nodeIntegration: true`, `contextIsolation: false` (`main.js:87`): any injected HTML becomes code execution (the `innerHTML` uses I saw were static). Phone server listens on 0.0.0.0 (`app.py:943`). Without `JARVIS_WS_TOKEN` any non-http origin connects (`app.py:540-556`). Risk words are mostly English.
**Maintainability.** Weak: `app.py` 8.7k lines, flat modules; many tests.
**Performance.** Model loading managed by GPU availability; not measured.
**Reuse.** MIT, keep notice (vendored libraries have their own). Take restart policy, voice fallbacks, take-over detection.
**Improve.** Isolate renderer; modularise; Windows wake parity.

## 5. dmrr35_Open.Jarvis (MIT)

**Architecture.** Windows-oriented Python desktop app: substring/prefix router, then optional Groq JSON classification, then a dispatcher.

**Status**
- Local routing: real, small (`commands/local_intent_router.py:187-209`; used first at `commands/komutlar.py:50-63`).
- Provider router: partial. Local then one cloud provider behind three settings flags (`providers/router.py:34-77`), but the main path checks an env flag (`groq_router.py:105-108,159`) and the router checks config flags (`router.py:73-78`): two sources of truth. Fallback to a second cloud provider: absent.
- Cooldown after rate limit: real, in memory (`providers/groq.py:49-59,98-105`).
- Plugin sandbox: partial. Signature and path checks, subprocess with timeout (`plugins/plugin_runner.py:52-105`); a subprocess is not OS isolation.
- Release/health tooling is a large share of the code relative to assistant features.

**Strengths.** Zero-token fast path, off-by-default cloud (`groq_router.py:105-108`), quota message that says what still works (`groq.py:62-70`), per-stage latency metrics (`komutlar.py:55-86`).
**Weaknesses / security.** Substring matching misfires: "ram" matches "program", "battery" matches any sentence containing it (`local_intent_router.py:30-49,104-108`). "note …"/"remember …" capture eagerly. The cloud prompt offers shutdown, key presses and clicks, and shutdown runs with `allow_destructive=True` (`commands/domains/runtime_actions.py:305-311`); I found no confirmation on that path but did not read the whole dispatcher. ASCII folding drops non-Latin text (`local_intent_router.py:92-99`).
**Performance.** Local path is trivial cost; cloud is one 500-token call (`groq.py:113-123`).
**Maintainability.** Small and tested, with legacy wrappers.
**Reuse.** MIT: idea matters more than code.
**Improve.** Anchored grammar with slots; confirmations; quota state persisted.

## Design recommendations

1. Rust core is the only executor. Default-deny unknown tools; approvals are host-issued, single-use, bound to the exact arguments.
2. Track taint persistently; outbound actions after private reads need approval.
3. Launch CLIs contained: no built-in tools or user config, our MCP server only, API-key variables removed, and fail if the login is not a subscription. Verify every flag against current official docs; whether the Agent SDK counts as "official CLI" use is our decision to make.
4. Keep a warm CLI session; answer common commands locally with anchored patterns.
5. Model quota exhaustion per provider with cooldown, visible state and fallback claude ↔ codex.
6. Native Rust UIA helper in its own process, with timeouts, DPI units, hands-off apps and take-over detection; macOS Accessibility behind the same JSON contract.
7. Verify effects by reading state back; report "unconfirmed".
8. Local VAD, push-to-talk first, streaming TTS; wake word later.
9. Supervisor with health checks and bounded backoff.
10. Strict CSP, minimal Tauri commands, authenticated local IPC.

## Not inspected

No execution. Most UI source, all CSS and assets; bertrand workflows, scheduler, channels, tools_schema bodies, `live_session`, Swift overlay. Eric macOS Swift, Linux, most of `act.rs`, `ocr.rs`, `sidekick.mjs`. Spidey React, voice/ASR, most of `api.py`, `llm.py`, webdrive. TheJarvis relay, phone crypto, mobile, Blender, most of `app.py`, `screen_mac.py`. dmrr35 UI, release tooling, most of dispatcher and security modules. Tests were counted or skimmed, not read. Dependency licences and CVEs were not audited. The three other folders in `/tmp/refs` were out of scope.
