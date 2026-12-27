# Freefall code review (commit 9c899c0)
Static reading only; nothing run. Paths are repo-relative. `win/` = clients/windows/src/win/, `core/` = clients/core/src/, `sf/` = src/freefall/.

## Architecture
- A Python "brain" (planner loop, safety gate, providers, STT) talks over a loopback WebSocket to thin clients that capture and act: Swift (macOS), Rust (Windows, Linux) on a shared `core` (clients/windows/README.md:1-12). `freefall run` is a second path where Python captures and injects itself.
- The model emits text command lines, parsed and gated one at a time (sf/providers/chatgpt.py:24-26).
- Large files: brain/loop.py 5505 lines, safety/gate.py 4343, server/session.py 2953.

## Feature status (Windows focus)
| Feature | Status |
|---|---|
| Screen capture, Windows.Graphics.Capture, per-window Private mode | Real (win/capture.rs:490-575) |
| UIA tree and pattern actions | Real (win/ax.rs:232-331) |
| Background input via PostMessage | Real (win/input.rs:532-627) |
| Drive (SendInput) in Rust client | **Written but disabled**: refused at core/runner.rs:78-87; authors say none has run on Windows |
| SendInput in Python `freefall run --live` | Real code (sf/act/windows.py, sf/cli.py:1474-1495); no UIA there (cli.py:1121) |
| `open` app/folder in Rust client | Stub (core/session.rs `open`, about :880-895) |
| Confirmation UI in Rust client | Missing: denies all, or `--yes` approves all (core/runner.rs:1-20) |
| Microphone/voice in Rust Windows client | Absent (no audio code in clients/windows/src by grep) |
| Voice in Python | Real: sounddevice (sf/audio/sources.py:105-114), energy VAD (audio/vad.py), cloud and local ONNX STT |
| Codex subscription provider | Real (sf/providers/chatgpt.py) |
| Claude subscription provider | Absent: API key only (providers/anthropic.py:78-81); CLI is only probed for sign-in (accounts.py:88-96) |

## Windows control: does it work?
In code, yes, by two routes; unproven here. CI defines per-test Windows e2e runs (.github/workflows/ci.yml:136-148) with a fixture app.
- **Element actions:** `ElementFromHandleBuildCache` over the target's own windows (win/ax.rs:251-266); Invoke, Toggle, SelectionItem, ExpandCollapse, ValuePattern.SetValue, SetFocus, LegacyIAccessible default action (ax.rs:306-328). One pattern is chosen up front, with no fallback chain (uia.rs:454-494).
- **Background:** messages posted to the HWND after `WindowFromPoint` ownership checks (input.rs:560-600). No modifier shortcuts (README table). Apps may ignore posted input.
- **Drive:** modifier guard, target check, per-character recheck of user input, foreground and modifiers, 15 ms pacing (input.rs:694-770; README "Act, drive").
- **Limits:** hooks may miss Esc while an elevated window has focus; capture uses one monitor; per-monitor-v2 physical pixels (clients/windows/README.md).

## Element targeting and verification
- Table row re-resolved on a fresh tree before acting: same role, names and rect within 1 px, else `stale_target` (core/session.rs run_element; uia.rs:370-416). Target bound to pid + process start time (ax.rs:234).
- Offscreen pruning, budgets 3000 kept / 60,000 seen / depth 40 (uia.rs:173-175, 263-300).
- `Insert` is current value + text via SetValue (uia.rs:489-492): ignores caret and selection.
- Element actions return "ax-press" with no effect check (ax.rs:306-330). Background typing reads back, but any change counts as delivered (input.rs:618-625; README).
- Brain level: act-or-wait settling on frame diffs and busy signals (sf/brain/settle.py:1-55); repeat/stuck guards (loop.py:2842-2918, 4417-4480); "done" checked by a `step_done` probability, threshold 0.5, else status `unverified` (loop.py:399-404, 5445-5461).

## Takeover and emergency stop
- `WH_KEYBOARD_LL`/`WH_MOUSE_LL` on a dedicated thread, never swallowing (win/monitor.rs:109-150; hooks.rs:1-10). Agent input tagged in dwExtraInfo (core/safety.rs:8).
- Esc twice within 1 s kills; 3 mouse moves in 250 ms, key, click or scroll interrupts (safety.rs:25-60, 130-165).
- Hook loop death is treated as Esc-Esc (hooks.rs:100-113). Good.
- Interrupt releases held keys, drops the queue, NACKs (core/session.rs:1008-1039).
- Gaps: takeover only while the queue or held keys are non-empty (session.rs:1009-1010), not during model thinking; disabled in Background/Guide; polled between messages and commands (session.rs:636-655), so a blocking UIA call delays it. Esc also reaches the foreground app.

## Safety and security
Strengths:
- Ordered gate: hard deny, always-confirm, scored risk, risky-name floor (sf/safety/gate.py:1-40). Unusable decider score means ask; timeout 2.5 s falls back to heuristic (gate.py:3814-3867). Confirm errors and 60 s timeout mean no (gate.py:4300-4343).
- Control token plus mutual HMAC so the token never crosses the socket (sf/server/__init__.py:82-157, 239-245).
- Caller-chosen providers checked against user config (safety/egress.py); a repo config cannot loosen settings (SECURITY.md).
- Unreadable IsPassword counts as secret; values never cached or read (uia.rs:200-201; README).

Concerns:
- Irreversibility detection is largely regex/name lists (63 `re.compile` in gate.py) plus a model score; everything unmatched runs without a prompt (gate.py:19-22). Unlabelled icons, other languages and novel UI are exposure (my inference).
- Windows frames black out only password-manager windows, not password fields (win/capture.rs:494-499, 571-574; SECURITY.md limits field masking to macOS).
- A hand-started brain serves any client that passes the control check (server/__init__.py:123-127).
- Run logs keep prompts and model output (SECURITY.md).
- Installers unsigned (SECURITY.md).

## Provider integration (Codex)
- Finds a trusted absolute `codex` (ownership/writability checks), handles Windows `codex.cmd`/`.exe`, trimmed env without API keys (chatgpt.py:9-15, 365-410, 569-590).
- `codex app-server`, JSON-RPC over stdio, shared per event loop (chatgpt.py:839-855, 1019-1060). Needs `experimentalApi` for `dynamicTools` (:931-936).
- `--disable` for shell, computer use, browser etc.; refuses if shell cannot be disabled; disables each MCP server and verifies with `mcpServerStatus/list` (:705-770).
- Thread: read-only, approval never, ephemeral, one tool (:1153-1160). Unexpected tool call or item fails the step; duplicate callId ignored; `turn/interrupt` on cancel; 90 s turn timeout (:1223-1305).
- Caveat: item/started rejection is reactive; the disable flags are the real barrier.

## Error recovery
Good: process-tree kill on close (chatgpt.py:890-910); signed-out server never cached (:1050-1056); typed refusal codes (`stale_target`, `off_target_window`, `type_not_delivered`) returned for replanning; capture fails closed (capture.rs:533-569); UIA 2 s timeouts (README). Client reconnect was not found by grep; not confirmed absent.

## Performance
- Every element action re-walks the UIA tree of all target windows (session.rs run_element, ax.rs:232-275).
- Fresh Codex thread and full context each turn, with screenshots (chatgpt.py:31-32).
- Typing 15 ms/char, lines capped at 1000 characters (README).
- Sleeps inside drive/background block the session thread (input.rs:612, 745-755).
- Benchmarks in benchmarks/ not reviewed.

## Maintainability
Heavy tests and careful comments tied to issue numbers. But safety logic is mirrored across Swift, Rust and Python (core/safety.rs:1-3, clients/brain/gate), needing parity tests; the gate's accumulated special cases are hard to audit.

## Reusable patterns
Pure decision logic with OS shims (testable off-Windows); tagged input; fail-closed hook loss; pid+start-time binding; held-input ledger with release on every exit; re-resolve before act; model has one inert tool that only proposes lines; verify lockdown at runtime.

## License
MIT, "Copyright (c) 2026 Freefall contributors" (LICENSE). Copied or substantially derived code must keep that notice and the permission text. No warranty. Model weights and dependencies carry their own terms (not audited). Do not reuse name or art.

## Recommendations for us
1. One Rust core for gate, loop and execution; no second implementation.
2. Deny-by-default for actions the gate cannot classify, at least for click/press/Return; do not rely on names.
3. Ship native confirmation UI before enabling SendInput.
4. Add per-action postconditions (UIA state/events), not only end-of-task scoring.
5. Run takeover detection for the whole task, including planning; cancel the model turn.
6. Mask UIA password rectangles in frames; show a redaction indicator.
7. Cache the tree with UIA events; re-read only the target subtree.
8. For Claude, do not copy their conclusion blindly: accounts.py:88-96 asserts other apps may not use a Claude plan. Check current Anthropic terms before building on `claude`.

## Not inspected
macOS Swift client (only file list); Linux; most of loop.py, gate.py, session.py, dispatch.py; Rust gate/lines ports; keys.rs, winlist.rs, frame.rs; Live/Gemini providers; TTS, STT internals, echo handling; MCP server; updater; tests' results; CI results; dependencies; packaging.
