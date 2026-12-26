export type PluralMessage = Readonly<
  { other: string } & Partial<Record<Exclude<Intl.LDMLPluralRule, "other">, string>>
>;
export type Message = string | PluralMessage;
export type Translations<Key extends string> = Readonly<
  Partial<Record<Key, Readonly<{ source: Message; text: Message }>>>
>;
