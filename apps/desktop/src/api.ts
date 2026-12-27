/** The contract with the Rust commands in src-tauri/src/main.rs. */
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export type Phase = "idle" | "thinking" | "researching" | "executing" | "awaiting_approval";
export type Route = "automatic" | "claude" | "chatgpt" | "local";

export interface Task {
  id: number;
  prompt: string;
  kind: "local" | "action" | "ask" | "research";
  state:
    | "queued"
    | "awaiting_approval"
    | "running"
    | "waiting"
    | "succeeded"
    | "failed"
    | "cancelled";
  answer: string | null;
  source: string | null;
  error: string | null;
  created_at: number;
  effect: string | null;
}

export interface Provider {
  name: "claude" | "codex";
  allowed: boolean;
  daily_calls: number;
  calls_today: number;
  paused_until: number | null;
  reason: string;
}

export interface Snapshot {
  phase: Phase;
  route: Route;
  owner: string;
  tasks: Task[];
  providers: Provider[];
  memories: { id: number; text: string; created_at: number }[];
  reminders: { id: number; text: string; due_at: number; fired_at: number | null }[];
  indicators: {
    finished: number;
    succeeded: number;
    without_ai: number;
    call_p95_ms: number | null;
  };
}

export interface SignIn {
  name: Provider["name"];
  problem: string | null;
}

export const api = {
  snapshot: () => invoke<Snapshot>("snapshot"),
  submit: (text: string) => invoke<void>("submit", { text }),
  stopAll: () => invoke<void>("stop_all"),
  stop: (id: number) => invoke<void>("stop", { id }),
  approve: (id: number) => invoke<void>("approve", { id }),
  resume: (id: number) => invoke<void>("resume", { id }),
  setRoute: (route: Route) => invoke<void>("set_route", { route }),
  setProvider: (name: string, allowed: boolean, dailyCalls: number) =>
    invoke<void>("set_provider", { name, allowed, dailyCalls }),
  checkSignIns: () => invoke<SignIn[]>("check_sign_ins"),
  setOwner: (name: string) => invoke<void>("set_owner", { name }),
  forget: (id: number) => invoke<void>("forget", { id }),
  deleteReminder: (id: number) => invoke<void>("delete_reminder", { id }),
  clearHistory: () => invoke<void>("clear_history"),
  startsWithComputer: () => invoke<boolean>("starts_with_computer"),
  setStartsWithComputer: (enabled: boolean) =>
    invoke<void>("set_starts_with_computer", { enabled }),
  keepsAwake: () => invoke<boolean>("keeps_awake"),
  setKeepsAwake: (enabled: boolean) => invoke<void>("set_keeps_awake", { enabled }),
  onChanged: (handler: () => void) => listen("changed", handler),
};
