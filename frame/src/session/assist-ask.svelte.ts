/** A question handed over from the launcher's answer bar, held until the AI
 *  sidebar is open and free to ask it. */
let pending = $state<string | null>(null);

export const pendingAsk = () => pending;

export function requestAsk(text: string) {
  const question = text.trim().slice(0, 400);
  if (question) pending = question;
}

/** Takes the question once; the sidebar asks it. */
export function takeAsk(): string | null {
  const question = pending;
  pending = null;
  return question;
}
