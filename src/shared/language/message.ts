import type { Message, Translations } from "./catalog";
import { statusBar as enStatusBar } from "./en/statusBar";
import { statusBar as esStatusBar } from "./es/statusBar";
import { welcome as enWelcome } from "./en/welcome";
import { welcome as esWelcome } from "./es/welcome";

export const ENGLISH = { ...enStatusBar, ...enWelcome };
export type MessageKey = keyof typeof ENGLISH;
export const TRANSLATIONS = {
  es: { ...esStatusBar, ...esWelcome },
} satisfies Record<string, Translations<MessageKey>>;
export type LanguageCode = "en" | keyof typeof TRANSLATIONS;
export type MessageValues = Readonly<Record<string, string | number>>;

type Names<Text> = Text extends `${string}{${infer Name}}${infer Rest}`
  ? Name | Names<Rest>
  : never;
type PlainArgs<Text> = [Names<Text>] extends [never] ? [] : [values: Record<Names<Text>, string>];
type PluralArgs<Forms> = [
  values: { count: number } & Record<Exclude<Names<Forms[keyof Forms]>, "count">, string>,
];
export type MessageArgs<Key extends MessageKey> = (typeof ENGLISH)[Key] extends string
  ? PlainArgs<(typeof ENGLISH)[Key]>
  : PluralArgs<(typeof ENGLISH)[Key]>;

export function formatMessage(message: Message, code: string, values: MessageValues): string {
  const text =
    typeof message === "string"
      ? message
      : (message[new Intl.PluralRules(code).select(Number(values.count))] ?? message.other);
  return text.replace(/\{(\w+)\}/g, (slot, name: string) => String(values[name] ?? slot));
}

export function resolveMessage(
  key: MessageKey,
  code: LanguageCode,
  values: MessageValues,
  translations: Readonly<Partial<Record<string, Translations<MessageKey>>>> = TRANSLATIONS,
): string {
  const translation = translations[code]?.[key];
  return translation
    ? formatMessage(translation.text, code, values)
    : formatMessage(ENGLISH[key], "en", values);
}
