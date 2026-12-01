// Settings → the search field above the list of sections: what is typed
// shows, from every section at once, the settings whose name or description
// says it ("lingua", "scorciatoia", "volume"…) — the shortcuts and the pills
// one by one too — with their section's heading;
// clearing it brings back the section that was open.
//
// A word is found at the start of a word only ("tema" never finds
// "sistema"), in the language on screen, in English (the text it was
// translated from) and in a few words of its own (WORDS: "volume" finds
// Sound). A section whose heading or whose sentence under it matches shows
// whole. Otherwise only its matching rows show (a list of rows keeps the ones
// that match), and a section with none is left out. The sections found come
// best first: a heading, then a setting's name, then only a description.
// The changelog is never searched: it is the history of every version, not
// settings. Nothing is rebuilt: the rows are only hidden, with a class of
// their own, so what a section hides by itself stays hidden; the words found
// are marked with a highlight (CSS.highlights), not in the page.

import { N_, sourceText } from "../i18n/i18n";

export const SEARCH_STRINGS = {
  placeholder: N_("Search settings"),
  none: N_("No setting matches “{query}”."),
};

/** Hidden by the search (settings.css), never by anything else. */
const MISS = "search-miss";

/** A section the search never looks in (the changelog). */
export const NO_SEARCH = "data-no-search";

/** The words found, marked by settings.css (::highlight). */
const HIGHLIGHT = "settings-search";

/**
 * Words a setting is also found by, keyed by its English name: what someone
 * may type for it that its name and description never say.
 */
const WORDS: Record<string, string> = {
  // General
  Sound: "volume audio muto mute suonerie effetti",
  Language: "idioma traduzione translation locale",
  [N_("Launch at startup")]: "avvio automatico accensione windows startup autostart boot",
  [N_("Energy saving")]: "batteria battery risparmio energia cpu prestazioni performance",
  [N_("On mains power")]: "batteria battery corrente presa caricatore charger",
  [N_("Weekly recap")]: "statistiche stats cronologia history riepilogo resoconto",
  [N_("Right-click menu")]: "menu contestuale context",
  [N_("Quit Lumo")]: "esci chiudi close exit",
  Wardrobe: "vestiti outfit costume personaggio character aspetto",
  // Island
  [N_("Close the open island")]: "chiusura automatica auto",
  [N_("Open on hover")]: "mouse passaggio hover sopra",
  [N_("Hide when unused")]: "nascondi auto hide bordo",
  [N_("Say what's going on")]: "notifiche notifications avvisi alerts stato status",
  [N_("Show the music playing")]: "spotify musica brani canzoni media player",
  [N_("Allow simple requests from the closed island")]: "approva consenti permessi permissions",
  [N_("Live Activities")]: "attivita attività eventi",
  [N_("Lumo moves")]: "animazioni animations movimento personaggio character",
  [N_("Island lives on")]: "schermo monitor display",
  [N_("Island size")]: "grandezza dimensioni size scala scale zoom",
  [N_("Closed island width")]: "larghezza width stretta",
  [N_("Distance from the edge")]: "margine margin posizione bordo",
  [N_("Icon size")]: "icone grandezza",
  [N_("Put the island back in the centre")]: "centra centro reset posizione",
  // Chat
  [N_("API key")]: "token chiave password credenziali credentials",
  Model: "modelli llm ai ia",
  [N_("Show in the chat")]: "nascondi hide provider",
  [N_("OpenAI-compatible")]: "server custom personalizzato endpoint url",
  [N_("Compact by itself when the context is full")]: "contesto riassumi compatta summary",
  [N_("Show tokens per second")]: "velocita speed token statistiche",
  [N_("The AI names the chats")]: "titoli titles nomi",
  [N_("Show remaining usage in the chat")]: "limiti limits quota consumo",
  // Voice
  Voice: "microfono microphone parlare speak audio",
  Thinking: "ragionamento reasoning effort",
  [N_("Gemini can look at the screen")]: "screenshot schermata schermo",
  Helper: "assistente agente agent",
  // Agents
  [N_("Sign-in")]: "login accedi account",
  [N_("Terminal sessions in the island")]: "hook hooks sessioni",
  [N_("Plan usage")]: "limiti limits quota consumo abbonamento subscription",
  [N_("Status line relay")]: "statusline status line",
  [N_("Progress summaries")]: "avanzamento progresso progress",
  [N_("Show them")]: "background sfondo",
  // Pills & integrations
  [N_("Main tool")]: "editor ide vscode principale",
  Emails: "posta mail gmail inbox",
  [N_("Hide promotional emails")]: "spam newsletter promozioni pubblicita",
  // Shortcuts
  [N_("Mute or unmute Lumo")]: "volume muto mute audio silenzio",
  // Security
  [N_("Default permissions")]: "permessi autorizzazioni consenti approva approvals",
  [N_("Let Claude use the computer")]: "computer use mouse tastiera controllo",
  [N_("Let agents browse the web")]: "browser internet navigare siti",
  [N_("Let local models use a terminal")]: "shell comandi powershell cmd sandbox",
  [N_("Internet in commands")]: "rete network online",
  [N_("Longest a command may take")]: "timeout durata tempo",
  [N_("Search the web for the AI")]: "ricerca google internet search",
  [N_("Images from the web")]: "privacy tracking immagini foto",
  [N_("Email images always")]: "privacy tracking immagini foto",
  [N_("Other chats' files")]: "allegati attachments privacy",
  [N_("Open windows")]: "finestre contesto privacy",
  [N_("Browser tabs")]: "schede tabs contesto privacy",
  // Updates
  [N_("Check when Lumo opens")]: "update aggiornare versione nuova",
  [N_("Beta versions")]: "update aggiornamenti anteprima preview sperimentale",
};

/** Lower case, without accents or extra spaces: "Lingua", "lingua " and "língua" read alike. */
export function normalize(text: string): string {
  return text.normalize("NFD").replace(/[̀-ͯ]/g, "").toLowerCase().replace(/\s+/g, " ").trim();
}

/** Scripts written without spaces between words: there a word is found anywhere. */
const UNSPACED = /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Thai}]/u;

/** The words of a text, split at whatever is not a letter or a digit ("all'isola" is "all" and "isola"). */
function words(text: string): string[] {
  return normalize(text).split(/[^\p{L}\p{N}\p{M}]+/u).filter(Boolean);
}

/**
 * A word as it is looked for: a long one without its last vowel or "s", so
 * the singular finds the plural and back ("scorciatoia", "scorciatoie";
 * "suono", "suoni"; "shortcut", "shortcuts"), never another word ("codex" is
 * not "code").
 */
function stem(word: string): string {
  return word.length >= 5 && /[aeiouys]$/.test(word) ? word.slice(0, -1) : word;
}

/** Whether `word` of a text is found by the query's word `q` (already stemmed). */
function hit(word: string, q: string): boolean {
  return UNSPACED.test(q) ? word.includes(q) : word.startsWith(q);
}

/** Every word of the query starts a word of the text, in any order. */
export function matches(text: string, query: string): boolean {
  const qs = words(query).map(stem);
  if (qs.length === 0) return true;
  const ws = words(text);
  return qs.every((q) => ws.some((w) => hit(w, q)));
}

/**
 * What a search shows or hides one by one: a setting, a shortcut, a pill, an
 * integration. An integration is its switch and its key fields together:
 * hidden one by one, its fields stayed on screen without the name above them.
 */
const ROW_CLASSES = ["setting", "shortcut", "pill-row", "integration"];
/** Rows read whole: the words of each of their parts count, the fields' labels too. */
const BLOCK_CLASSES = ["integration"];
const isRow = (el: Element) => ROW_CLASSES.some((c) => el.classList.contains(c));

/** Every element under `el`, depth first (plain child walks, nothing more). */
function descendants(el: Element): Element[] {
  const out: Element[] = [];
  for (const child of Array.from(el.children)) out.push(child, ...descendants(child));
  return out;
}

/** The rows under `el`, without the rows inside a row: those go with it. */
function rowsIn(el: Element): Element[] {
  const out: Element[] = [];
  for (const child of Array.from(el.children)) {
    if (isRow(child)) out.push(child);
    else out.push(...rowsIn(child));
  }
  return out;
}

/** The text nodes an element shows to read, without the choices of its drop-down lists. */
function textNodes(el: Element): Text[] {
  const out: Text[] = [];
  const walk = (node: Node) => {
    for (const child of Array.from(node.childNodes)) {
      if (child.nodeType === 3) out.push(child as Text);
      else if (child.nodeType === 1 && !["SELECT", "OPTION"].includes((child as Element).tagName)) walk(child);
    }
  };
  walk(el);
  return out;
}

/** The part of a row that is read: a setting's name and description, else all of it. */
function readPart(el: Element): Element {
  const block = BLOCK_CLASSES.some((c) => el.classList.contains(c));
  const own = block ? null : el.classList.contains("setting-text") ? el : descendants(el).find((d) => d.classList.contains("setting-text"));
  return own ?? el;
}

/** A piece of text, with the English it was translated from and its own words (WORDS). */
function withSources(text: string): string {
  const trimmed = text.trim();
  if (!trimmed) return "";
  const source = sourceText(trimmed) ?? trimmed;
  return `${trimmed} ${source === trimmed ? "" : source} ${WORDS[source] ?? ""}`;
}

/** The words an element is found by. */
function readable(el: Element): string {
  return textNodes(readPart(el)).map((n) => withSources(n.textContent ?? "")).join(" ");
}

/** The words of a setting's name, or of a shortcut's: what makes a row a strong match. */
function nameOf(el: Element): string {
  const name = descendants(el).find((d) => d.classList.contains("setting-label") || d.classList.contains("shortcut-name"));
  return name ? readable(name) : "";
}

/** A section's own parts that a search shows or hides one by one. */
function rowsOf(section: Element): Element[] {
  const out: Element[] = [];
  for (const child of Array.from(section.children)) {
    if (child.tagName === "H2") continue;
    // A list of settings: its rows, each on its own.
    const rows = rowsIn(child);
    if (!isRow(child) && rows.length > 0) out.push(...rows);
    else out.push(child);
  }
  return out;
}

/** How well a section matched: settings.css puts the best first (`order`). */
const SCORE = { heading: 3, name: 2, description: 1 } as const;

/**
 * Shows only what matches `query` in `content` (every page's sections), or
 * everything again for an empty query. True when something matches.
 */
export function applySearch(content: Element, query: string): boolean {
  const all = descendants(content);
  for (const el of all) el.classList.remove(MISS);
  for (const el of all) if (el.tagName === "SECTION") (el as HTMLElement).style?.setProperty?.("order", "");
  const marks: Mark[] = [];
  if (!normalize(query)) {
    highlight([], query);
    return true;
  }
  let any = false;
  for (const section of all.filter((el) => el.tagName === "SECTION")) {
    if (section.getAttribute(NO_SEARCH) != null) {
      section.classList.add(MISS);
      continue;
    }
    const head = Array.from(section.children).find((el) => el.tagName === "H2");
    const intro = Array.from(section.children).find((el) => el.classList.contains("section-intro"));
    if ((head && matches(readable(head), query)) || (intro && matches(readable(intro), query))) {
      any = true;
      setOrder(section, head && matches(readable(head), query) ? SCORE.heading : SCORE.description);
      marks.push({ nodes: textNodes(section) });
      continue;
    }
    let score = 0;
    // A group heading that matches shows its whole group; a row that matches
    // shows its group's heading, for context.
    let heading: Element | null = null;
    let groupMatches = false;
    for (const row of rowsOf(section)) {
      // Hidden by its section (a setting that doesn't apply here): never a match.
      if ((row as HTMLElement).hidden) continue;
      if (row.classList.contains("setting-group")) {
        heading = row;
        groupMatches = matches(readable(row), query);
        if (groupMatches) {
          score = Math.max(score, SCORE.name);
          marks.push({ nodes: textNodes(row) });
        } else row.classList.add(MISS);
        continue;
      }
      if (groupMatches || matches(readable(row), query)) {
        score = Math.max(score, matches(nameOf(row), query) ? SCORE.name : SCORE.description);
        heading?.classList.remove(MISS);
        marks.push({ nodes: textNodes(readPart(row)), name: descendants(row).find((d) => d.classList.contains("setting-label") || d.classList.contains("shortcut-name")) });
      } else {
        row.classList.add(MISS);
      }
    }
    // A list whose rows all missed goes too, so no empty frame stays (nor
    // the heading of a group of pills with none left).
    for (const child of descendants(section)) {
      const rows = rowsIn(child);
      if (!isRow(child) && rows.length > 0 && rows.every((r) => r.classList.contains(MISS) || (r as HTMLElement).hidden)) {
        child.classList.add(MISS);
      }
    }
    if (score > 0) {
      any = true;
      setOrder(section, score);
    } else section.classList.add(MISS);
  }
  // A page none of whose sections is left takes no room either.
  for (const page of all.filter((el) => el.classList.contains("page"))) {
    const sections = descendants(page).filter((el) => el.tagName === "SECTION");
    if (sections.length > 0 && sections.every((el) => el.classList.contains(MISS))) page.classList.add(MISS);
  }
  highlight(marks, query);
  return any;
}

function setOrder(section: Element, score: number) {
  (section as HTMLElement).style?.setProperty?.("order", String(-score));
}

/**
 * Text found, to mark: the words of the query in `nodes`, or `name` whole
 * when they are not there (the row was found in English or by WORDS).
 */
interface Mark {
  nodes: Text[];
  name?: Element;
}

/** Marks the words found, or nothing for an empty query. */
function highlight(marks: Mark[], query: string) {
  const css = (globalThis as { CSS?: { highlights?: Map<string, unknown> } }).CSS;
  const Highlight = (globalThis as { Highlight?: new (...ranges: Range[]) => unknown }).Highlight;
  if (!css?.highlights || !Highlight) return;
  const qs = words(query).map(stem);
  const ranges: Range[] = [];
  for (const mark of qs.length > 0 ? marks : []) {
    const before = ranges.length;
    for (const node of mark.nodes) {
      const text = node.textContent ?? "";
      // Word by word, where each starts in the text as it is shown.
      for (const m of text.matchAll(/[\p{L}\p{N}\p{M}]+/gu)) {
        const word = normalize(m[0]);
        const q = qs.find((q) => hit(word, q));
        if (!q) continue;
        // The whole word found; in a script without spaces, only what was typed.
        const at = UNSPACED.test(q) ? word.indexOf(q) : 0;
        const range = document.createRange();
        range.setStart(node, m.index! + at);
        range.setEnd(node, m.index! + (UNSPACED.test(q) ? at + q.length : m[0].length));
        ranges.push(range);
      }
    }
    if (ranges.length === before && mark.name) {
      const range = document.createRange();
      range.selectNodeContents(mark.name);
      ranges.push(range);
    }
  }
  if (ranges.length === 0) css.highlights.delete(HIGHLIGHT);
  else css.highlights.set(HIGHLIGHT, new Highlight(...ranges));
}
