/** The contract with the Rust commands in src-tauri/src/main.rs. */
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export type Phase = "idle" | "thinking" | "executing" | "awaiting_approval";
export type Language = "automatic" | "english" | "hindi" | "telugu";

export interface Task {
  id: number;
  prompt: string;
  kind: "local" | "action" | "ask" | "research";
  state:
    | "queued"
    | "awaiting_approval"
    | "running"
    | "succeeded"
    | "failed"
    | "cancelled";
  answer: string | null;
  error: string | null;
  created_at: number;
  effect: string | null;
}

/** Whether requests go to NVIDIA first. "resting" means it failed a moment ago. */
export type Online = "off" | "on" | "resting" | "refused";

export interface Snapshot {
  phase: Phase;
  owner: string;
  tasks: Task[];
  memories: { id: number; text: string; created_at: number }[];
  reminders: { id: number; text: string; due_at: number; fired_at: number | null }[];
  indicators: {
    finished: number;
    succeeded: number;
  };
}

export interface Speech {
  language: Language;
  /** What is left to download before JARVIS can listen. 0 means it is ready. */
  download_mb: number;
}

export const api = {
  snapshot: () => invoke<Snapshot>("snapshot"),
  submit: (text: string) => invoke<void>("submit", { text }),
  stopAll: () => invoke<void>("stop_all"),
  stop: (id: number) => invoke<void>("stop", { id }),
  approve: (id: number) => invoke<void>("approve", { id }),
  speech: () => invoke<Speech>("speech"),
  setSpeechLanguage: (language: Language) => invoke<void>("set_speech_language", { language }),
  installSpeech: () => invoke<void>("install_speech"),
  /** The megabytes left to download before freer wording is understood. 0 means ready. */
  mind: () => invoke<number>("mind"),
  installMind: () => invoke<void>("install_mind"),
  online: () => invoke<Online>("online"),
  /** Keeps the key in Windows' own store. An empty one removes it. */
  setOnlineKey: (key: string) => invoke<void>("set_online_key", { key }),
  stopDownload: () => invoke<void>("stop_download"),
  /** Hears and submits one request. False if nobody spoke or it was stopped. */
  listen: () => invoke<boolean>("listen"),
  finishListening: () => invoke<void>("finish_listening"),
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
  onStopped: (handler: () => void) => listen("stopped", handler),
  onTalk: (handler: () => void) => listen("talk", handler),
  /** The microphone's level from 0 to 1, or null once it is off. */
  onHearing: (handler: (level: number | null) => void) =>
    listen<number | null>("hearing", (event) => handler(event.payload)),
  onDownload: (handler: (percent: number) => void) =>
    listen<number>("download", (event) => handler(event.payload)),
};
