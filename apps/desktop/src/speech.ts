/** Reads answers aloud with a voice installed on this computer. */

/** What to say: the words of an answer, without its Markdown, links or code. */
export function spoken(markdown: string): string {
  return markdown
    .replace(/```[\s\S]*?(```|$)/g, " (code) ")
    .replace(/\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/https?:\/\/\S+/g, "")
    .replace(/[*_`#>|]/g, "")
    .replace(/\s+/g, " ")
    .trim()
    .slice(0, 1500);
}

/** Voices can load a moment after the app does. */
async function installedVoices(): Promise<SpeechSynthesisVoice[]> {
  if (speechSynthesis.getVoices().length === 0) {
    await new Promise<void>((resolve) => {
      speechSynthesis.addEventListener("voiceschanged", () => resolve(), { once: true });
      setTimeout(resolve, 2000);
    });
  }
  // Only local voices, so an answer is never sent to an online speech service.
  return speechSynthesis.getVoices().filter((voice) => voice.localService);
}

let turn = 0;

/** Says `text` after anything already being said. False if there is no voice. */
export async function speak(text: string, onChange: (on: boolean) => void): Promise<boolean> {
  const mine = turn;
  const voices = await installedVoices();
  const language = /[\u0c00-\u0c7f]/.test(text) ? "te" : /[\u0900-\u097f]/.test(text) ? "hi" : "en";
  const speaks = (code: string) => voices.find((each) => each.lang.startsWith(code));
  const voice = speaks(language) ?? speaks("en") ?? voices[0];
  if (!voice) return false;
  if (mine !== turn) return true; // Silenced while the voices loaded.
  const speech = new SpeechSynthesisUtterance(spoken(text));
  speech.voice = voice;
  speech.onstart = () => onChange(true);
  speech.onend = speech.onerror = () => onChange(false);
  speechSynthesis.speak(speech);
  return true;
}

export function hush() {
  turn += 1;
  speechSynthesis.cancel();
}
