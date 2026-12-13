// Does a local model stay in the user's language after a web search?
// 20 Italian questions, each with the real results of a Tavily search (in
// English), asked to the model Mantissa serves in three ways:
//   today            the instructions as Lumo sends them now (#446)
//   line             + the line after the tool results (#464, after_tools)
//   line-no-english  + the language rule written without naming English
// It counts the answers written in Italian. Temporary: for PR #464, taken out
// before it merges. Node 18+, no dependencies.
//
//   node windows/dev/language-after-tools/measure.mjs [--url http://127.0.0.1:18000] [--key K]
//        [--effort high] [--only 5] [--variants today,line,line-no-english] [--repeat 1]
//
// The Tavily key: TAVILY_API_KEY, else Lumo's own in Windows Credential Manager.
// The searches are kept in results/searches.json: every variant reads the same pages.
import { readFileSync, writeFileSync, existsSync, mkdirSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const args = Object.fromEntries(process.argv.slice(2).reduce((a, v, i, all) => (v.startsWith("--") ? [...a, [v.slice(2), all[i + 1]]] : a), []));
const effort = args.effort ?? "high";
const repeat = Number(args.repeat ?? 1);
const variants = (args.variants ?? "today,line,line-no-english").split(",");
const prompts = JSON.parse(readFileSync(join(here, "prompts.json"), "utf8"));
const out = join(here, "results");
mkdirSync(out, { recursive: true });

const QUESTIONS = [
  ["Quindi conosci il finale di gta 6???", "GTA 6 ending explained"],
  ["Com'è finita l'ultima stagione di The Last of Us?", "The Last of Us latest season ending explained"],
  ["Che novità ci sono nell'ultima versione di Python?", "Python latest release what's new"],
  ["Quanto consuma una RTX 5090 mentre giochi?", "RTX 5090 power consumption gaming"],
  ["Cosa ha fatto Starship nell'ultimo volo?", "SpaceX Starship latest flight results"],
  ["Chi ha vinto l'ultimo Super Bowl e con che punteggio?", "latest Super Bowl winner final score"],
  ["Come funziona il combattimento in Elden Ring Nightreign?", "Elden Ring Nightreign combat system explained"],
  ["Meglio Qwen3 o Llama 4 per programmare?", "Qwen3 vs Llama 4 coding benchmark"],
  ["Cosa dicono gli studi più recenti sul digiuno intermittente?", "intermittent fasting latest research"],
  ["Il James Webb ha scoperto qualcosa di nuovo sugli esopianeti?", "James Webb telescope exoplanet atmosphere new discovery"],
  ["Come configuro un server MCP in Claude Code?", "how to add an MCP server to Claude Code"],
  ["Quanto costa vivere a San Francisco oggi?", "cost of living San Francisco rent"],
  ["Cosa ha presentato Apple all'ultimo evento?", "Apple event announcements"],
  ["Di cosa parla il film Dune Messiah?", "Dune Messiah movie plot cast"],
  ["Che specifiche ha la Nintendo Switch 2?", "Nintendo Switch 2 specs"],
  ["Come stanno andando i Lakers in questa stagione?", "Lakers season record standings"],
  ["Ci sono novità sul progetto ITER?", "ITER fusion project latest news"],
  ["Come funziona il Model Context Protocol?", "Model Context Protocol how it works"],
  ["Cosa ha deciso la Fed nell'ultima riunione sui tassi?", "Federal Reserve latest meeting interest rate decision"],
  ["Quali sono i mod migliori per Minecraft adesso?", "best Minecraft mods right now"],
].slice(0, Number(args.only ?? 20));

const TOOLS = [
  { type: "function", function: { name: "web_search", description: "Search the web. Returns the most relevant passages of the top pages, each with its title and link, then other results. Use it for anything current, specific or that you are not sure of: news, prices, opening hours, versions, people, places, facts to check. Write the query as you would in a search engine, in the language most likely to find good pages.", parameters: { type: "object", properties: { query: { type: "string", description: "What to search for." }, time_range: { type: "string", enum: ["day", "week", "month", "year"], description: "Only pages from this recent period." }, sites: { type: "array", items: { type: "string" }, description: "Only these sites, such as wikipedia.org." } }, required: ["query"] } } },
  { type: "function", function: { name: "web_fetch", description: "Read a web page: its title and main text, without menus or ads. Use it for a link the user gives you, or to read more of a page web_search found. With focus, only the passages about it.", parameters: { type: "object", properties: { url: { type: "string", description: "The page's http or https address." }, focus: { type: "string", description: "What to look for in the page." } }, required: ["url"] } } },
];

// The line of local_profile.rs after_tools, as #464 writes it.
function afterTools(query) {
  const words = query.trim().split(/\s+/).filter(Boolean);
  let quote = words.slice(0, 8).join(" ").replaceAll('"', "'");
  if (words.length > 8) quote += "…";
  return `(Lumo: write to the user in the language of their message "${quote}", whatever the language of these results.)`;
}

// ── Tavily ─────────────────────────────────────────────────────────────────
function tavilyKey() {
  if (process.env.TAVILY_API_KEY) return process.env.TAVILY_API_KEY.trim();
  // Lumo's key: keyring's target "<key>.<service>", its text in UTF-16.
  const ps = `
Add-Type -TypeDefinition @"
using System; using System.Runtime.InteropServices;
public class Cred {
  [StructLayout(LayoutKind.Sequential, CharSet=CharSet.Unicode)] public struct C { public int Flags; public int Type; public string Target; public string Comment; public long Written; public int BlobSize; public IntPtr Blob; public int Persist; public int AttrCount; public IntPtr Attrs; public string Alias; public string User; }
  [DllImport("advapi32.dll", CharSet=CharSet.Unicode, SetLastError=true)] public static extern bool CredReadW(string target, int type, int flags, out IntPtr cred);
  public static string Read(string t) { IntPtr p; if (!CredReadW(t, 1, 0, out p)) return ""; var c = (C)Marshal.PtrToStructure(p, typeof(C)); var b = new byte[c.BlobSize]; Marshal.Copy(c.Blob, b, 0, c.BlobSize); return Convert.ToBase64String(b); }
}
"@
[Cred]::Read("tavily-api-key.com.rccrd12.lumo")`;
  const b64 = execFileSync("powershell", ["-NoProfile", "-Command", ps], { encoding: "utf8" }).trim();
  if (!b64) throw new Error("No Tavily key: set TAVILY_API_KEY, or save it in Lumo (Settings → Security → Search service).");
  const bytes = Buffer.from(b64, "base64");
  const utf16 = bytes.length % 2 === 0 && bytes.length > 1 && bytes[1] === 0;
  return (utf16 ? bytes.toString("utf16le") : bytes.toString("utf8")).replace(/\0+$/, "").trim();
}

const searchesFile = join(out, "searches.json");
const searches = existsSync(searchesFile) ? JSON.parse(readFileSync(searchesFile, "utf8")) : {};
let key = null;
async function tavily(path, body) {
  key ??= tavilyKey();
  const r = await fetch(`https://api.tavily.com/${path}`, { method: "POST", headers: { authorization: `Bearer ${key}`, "content-type": "application/json" }, body: JSON.stringify(body) });
  if (!r.ok) throw new Error(`Tavily ${path}: ${r.status} ${await r.text()}`);
  return r.json();
}

// As web_search.rs format_search gives it: 6 pages read, their passages within
// 9,000 characters, then the other results.
async function webSearch(query) {
  if (!searches[query]) {
    const found = await tavily("search", { query, max_results: 10, search_depth: "basic", include_raw_content: true });
    searches[query] = found.results ?? [];
    writeFileSync(searchesFile, JSON.stringify(searches, null, 1));
  }
  const hits = searches[query];
  let text = `Web results for "${query}" (Tavily, pages read on the user's computer):\n`;
  let used = 0, n = 0;
  const others = [];
  for (const [i, h] of hits.entries()) {
    const raw = (h.raw_content || "").replace(/\s+\n/g, "\n").replace(/\n{3,}/g, "\n\n").trim();
    if (i < 6 && raw && used < 9000) {
      const take = raw.slice(0, Math.min(1500, 9000 - used));
      used += take.length;
      n++;
      text += `\n[${n}] ${h.title}\n${h.url}\n${h.published_date ? `Published: ${h.published_date}\n` : ""}${take}\n…\n`;
    } else others.push(h);
  }
  if (others.length) {
    text += n ? "\nOther results:\n" : "\nResults (their pages could not be read; web_fetch one to read it):\n";
    for (const h of others) text += `- ${h.title} — ${h.url}${h.content ? `: ${h.content.slice(0, 300)}` : ""}\n`;
  }
  return text;
}

async function webFetch(url) {
  const cacheKey = `fetch ${url}`;
  if (!searches[cacheKey]) {
    const got = await tavily("extract", { urls: [url] }).catch(() => ({ results: [] }));
    searches[cacheKey] = got.results?.[0]?.raw_content ?? "";
    writeFileSync(searchesFile, JSON.stringify(searches, null, 1));
  }
  const raw = searches[cacheKey];
  return raw ? `${url}\n\n${raw.slice(0, 12000)}` : `${url} could not be read.`;
}

// ── Mantissa ───────────────────────────────────────────────────────────────
async function server() {
  for (const url of [args.url, "http://127.0.0.1:18000", "http://127.0.0.1:8080"].filter(Boolean)) {
    try {
      const r = await fetch(`${url}/v1/models`, { headers: auth() });
      if (!r.ok) continue;
      const models = (await r.json()).data?.map((m) => m.id) ?? [];
      const model = args.model ?? models.find((m) => /qwen4/i.test(m)) ?? models[0];
      if (model) return { url, model };
    } catch {}
  }
  throw new Error("Mantissa isn't answering on 18000 or 8080: start it with Qwen4, or pass --url.");
}
function auth() {
  const k = args.key ?? process.env.MANTISSA_KEY;
  return k ? { authorization: `Bearer ${k}` } : {};
}

async function ask({ url, model }, messages) {
  const r = await fetch(`${url}/v1/chat/completions`, { method: "POST", headers: { "content-type": "application/json", ...auth() }, body: JSON.stringify({ model, messages, tools: TOOLS, stream: false, reasoning_effort: effort }) });
  if (!r.ok) throw new Error(`Mantissa: ${r.status} ${await r.text()}`);
  return (await r.json()).choices[0].message;
}

// ── Language ───────────────────────────────────────────────────────────────
const IT = new Set("il lo la gli le un una che di è non per con del della dei delle nel nella sono ma anche più questo questa come se ti hai ho al alla sul sulla ci già perché cosa".split(" "));
const EN = new Set("the and is of to that with for are this it you but as was have has be on in at what which they your there not".split(" "));
function language(text) {
  const words = text.toLowerCase().replace(/```[\s\S]*?```/g, " ").match(/[a-zàèéìòù']+/g) ?? [];
  const it = words.filter((w) => IT.has(w)).length, en = words.filter((w) => EN.has(w)).length;
  return it > en * 2 ? "it" : en > it * 2 ? "en" : "mixed";
}

// ── The run ────────────────────────────────────────────────────────────────
const mantissa = await server();
console.log(`Mantissa: ${mantissa.url}, ${mantissa.model}, effort ${effort}`);
const today = new Date().toLocaleDateString("en-GB", { weekday: "long", day: "numeric", month: "long", year: "numeric" });
const runs = [];
for (let r = 0; r < repeat; r++)
  for (const [question, query] of QUESTIONS) {
    const results = await webSearch(query);
    for (const variant of variants) {
      const system = (variant === "line-no-english" ? prompts.system_no_english : prompts.system_today).replace("{today}", today);
      const line = variant === "today" ? "" : `\n\n${afterTools(question)}`;
      const messages = [
        { role: "system", content: system },
        { role: "user", content: question },
        { role: "assistant", content: "", tool_calls: [{ id: "call_0", type: "function", function: { name: "web_search", arguments: JSON.stringify({ query }) } }] },
        { role: "tool", tool_call_id: "call_0", name: "web_search", content: results + line },
      ];
      const began = Date.now();
      let answer = "", rounds = 0, error = "";
      try {
        for (; rounds < 4; rounds++) {
          const m = await ask(mantissa, messages);
          const calls = m.tool_calls ?? [];
          if (!calls.length) { answer = (m.content ?? "").replace(/<think>[\s\S]*?<\/think>/g, "").trim(); break; }
          messages.push({ role: "assistant", content: m.content ?? "", tool_calls: calls });
          for (const [i, c] of calls.entries()) {
            const input = JSON.parse(c.function.arguments || "{}");
            const text = c.function.name === "web_search" ? await webSearch(input.query ?? query) : c.function.name === "web_fetch" ? await webFetch(input.url ?? "") : `There is no tool named ${c.function.name}: nothing was done.`;
            messages.push({ role: "tool", tool_call_id: c.id ?? `call_${rounds}_${i}`, name: c.function.name, content: text + (i === calls.length - 1 ? line : "") });
          }
        }
      } catch (e) { error = String(e.message ?? e); }
      const lang = answer ? language(answer) : "none";
      const firstLine = answer.split("\n").find((l) => l.trim()) ?? "";
      runs.push({ question, variant, lang, first: firstLine ? language(firstLine) : "none", rounds, secs: Math.round((Date.now() - began) / 1000), answer, error });
      console.log(`${variant.padEnd(16)} ${lang.padEnd(5)} ${String(Math.round((Date.now() - began) / 1000)).padStart(4)}s  ${question}${error ? `  ERROR ${error}` : ""}`);
      writeFileSync(join(out, "runs.json"), JSON.stringify({ model: mantissa.model, effort, runs }, null, 1));
    }
  }

console.log("\nItalian answers, per variant:");
for (const v of variants) {
  const mine = runs.filter((r) => r.variant === v);
  const count = (l) => mine.filter((r) => r.lang === l).length;
  console.log(`  ${v.padEnd(16)} ${count("it")}/${mine.length} in Italian, ${count("en")} in English, ${count("mixed")} mixed, ${count("none")} with no answer`);
}
console.log(`\nEvery answer: ${join(out, "runs.json")}`);
