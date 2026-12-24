// DOM lookups shared by the NewTeamModal suites.

export function button(text: string): HTMLButtonElement {
  const found = Array.from(document.querySelectorAll("button"))
    .find(b => b.textContent?.trim() === text);
  if (!found) throw new Error(`Missing button ${text}`);
  return found;
}

export function field(selector: string): HTMLInputElement {
  const found = document.querySelector<HTMLInputElement>(selector);
  if (!found) throw new Error(`Missing input ${selector}`);
  return found;
}
