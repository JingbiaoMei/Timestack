// The app's words in the reader's language, from the Android app's translations (scripts/web_words.py).

export const LANGUAGES = {
  en: 'English', 'zh-Hans': '简体中文', 'zh-Hant': '繁體中文', ja: '日本語', ko: '한국어',
  es: 'Español', pt: 'Português', fr: 'Français', de: 'Deutsch', ru: 'Русский',
};

let words = {};
let rules = new Intl.PluralRules('en');
export let language = 'en';

/** The first of the browser's languages there are words for. */
function preferred() {
  for (const tag of navigator.languages ?? [navigator.language]) {
    const { language: base, script, region } = new Intl.Locale(tag).maximize();
    if (base === 'zh') return script === 'Hant' || ['TW', 'HK', 'MO'].includes(region) ? 'zh-Hant' : 'zh-Hans';
    if (base in LANGUAGES) return base;
  }
  return 'en';
}

export async function setLanguage(tag) {
  language = tag in LANGUAGES ? tag : preferred();
  words = await (await fetch(new URL(`../words/${language}.json`, import.meta.url))).json();
  rules = new Intl.PluralRules(language);
  document.documentElement.lang = language;
}

/** The words called `name`, filled in; a plural takes its form from the first number. */
export function t(name, ...values) {
  let text = words[name];
  if (text && typeof text === 'object') text = text[rules.select(values[0])] ?? text.other;
  if (text === undefined) {
    console.warn(`No words called ${name}`);
    return name;
  }
  let next = 0;
  return text.replace(/%(?:(\d+)\$)?(?:\.(\d))?([dsf%])/g, (_, place, digits, kind) => {
    if (kind === '%') return '%';
    const value = values[place ? place - 1 : next++];
    return kind === 'f' ? value.toLocaleString(language, { minimumFractionDigits: +digits, maximumFractionDigits: +digits }) : String(value);
  });
}

export function duration(seconds) {
  const s = Math.round(seconds);
  if (s < 60) return t('duration_seconds', s);
  return s % 60 ? t('duration_minutes_seconds', Math.floor(s / 60), s % 60) : t('duration_minutes', s / 60);
}
