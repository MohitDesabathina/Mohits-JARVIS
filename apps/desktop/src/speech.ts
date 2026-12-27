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

/** Only local voices, so an answer is never sent to an online speech service. */
function localVoice(): SpeechSynthesisVoice | undefined {
  const voices = speechSynthesis.getVoices().filter((voice) => voice.localService);
  return voices.find((voice) => voice.lang.startsWith("en")) ?? voices[0];
}

export function speak(text: string, onChange: (speaking: boolean) => void): boolean {
  const voice = localVoice();
  if (!voice) return false;
  speechSynthesis.cancel();
  const speech = new SpeechSynthesisUtterance(spoken(text));
  speech.voice = voice;
  speech.onstart = () => onChange(true);
  speech.onend = speech.onerror = () => onChange(false);
  speechSynthesis.speak(speech);
  return true;
}

export const hush = () => speechSynthesis.cancel();
