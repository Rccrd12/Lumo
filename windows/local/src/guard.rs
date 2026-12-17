// What local models get wrong, caught: a tool call written as text, a change
// said but not made, arguments that aren't JSON; and how long an answer may be.

use serde_json::{json, Value};

/// Whether the user asks for a change to a file (or for something written,
/// a new file included: "Mi crei un file python che…").
/// A word said not to be done ("Non modificare niente") asks for nothing.
pub fn asks_change(query: &str) -> bool {
    said(query, &[
        "modific", "scriv", "aggiung", "cambi", "cancell", "rimuov", "togli", "salva", "corregg", "sistem", "aggiorn", "riscriv", "allung", "accorc",
        "crea", "crei", "genera", "un file", "uno script", "edit", "write", "add ", "change", "delete", "remove", "save", "fix", "update", "rewrite",
        "creat", "generat", "a file", "a script", "modif", "écri", "ajout", "crée", "créer", "escrib", "añad", "cambia",
    ])
}

/// Whether an answer says, in the first person, that a file was changed
/// ("non ho modificato nulla" says it wasn't).
pub fn claims_change(text: &str) -> bool {
    said_words(text, &[
        "ho modificato", "ho scritto", "ho salvato", "ho aggiornato", "ho aggiunto", "ho sovrascritto", "ho cancellato", "ho riscritto", "ho corretto",
        "è stato modificato", "è stata modificata", "è stato aggiornato", "è stata aggiornata",
        "i modified", "i've modified", "i have modified", "i updated", "i've updated", "i have updated", "i wrote", "i've written", "i saved",
        "i've saved", "i added", "i've added", "i changed", "i've changed", "has been updated", "has been modified", "j'ai modifié", "he modificado",
    ])
}

/// Whether an answer says that a file was made, in any person: Qwen wrote a
/// script in its answer, then "Il file è pronto nella cartella della chat",
/// with no tool called and no file anywhere.
pub fn claims_file(text: &str) -> bool {
    said_words(text, &[
        "il file è pronto", "lo script è pronto", "file è pronto nella", "è pronto nella cartella", "è pronta nella cartella", "è stato creato",
        "è stata creata", "è stato salvato", "è stata salvata", "è stato scritto", "è stato generato", "file creato", "file salvato", "l'ho creato",
        "l'ho salvato", "l'ho scritto", "ho creato il file", "ho creato lo script", "ho salvato il file", "ho scritto il file", "the file is ready",
        "the script is ready", "is ready in the chat", "has been created", "has been saved", "has been written", "file created", "file saved",
        "i've created the file", "i created the file", "i've saved the file", "i saved the file", "i've written the file", "i wrote the file",
        "le fichier est prêt", "el archivo está listo",
    ])
}

/// Whether an answer says, in the first person, that something was done:
/// a file changed or made, a timer set, a folder listened to, a mail written.
pub fn claims_done(text: &str) -> bool {
    claims_change(text)
        || claims_file(text)
        || said_words(text, &[
            "ho impostato", "ho attivato", "ho messo", "ho creato", "ho programmato", "ho iniziato", "ho avviato", "ho preparato", "ho inviato", "ho mandato",
            "ti avviserò", "ti avviso io", "i've set", "i have set", "i set up", "i've created", "i created", "i've started", "i started", "i'll let you know",
            "i will let you know", "i'll notify", "i've sent", "i sent",
            // A search said made with no call ("I searched in three languages, nothing").
            "ho cercato", "ho fatto una ricerca", "ho fatto diverse ricerche", "ho fatto delle ricerche", "ho riprovato a cercare", "i searched",
            "i've searched", "i have searched", "i looked it up",
        ])
}

/// The words that say a thing is not so, or not to be done.
const NEGATIONS: &[&str] = &[
    "non", "nessun", "nessuno", "nessuna", "niente", "nulla", "senza", "né", "mai", "nemmeno", "neanche", "neppure", "not", "no", "never", "nothing",
    "none", "nor", "neither", "without", "pas", "rien", "jamais", "sans", "ni", "sin", "nunca", "nada", "ningún", "ninguno", "ninguna",
];

/// The words that open a clause of their own, as a comma does ("Non ho
/// toccato i test ma ho corretto il bug").
const BUT: &[&str] = &["ma", "però", "but", "however", "mais", "pero"];

/// Whether `text` says one of `words` (lowercase; parts of words too), and
/// not after a negation of its own clause: "Non modificare niente" doesn't
/// ask for a change, "Ho corretto i bug, non ho modificato i test" says one.
fn said(text: &str, words: &[&str]) -> bool {
    let t = text.to_lowercase();
    words.iter().any(|w| t.match_indices(w).any(|(at, _)| !negated(&t[..at])))
}

/// Like `said`, but each of `words` only as whole words: "i sent" is not in
/// "si sentiva" nor in "i sentieri", "ho messo" not in "cho messo".
fn said_words(text: &str, words: &[&str]) -> bool {
    let t = text.to_lowercase();
    let bound = |c: Option<char>| !c.is_some_and(char::is_alphanumeric);
    words.iter().any(|w| {
        t.match_indices(w).any(|(at, _)| bound(t[..at].chars().next_back()) && bound(t[at + w.len()..].chars().next()) && !negated(&t[..at]))
    })
}

/// Whether the clause that `before` ends with (from the last , . ; : ! ? or
/// line break, or the last "but") has a negation in it. A dot with a letter
/// or digit right after it is part of a name (`main.rs`), not a clause's end.
fn negated(before: &str) -> bool {
    let bytes = before.as_bytes();
    let start = before
        .char_indices()
        .rev()
        .find(|&(i, c)| matches!(c, ',' | '.' | ';' | ':' | '!' | '?' | '\n') && !(c == '.' && bytes.get(i + 1).is_some_and(u8::is_ascii_alphanumeric)))
        .map_or(0, |(i, c)| i + c.len_utf8());
    let clause = &before[start..];
    let words: Vec<&str> = clause.split(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '’')).filter(|w| !w.is_empty()).collect();
    let clause = words.rsplit(|w| BUT.contains(w)).next().unwrap_or_default();
    clause.iter().any(|w| NEGATIONS.contains(w) || w.ends_with("n't") || w.ends_with("n’t"))
}

/// Whether a short answer only says what the model is about to do ("Let me
/// read the file first."), and stops there.
pub fn announces(text: &str) -> bool {
    let t = text.trim().to_lowercase();
    if t.is_empty() || t.chars().count() > 300 {
        return false;
    }
    let t = t.replace("let me know", "").replace("fammi sapere", "");
    [
        "let me ", "i'll first", "i will first", "i'll now", "i will now", "now i'll", "i'm going to", "first, i", "first i ", "lasciami ", "fammi ",
        "prima leggo", "ora leggo", "adesso leggo", "leggo prima", "procedo a", "procedo con", "sto per ", "vado a ", "ora controllo", "adesso controllo",
        "ora apro", "ora copio", "adesso copio", "cerco subito", "ora cerco", "adesso cerco", "riprovo subito", "lo faccio subito", "lo leggo", "ora lo ", "adesso lo ", "poi lo ", "poi riscriv", "poi modific", "poi cambi",
    ]
    .iter()
    .any(|w| t.contains(w))
}

/// The longest answer to ask for: most of what the context leaves past the
/// prompt (`taken` tokens, a rough count), between 2 048 and 131 072 tokens;
/// 8 192 when the context isn't known. A model that reasons at length (a
/// whole program at a high effort) can think past 32 768 tokens before its
/// first word: the ceiling only stops one that never ends.
pub fn answer_room(context: u64, taken: u64) -> u64 {
    if context == 0 {
        return 8_192;
    }
    (context.saturating_sub(taken) * 4 / 5).clamp(2_048, 131_072)
}

/// The tool of `names` that `text` writes as a line of its own (`[[name …]]`
/// or `[name(…)]`) instead of calling it.
pub fn written_call(text: &str, names: &[String]) -> Option<String> {
    let mut rest = text;
    while let Some(at) = rest.find('[') {
        let after = rest[at..].trim_start_matches('[').trim_start();
        if let Some(name) = names.iter().find(|n| {
            after.starts_with(n.as_str()) && after[n.len()..].starts_with(|c: char| c.is_whitespace() || c == '(' || c == ':' || c == '{' || c == '"')
        }) {
            return Some(name.clone());
        }
        rest = &rest[at + 1..];
    }
    None
}

/// `text` after what `message` says, as its last words.
pub fn append_text(message: &mut Value, text: &str) {
    match &mut message["content"] {
        Value::String(s) => {
            s.push_str("\n\n");
            s.push_str(text);
        }
        Value::Array(parts) => parts.push(json!({ "type": "text", "text": text })),
        _ => {}
    }
}

/// Takes the pictures out of the last message of `body` (its text stays),
/// for a server that refused them. Whether there were any.
pub fn without_images(body: &mut Value) -> bool {
    let Some(last) = body["messages"].as_array_mut().and_then(|m| m.last_mut()) else { return false };
    // The browser's screenshots aren't the user's (`without_pictures`).
    if is_pictures(last) {
        return false;
    }
    let Some(parts) = last["content"].as_array() else { return false };
    if !parts.iter().any(|p| p["type"] == "image_url") {
        return false;
    }
    let text: Vec<&str> = parts.iter().filter(|p| p["type"] == "text").filter_map(|p| p["text"].as_str()).collect();
    last["content"] = json!(text.join("\n\n"));
    true
}

/// The first words of the message that brings a round's screenshots.
pub const PICTURES: &str = "The screenshots the browser tools just took, in the order they were called.";
/// What stands in their place for a model that refused them.
pub const NO_PICTURES: &str = "(The browser's screenshots can't be shown to this model: use browser_read to see a page as text.)";

/// A round's screenshots (PNG, base64), as one user message after its tool
/// answers, each named by its place ("Screenshot 2:"), so leaving the older
/// ones out never makes a picture pass for another call's.
pub fn pictures_message(pictures: &[String]) -> Value {
    let mut parts = vec![json!({ "type": "text", "text": PICTURES })];
    for (k, png) in pictures.iter().enumerate() {
        parts.push(json!({ "type": "text", "text": format!("Screenshot {}:", k + 1) }));
        parts.push(json!({ "type": "image_url", "image_url": { "url": format!("data:{};base64,{png}", picture_mime(png)) } }));
    }
    json!({ "role": "user", "content": parts })
}

/// The type of a picture a tool gave (base64), by its first bytes: the
/// browser's screenshots are PNG, a picture a project's coordinator read
/// (read_file) may be a JPEG, a GIF or a WebP too. PNG when it says nothing else.
pub fn picture_mime(base64: &str) -> &'static str {
    if base64.starts_with("/9j/") {
        "image/jpeg"
    } else if base64.starts_with("R0lGOD") {
        "image/gif"
    } else if base64.starts_with("UklGR") {
        "image/webp"
    } else {
        "image/png"
    }
}

/// How many of the browser's screenshots a request carries at most: the
/// newest, so a long turn doesn't grow past what a server takes.
pub const MAX_PICTURES: usize = 6;
/// How many stay once there are more: the older ones go all at once, not one
/// a round. Taking a picture out changes the prompt where it was, and the
/// server reads everything after that again (its cache of the prompt ends
/// there): once every few screenshots, not after each one.
pub const KEEP_PICTURES: usize = 3;

/// How many screenshots of the browser the request carries.
pub fn pictures_in(body: &Value) -> usize {
    let Some(messages) = body["messages"].as_array() else { return 0 };
    messages.iter().filter(|m| is_pictures(m)).filter_map(|m| m["content"].as_array()).flatten().filter(|p| p["type"] == "image_url").count()
}
/// What stands in the place of screenshots left out for that.
const EARLIER_PICTURES: &str = "(Its screenshot was left out to keep the request small: take another to see the page now.)";

fn is_pictures(m: &Value) -> bool {
    m["role"] == "user" && m.pointer("/content/0/text").and_then(Value::as_str) == Some(PICTURES)
}

/// Whether the request carries screenshots of the browser.
pub fn has_pictures(body: &Value) -> bool {
    body["messages"].as_array().is_some_and(|m| m.iter().any(is_pictures))
}

/// Says `note` at the end of the tool's answer before message `i` (where the
/// pictures were), so no user message is left between tool answers and the next call.
fn note_before(messages: &mut [Value], i: usize, note: &str) {
    if let Some(tool) = i.checked_sub(1).and_then(|j| messages.get_mut(j)).filter(|m| m["role"] == "tool") {
        let text = tool["content"].as_str().unwrap_or_default();
        if !text.ends_with(note) {
            tool["content"] = json!(format!("{text}\n\n{note}"));
        }
    }
}

/// The screenshots of the request taken out, a model that sees no pictures
/// (or a server that takes no message of the user's after tool answers)
/// having refused them, and said in words in the tools' answers: whether there were any.
pub fn without_pictures(body: &mut Value) -> bool {
    let Some(messages) = body["messages"].as_array_mut() else { return false };
    let mut changed = false;
    let mut i = 0;
    while i < messages.len() {
        if is_pictures(&messages[i]) {
            note_before(messages, i, NO_PICTURES);
            messages.remove(i);
            changed = true;
        } else {
            i += 1;
        }
    }
    changed
}

/// Only the newest `keep` screenshots stay in the request; the older ones
/// are taken out (each with its name), said in words: in the message where
/// some stay, in the tools' answers where none does.
pub fn keep_last_pictures(body: &mut Value, keep: usize) {
    let Some(messages) = body["messages"].as_array_mut() else { return };
    let mut kept = 0;
    let mut i = messages.len();
    while i > 0 {
        i -= 1;
        if !is_pictures(&messages[i]) {
            continue;
        }
        let parts = messages[i]["content"].as_array().cloned().unwrap_or_default();
        let room = keep.saturating_sub(kept);
        let images = parts.iter().filter(|p| p["type"] == "image_url").count();
        if images <= room {
            kept += images;
            continue;
        }
        kept = keep;
        if room == 0 {
            note_before(messages, i, EARLIER_PICTURES);
            messages.remove(i);
            continue;
        }
        // The newest of the message are its last ones: the first ones go,
        // each with the name before it.
        let mut drop = images - room;
        let mut left: Vec<Value> = Vec::new();
        for part in parts {
            if part["type"] == "image_url" && drop > 0 {
                drop -= 1;
                if left.last().is_some_and(|p| p["type"] == "text" && p["text"].as_str().is_some_and(|t| t.starts_with("Screenshot "))) {
                    left.pop();
                }
                continue;
            }
            left.push(part);
        }
        if !left.iter().any(|p| p["text"] == EARLIER_SOME) {
            left.insert(1, json!({ "type": "text", "text": EARLIER_SOME }));
        }
        messages[i]["content"] = json!(left);
    }
}

/// What a message of screenshots says when its first ones were left out.
const EARLIER_SOME: &str = "(The first of these were left out to keep the request small: each one left is named by its call's place.)";

/// The input of a call from its arguments (a JSON text): `{}` when there are
/// none, None when they aren't a JSON object (cut off, or made up).
pub fn call_input(arguments: &str) -> Option<Value> {
    if arguments.trim().is_empty() {
        return Some(json!({}));
    }
    serde_json::from_str::<Value>(arguments).ok().filter(Value::is_object)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_goes_with_its_own_type() {
        assert_eq!(picture_mime("iVBORw0KGgo"), "image/png");
        assert_eq!(picture_mime("/9j/4AAQ"), "image/jpeg");
        assert_eq!(picture_mime("R0lGODlh"), "image/gif");
        assert_eq!(picture_mime("UklGRiQAAABXRUJQ"), "image/webp");
        let message = pictures_message(&["/9j/4AAQ".into()]);
        assert_eq!(message["content"][2]["image_url"]["url"], "data:image/jpeg;base64,/9j/4AAQ");
    }

    #[test]
    fn a_change_said_but_not_made_is_noticed() {
        assert!(asks_change("Puoi modificarlo aggiungendoci qualche dettaglio?"));
        assert!(!asks_change("Me lo leggi?"));
        assert!(claims_change("Ho modificato proprio quella copia con il testo allungato."));
        assert!(!claims_change("Ecco cosa contiene il file."));
        assert_eq!(answer_room(0, 100), 8_192);
        assert_eq!(answer_room(32_768, 2_768), 24_000);
        assert_eq!(answer_room(8_192, 7_000), 2_048);
        // 64K: about 51K, past the 32K a long reasoning used to be cut at.
        assert_eq!(answer_room(65_536, 1_536), 51_200);
        assert_eq!(answer_room(1_048_576, 0), 131_072);
    }

    #[test]
    fn a_change_said_not_to_be_made_or_not_made_is_no_change() {
        // A change the user says not to make, and an answer that says none was made.
        assert!(!asks_change("Leggi il progetto in C:\\Users\\r\\lumo-bench e spiegami cosa fa, file per file. Non modificare niente."));
        assert!(!asks_change("Don't change anything, just tell me what it does."));
        assert!(!asks_change("Riassumi il file senza cambiare il resto"));
        assert!(!asks_change("Do not edit it: read it"));
        // The dot of a file name doesn't end the clause of its negation.
        assert!(!asks_change("Don't touch main.rs or change anything"));
        assert!(!asks_change("Do not edit README.md or add anything"));
        assert!(!asks_change("Non toccare main.rs e non modificare niente"));
        assert!(!claims_change("Ecco cosa fa ogni file. Come richiesto non ho modificato nulla. Se vuoi che sistemi questi bug, dimmelo."));
        assert!(!claims_change("Nessun file è stato modificato."));
        assert!(!claims_change("I haven't changed anything, and I didn't save it either."));
        assert!(!claims_done("Non ho impostato nessun timer."));
        assert!(!claims_done("No, I've never set one up."));
        // What is so still counts, next to what isn't.
        assert!(claims_change("Ho corretto i bug, non ho modificato i test."));
        assert!(claims_change("Non ho toccato i test ma ho corretto il bug."));
        assert!(claims_change("I didn't touch the tests. I changed main.rs."));
        assert!(asks_change("Correggi i bug. Non modificare i file in tests"));
        assert!(asks_change("Non leggerlo: modificalo"));
        assert!(claims_done("Non serviva altro; ho impostato il timer."));
        // A word with a negation inside it is no negation.
        assert!(claims_change("Nonostante tutto ho modificato il file."));
    }

    #[test]
    fn a_file_said_made_is_noticed() {
        // What Qwen4 35B A3B said, a script in its answer and no tool called.
        let qwen = "Il file è pronto nella cartella della chat (`conta_righe.py`). Per usarlo:";
        assert!(asks_change("Mi crei un file python che da in output il numero di righe di un file python?"));
        assert!(asks_change("Fammi uno script che rinomina le foto"));
        assert!(asks_change("Create a script that counts the lines"));
        assert!(claims_file(qwen) && claims_done(qwen));
        assert!(claims_file("The file is ready: run it with python count.py."));
        assert!(claims_file("Il file `note.md` è stato creato."));
        assert!(claims_file("Ecco lo script, l'ho salvato come conta.py."));
        // Said not made, or not about a file: no claim.
        assert!(!claims_file("Il file non è stato creato: non ho strumenti per scrivere."));
        assert!(!claims_file("Ecco lo script: copialo in un file conta.py e lancialo."));
        assert!(!claims_file("La cena è pronta in dieci minuti."));
        assert!(!asks_change("Non creare niente, spiegami solo come si fa."));
    }

    #[test]
    fn a_thing_said_done_or_only_announced_is_noticed() {
        assert!(claims_done("Ho impostato l'ascolto per la cartella Downloads. Ti avviserò."));
        assert!(!claims_done("Non posso prenotare tavoli, ma posso scrivere una mail."));
        assert!(claims_done("Ho fatto diverse ricerche (in italiano, inglese e polacco) ma non ho trovato alcuna notizia."));
        // A phrase inside other words is no claim: a story told in Italian
        // ("si sentiva", "mai sentito") says nothing of "I sent".
        assert!(!claims_done("Nessuno di loro si sentiva a proprio agio con quella voce."));
        assert!(!claims_done("Una voce più profonda di qualsiasi di loro avesse mai sentito."));
        assert!(!claims_done("Camminarono per i sentieri della stazione."));
        assert!(claims_done("I sent the mail."));
        assert!(claims_done("Ok, i sent it."));
        assert!(announces("Cerco subito l'informazione."));
        assert!(announces("Let me read the contents of the file first so I can expand on it appropriately."));
        assert!(announces("Prima leggo il file, poi lo allungo."));
        assert!(announces("Ho copiato il file nel mio workspace. Lo leggo per vedere il contenuto prima di fare la modifica."));
        assert!(!announces("Il file ha 12 righe. Fammi sapere se ti serve altro."));
        assert!(!announces("Done. Let me know if you need anything else."));
    }

    #[test]
    fn a_tool_call_written_as_text_is_caught() {
        let names = vec!["workspace_edit".to_string(), "web_search".to_string()];
        assert_eq!(written_call("Fatto.\n[[workspace_edit \"file.txt\" \"a\" \"b\"]]", &names).as_deref(), Some("workspace_edit"));
        assert_eq!(written_call("[web_search(query=\"meteo\")]", &names).as_deref(), Some("web_search"));
        assert_eq!(written_call("[[timer 10m: pasta]] and [link](https://x) about web_searching", &names), None);
        assert_eq!(written_call("Use [workspace_editor] later", &names), None);
    }

    #[test]
    fn arguments_that_are_not_an_object_are_refused() {
        assert_eq!(call_input(""), Some(json!({})));
        assert_eq!(call_input(r#"{"path":"a.txt"}"#), Some(json!({"path":"a.txt"})));
        assert_eq!(call_input(r#"{"path":"a.t"#), None);
        assert_eq!(call_input("[1]"), None);
    }

    #[test]
    fn pictures_are_taken_out_of_the_last_message_and_text_is_added_to_it() {
        let mut body = json!({"messages":[{"role":"user","content":[{"type":"text","text":"What is it?"},{"type":"image_url","image_url":{"url":"data:,"}}]}]});
        assert!(without_images(&mut body));
        assert_eq!(body["messages"][0]["content"], "What is it?");
        assert!(!without_images(&mut body));
        let mut message = json!({"role":"user","content":"a"});
        append_text(&mut message, "b");
        assert_eq!(message["content"], "a\n\nb");
    }
}
