// Agent and user text on the question board with its http(s) URLs as links (#6180).
import { For, type Component } from "solid-js";

export interface TextPart {
  text: string;
  /** Set only on a link: the normalized http(s) URL it opens. */
  href?: string;
}

// `_` before the scheme is Markdown emphasis, not part of a word.
// `[,;|]` before another scheme separates two URLs. \p{Cc}\p{Cf}: control, bidi, zero-width.
const URL_RUN = /(?:\b|_)https?:\/\/(?:(?![,;|]https?:\/\/)[^\s\p{Cc}\p{Cf}<>"`])+/giu;
const CLOSING = "?!.,:;*_~|'’”»…。，、；：！？）】」』》";
const PAIRS = [["(", ")"], ["[", "]"], ["{", "}"]] as const;

const count = (text: string, char: string): number => text.split(char).length - 1;

/** `run` without the punctuation that closes the sentence around it. */
function trimClosing(run: string): string {
  // Closing brackets without an opening one. Counted once: the run can be 4000 long.
  const extra = new Map<string, number>(
    PAIRS.map(([open, close]) => [close, count(run, close) - count(run, open)]),
  );
  let end = run.length;
  for (; end > 0; end -= 1) {
    const last = run.charAt(end - 1);
    const left = extra.get(last);
    if (left === undefined ? !CLOSING.includes(last) : left <= 0) break;
    if (left !== undefined) extra.set(last, left - 1);
  }
  return run.slice(0, end);
}

function httpHref(url: string): string | undefined {
  try {
    const { protocol, href } = new URL(url);
    return protocol === "http:" || protocol === "https:" ? href : undefined;
  } catch {
    return undefined;
  }
}

/** Splits `text` in order; joining every `text` gives the input back unchanged. */
export function splitLinks(text: string): TextPart[] {
  const parts: TextPart[] = [];
  let end = 0;
  for (const match of text.matchAll(URL_RUN)) {
    const skip = match[0].startsWith("_") ? 1 : 0;
    const start = match.index + skip;
    const url = trimClosing(match[0].slice(skip));
    const href = httpHref(url);
    if (!href) continue;
    if (start > end) parts.push({ text: text.slice(end, start) });
    parts.push({ text: url, href });
    end = start + url.length;
  }
  if (end < text.length) parts.push({ text: text.slice(end) });
  return parts;
}

const LinkedText: Component<{ text: string }> = (props) => (
  <For each={splitLinks(props.text)}>
    {(part) => part.href
      ? (
        <a
          class="qb-link"
          href={part.href}
          title={part.href}
          target="_blank"
          rel="noopener noreferrer"
          draggable={false}
          onClick={(e) => e.stopPropagation()}
        >
          {part.text}
        </a>
      )
      : part.text}
  </For>
);

export default LinkedText;
