// Runtime translation layer for VStarstrap.
//
// Simplified Chinese (zh-CN) is the source language: the UI text is written in
// Simplified Chinese in the HTML and JavaScript. When another language is
// selected this module translates text nodes and the common text attributes
// (title, placeholder, aria-label, ...) in place, both for static markup and
// for content rendered later by scripts.
//
// Translations come from `i18n-en.js` (hand-written English dictionary keyed by
// the Simplified Chinese source string, including `{0}`-style templates) and
// `i18n-zh-tw.js` (OpenCC tables for Simplified → Traditional, Taiwan usage).

import { en } from './i18n-en.js';
import { CHARS, PHRASES, VARIANTS, TW_PHRASES } from './i18n-zh-tw.js';

export const LANGUAGES = ['zh-CN', 'zh-TW', 'en'];
export const LANGUAGE_NAMES = { 'zh-CN': '简体中文', 'zh-TW': '繁體中文', 'en': 'English' };

const STORAGE_KEY = 'vstarstrap.language';
const CJK = /[\u3400-\u4dbf\u4e00-\u9fff\uf900-\ufaff]/;
const ATTRS = ['title', 'placeholder', 'aria-label', 'aria-description', 'alt', 'aria-valuetext'];

let language = 'zh-CN';
let started = false;
let observer = null;

/* ------------------------------------------------------------------ *
 * Dictionaries
 * ------------------------------------------------------------------ */

const dictionary = new Map();
const wildcardPatterns = [];
const bucketPatterns = new Map();
const suffixPatterns = [];

function escapeRegExp(text) {
  return text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

function compilePattern(key, template) {
  const order = [];
  let source = '';
  for (const part of key.split(/(\{\d+\})/g)) {
    const placeholder = /^\{(\d+)\}$/.exec(part);
    if (placeholder) {
      order.push(Number(placeholder[1]));
      source += '(.*?)';
    } else if (part) {
      source += escapeRegExp(part);
    }
  }
  if (!order.length) return null;
  let regex;
  try {
    regex = new RegExp('^' + source + '$');
  } catch {
    return null;
  }
  // Fragments that start with punctuation (e.g. "· 更新于 {0}", "，{0} 个失败")
  // are pieces appended to a larger string at runtime; they are matched at the
  // end of the text and the remaining prefix is translated separately.
  const fragment = !key.startsWith('{') && !CJK.test(key[0] || '');
  let suffixRegex = null;
  if (fragment) {
    try {
      suffixRegex = new RegExp('^(.*?)' + source + '$');
    } catch {
      suffixRegex = null;
    }
  }
  return {
    key,
    template,
    order,
    regex,
    suffixRegex,
    fragment: Boolean(suffixRegex),
    first: key.startsWith('{') ? '' : key[0]
  };
}

function buildDictionary() {
  if (dictionary.size || wildcardPatterns.length || bucketPatterns.size) return;
  for (const [key, value] of Object.entries(en)) {
    if (/\{\d+\}/.test(key)) {
      const pattern = compilePattern(key, value);
      if (!pattern) continue;
      if (pattern.fragment) suffixPatterns.push(pattern);
      else if (pattern.first) {
        if (!bucketPatterns.has(pattern.first)) bucketPatterns.set(pattern.first, []);
        bucketPatterns.get(pattern.first).push(pattern);
      } else wildcardPatterns.push(pattern);
    } else {
      dictionary.set(key, value);
    }
  }
  suffixPatterns.sort((a, b) => b.key.length - a.key.length);
}

/* ------------------------------------------------------------------ *
 * Traditional Chinese
 * ------------------------------------------------------------------ */

let phraseBuckets = null;

function traditionalBuckets() {
  if (phraseBuckets) return phraseBuckets;
  phraseBuckets = new Map();
  for (const [key, value] of Object.entries(PHRASES)) {
    const first = key[0];
    if (!phraseBuckets.has(first)) phraseBuckets.set(first, []);
    phraseBuckets.get(first).push([key, value]);
  }
  for (const list of phraseBuckets.values()) list.sort((a, b) => b[0].length - a[0].length);
  return phraseBuckets;
}

function toTraditional(text) {
  const buckets = traditionalBuckets();
  let out = '';
  for (let i = 0; i < text.length; ) {
    const candidates = buckets.get(text[i]);
    let matched = false;
    if (candidates) {
      for (const [key, value] of candidates) {
        if (text.startsWith(key, i)) {
          out += value;
          i += key.length;
          matched = true;
          break;
        }
      }
    }
    if (matched) continue;
    const char = text[i];
    out += CHARS[char] || char;
    i += 1;
  }
  // Taiwan-standard variants and terms (small tables).
  let variants = '';
  for (const char of out) variants += VARIANTS[char] || char;
  let final = '';
  for (let i = 0; i < variants.length; ) {
    let best = null;
    for (let length = Math.min(4, variants.length - i); length >= 2; length -= 1) {
      const slice = variants.slice(i, i + length);
      if (TW_PHRASES[slice]) {
        best = slice;
        break;
      }
    }
    if (best) {
      final += TW_PHRASES[best];
      i += best.length;
      continue;
    }
    final += variants[i];
    i += 1;
  }
  return final;
}

/* ------------------------------------------------------------------ *
 * Translation
 * ------------------------------------------------------------------ */

function normalize(text) {
  return text.replace(/\s+/g, ' ').trim();
}

function fillTemplate(pattern, values, depth) {
  return pattern.template.replace(/\{(\d+)\}/g, (token, number) => {
    const index = pattern.order.indexOf(Number(number));
    if (index < 0) return token;
    return translateDeep(values[index], depth + 1);
  });
}

function translateDeep(raw, depth) {
  if (depth > 5 || !raw) return raw;
  const trimmed = raw.trim();
  if (!trimmed || !CJK.test(trimmed)) return raw;
  const leading = raw.slice(0, raw.indexOf(trimmed[0]));
  const trailing = raw.slice(leading.length + trimmed.length);
  const translated = translateCore(normalize(trimmed), depth);
  return leading + translated + trailing;
}

function translateCore(text, depth) {
  const direct = dictionary.get(text);
  if (direct !== undefined) return direct;
  if (!CJK.test(text)) return text;
  const bucket = bucketPatterns.get(text[0]);
  if (bucket) {
    for (const pattern of bucket) {
      const match = pattern.regex.exec(text);
      if (match) return fillTemplate(pattern, match.slice(1), depth);
    }
  }
  for (const pattern of wildcardPatterns) {
    const match = pattern.regex.exec(text);
    if (match) return fillTemplate(pattern, match.slice(1), depth);
  }
  for (const pattern of suffixPatterns) {
    const match = pattern.suffixRegex.exec(text);
    if (!match) continue;
    const prefix = translateDeep(match[1], depth + 1);
    const values = match.slice(2);
    const suffix = pattern.template.replace(/\{(\d+)\}/g, (token, number) => {
      const index = pattern.order.indexOf(Number(number));
      if (index < 0) return token;
      return translateDeep(values[index], depth + 1);
    });
    return prefix + suffix;
  }
  return text;
}

function translateValue(raw, depth = 0) {
  if (language === 'zh-CN' || !raw) return raw;
  if (!CJK.test(raw)) return raw;
  if (language === 'zh-TW') return toTraditional(raw);
  const match = /^(\s*)([\s\S]*?)(\s*)$/.exec(raw);
  const core = match ? match[2] : raw;
  if (!core) return raw;
  const translated = translateCore(normalize(core), depth);
  return match ? match[1] + translated + match[3] : translated;
}

/** Translates a plain string with the current language (for native dialogs). */
export function translateText(text) {
  return typeof text === 'string' ? translateValue(text, 0) : text;
}

/* ------------------------------------------------------------------ *
 * DOM
 * ------------------------------------------------------------------ */

const textRecords = new WeakMap();
const attrRecords = new WeakMap();

function skipped(node) {
  const element = node.nodeType === 1 ? node : node.parentElement;
  return Boolean(element && element.closest('[data-i18n-skip]'));
}

function applyTextNode(node) {
  const value = node.nodeValue;
  if (value === null || value === undefined || skipped(node)) return;
  let record = textRecords.get(node);
  if (!record) {
    if (!CJK.test(value)) return;
    record = { source: value, written: undefined };
    textRecords.set(node, record);
  } else if (value !== record.source && value !== record.written) {
    // The application replaced the text. Non-Chinese content is not ours to
    // translate and must not keep the old source around.
    if (!CJK.test(value)) {
      textRecords.delete(node);
      return;
    }
    record.source = value;
    record.written = undefined;
  }
  const next = translateValue(record.source);
  if (next !== value) {
    record.written = next;
    node.nodeValue = next;
  }
}

function applyAttribute(element, name) {
  const value = element.getAttribute(name);
  if (value === null || value === undefined || skipped(element)) return;
  let map = attrRecords.get(element);
  if (!map) {
    map = new Map();
    attrRecords.set(element, map);
  }
  let record = map.get(name);
  if (!record) {
    if (!CJK.test(value)) return;
    record = { source: value, written: undefined };
    map.set(name, record);
  } else if (value !== record.source && value !== record.written) {
    if (!CJK.test(value)) {
      map.delete(name);
      return;
    }
    record.source = value;
    record.written = undefined;
  }
  const next = translateValue(record.source);
  if (next !== value) {
    record.written = next;
    element.setAttribute(name, next);
  }
}

function walk(root) {
  if (!root) return;
  if (root.nodeType === 3) {
    applyTextNode(root);
    return;
  }
  if (root.nodeType !== 1 && root.nodeType !== 9 && root.nodeType !== 11) return;
  const stack = [root];
  while (stack.length) {
    const node = stack.pop();
    if (node.nodeType === 3) {
      applyTextNode(node);
      continue;
    }
    if (node.nodeType === 1) {
      for (const name of ATTRS) applyAttribute(node, name);
    }
    const children = node.childNodes;
    for (let index = children.length - 1; index >= 0; index -= 1) stack.push(children[index]);
  }
}

function storedLanguage() {
  try {
    const stored = localStorage.getItem(STORAGE_KEY);
    if (LANGUAGES.includes(stored)) return stored;
  } catch {
    /* storage unavailable */
  }
  return 'zh-CN';
}

/* ------------------------------------------------------------------ *
 * Public API
 * ------------------------------------------------------------------ */

export function getLanguage() {
  return language;
}

/**
 * Switches the active language and re-translates the document.
 * `persist` writes the choice to localStorage so other windows pick it up.
 */
export function setLanguage(next, persist = true) {
  if (!LANGUAGES.includes(next)) next = 'zh-CN';
  if (persist) {
    try {
      localStorage.setItem(STORAGE_KEY, next);
    } catch {
      /* storage unavailable */
    }
  }
  if (next === language) {
    if (document.documentElement.lang !== next) document.documentElement.lang = next;
    return;
  }
  language = next;
  if (typeof document !== 'undefined') {
    document.documentElement.lang = next;
    walk(document.documentElement);
  }
}

export function startI18n() {
  if (started || typeof document === 'undefined') return;
  started = true;
  buildDictionary();
  language = storedLanguage();
  document.documentElement.lang = language;
  if (document.documentElement) walk(document.documentElement);
  observer = new MutationObserver(records => {
    for (const record of records) {
      if (record.type === 'characterData') {
        applyTextNode(record.target);
      } else if (record.type === 'attributes') {
        applyAttribute(record.target, record.attributeName);
      } else {
        for (const node of record.addedNodes) walk(node);
      }
    }
  });
  observer.observe(document.documentElement, {
    subtree: true,
    childList: true,
    characterData: true,
    attributes: true,
    attributeFilter: ATTRS
  });
  window.addEventListener('storage', event => {
    if (event.key === STORAGE_KEY && event.newValue) setLanguage(event.newValue, false);
  });
  const sync = () => {
    const stored = storedLanguage();
    if (stored !== language) setLanguage(stored, false);
  };
  window.addEventListener('focus', sync);
  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState === 'visible') sync();
  });
}

if (typeof document !== 'undefined') {
  startI18n();
}
