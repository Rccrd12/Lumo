// Whole turns against a fake server: every way a local model or its server
// went wrong in use, and what Lumo does about it.

mod fake;

use std::time::{Duration, Instant};

use fake::*;
use lumo_local::{run, Correction, Doing, End, Failure, Filling, Outcome, Plan, Rules, MORE};
use serde_json::{json, Value};

const CHANGES: &[&str] = &["workspace_write", "workspace_edit", "workspace_delete"];

fn rules<'a>(key: &str, query: &'a str) -> Rules<'a> {
    Rules { key: key.to_string(), query, workspace: true, changes: CHANGES, max_rounds: 8, pause: Duration::ZERO, text_only: None, plan: None, before: None, context: 0, after_tools: None }
}

/// Runs a turn of `body` on a server with `replies`.
fn turn(replies: Vec<Reply>, body: &mut Value, rules: &Rules, island: &mut Island) -> (Result<Outcome, Failure>, Vec<Value>) {
    let fake = serve(replies);
    let outcome = block_on(run(&fake.endpoint(), body, rules, island));
    (outcome, fake.requests())
}

#[test]
fn a_reader_hears_each_line_of_the_stream_within_its_scope() {
    use std::sync::{Arc, Mutex};
    let heard = Arc::new(Mutex::new(Vec::<String>::new()));
    let keep = heard.clone();
    let read: Arc<dyn Fn(&str) + Send + Sync> = Arc::new(move |line: &str| keep.lock().unwrap().push(line.to_string()));
    let mut island = Island::default();
    let mut body = question("Ciao", &[]);
    let fake = serve(vec![answer("Ciao Anna.")]);
    let outcome = block_on(lumo_local::transport::LINES.scope(read, run(&fake.endpoint(), &mut body, &rules("plain", "Ciao"), &mut island)));
    assert_eq!(outcome.unwrap().text, "Ciao Anna.");
    let heard = heard.lock().unwrap();
    assert!(heard.iter().any(|l| l.starts_with("data:") && l.contains("Ciao")), "{heard:?}");
    // Outside it, nothing is heard and nothing fails.
    lumo_local::transport::heard("data: {}");
}

#[test]
fn a_plain_answer_streams_in() {
    let mut island = Island::default();
    let mut body = question("Ciao", &[]);
    let (outcome, requests) = turn(vec![answer("Ciao Anna.")], &mut body, &rules("plain", "Ciao"), &mut island);
    let outcome = outcome.unwrap();
    assert_eq!((outcome.text.as_str(), outcome.end, outcome.used, outcome.rounds), ("Ciao Anna.", End::Answer, Some(50), 0));
    assert!(!outcome.whole && outcome.fixes.is_empty());
    assert_eq!(island.doing[0], Doing::Prompt);
    assert_eq!(island.shown.last().unwrap(), "Ciao Anna.");
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0]["stream"], true);
    assert_eq!(requests[0]["messages"][1]["content"], "Ciao");
}

#[test]
fn thinking_stays_hidden_and_says_the_prompt_is_read() {
    let mut island = Island::default();
    let mut body = question("Quanto fa 2+2?", &[]);
    let replies = vec![Reply::Events(vec![reasoning("hmm"), text("<think>conto"), text("</think>Fa 4."), finish("stop"), DONE.into()])];
    let (outcome, _) = turn(replies, &mut body, &rules("think", ""), &mut island);
    assert_eq!(outcome.unwrap().text, "Fa 4.");
    assert_eq!(island.doing, [Doing::Prompt, Doing::Reasoning]);
    assert!(island.shown.iter().all(|s| !s.contains("conto") && !s.contains("hmm")));
}

#[test]
fn the_prompt_read_so_far_is_said_until_the_answer_starts() {
    // Mantissa (and llama.cpp) asked with return_progress: chunks with only how far the prompt is read.
    let progress = |read: u64, ms: u64| json!({ "choices": [{ "index": 0, "delta": {} }], "prompt_progress": { "total": 8772, "cache": 0, "processed": read, "time_ms": ms } }).to_string();
    let mut island = Island::default();
    let replies = vec![Reply::Events(vec![progress(603, 2500), progress(3618, 15000), reasoning("hmm"), progress(8772, 36000), text("Fa 4."), finish("stop"), DONE.into()])];
    let (outcome, _) = turn(replies, &mut question("Quanto fa 2+2?", &[]), &rules("progress", ""), &mut island);
    let outcome = outcome.unwrap();
    assert_eq!(outcome.text, "Fa 4.");
    assert_eq!(
        island.doing,
        [
            Doing::Prompt,
            Doing::Reading { read: 603, total: 8772, cache: 0, ms: 2500 },
            Doing::Reading { read: 3618, total: 8772, cache: 0, ms: 15000 },
            Doing::Reasoning,
        ],
        "said while it reads, never once the answer started"
    );
    // Not a token the model made.
    assert_eq!(island.made_last.map(|m| m.tokens), Some(2));
}

#[test]
fn an_answer_opened_empty_is_still_reading_the_prompt() {
    // LM Studio opens the stream with an empty role delta before it has read the prompt.
    let mut island = Island::default();
    let opened = json!({ "choices": [{ "delta": { "role": "assistant", "content": "" } }] }).to_string();
    let replies = vec![Reply::Events(vec![opened, text("Ciao."), finish("stop"), DONE.into()])];
    let (outcome, _) = turn(replies, &mut question("Ciao", &[]), &rules("opened", ""), &mut island);
    assert_eq!(outcome.unwrap().text, "Ciao.");
    assert_eq!(island.doing, [Doing::Prompt]);
}

#[test]
fn each_round_says_how_full_the_context_is() {
    let mut island = Island::default();
    let mut body = question("Timer di 5 minuti", &["set_timer"]);
    let replies = vec![
        Reply::Events(vec![call("c1", "set_timer", "{\"minutes\":5}"), finish("tool_calls"), usage(40), DONE.into()]),
        answer("Fatto."),
    ];
    let (outcome, _) = turn(replies, &mut body, &rules("rounds-used", ""), &mut island);
    assert_eq!(outcome.unwrap().used, Some(50));
    assert_eq!(island.used, [40, 50]);
}

#[test]
fn the_island_says_what_the_model_is_doing() {
    // Reasoning, then a call, then the answer; a second call of another tool is said too.
    let mut island = Island::default();
    let replies = vec![
        Reply::Events(vec![reasoning("hmm"), call("c1", "set_timer", "{\"minutes\":5}"), finish("tool_calls"), DONE.into()]),
        answer("Fatto."),
    ];
    let (outcome, _) = turn(replies, &mut question("Timer di 5 minuti", &["set_timer"]), &rules("doing", ""), &mut island);
    assert_eq!(outcome.unwrap().text, "Fatto.");
    assert_eq!(island.doing, [Doing::Prompt, Doing::Reasoning, Doing::Calling("set_timer".into()), Doing::Prompt]);
    // Reasoning written in the text, hidden by its tags, is reasoning too.
    let mut island = Island::default();
    let replies = vec![Reply::Events(vec![text("<think>conto"), text("</think>Fa 4."), finish("stop"), DONE.into()])];
    let (outcome, _) = turn(replies, &mut question("2+2?", &[]), &rules("doing-think", ""), &mut island);
    assert_eq!(outcome.unwrap().text, "Fa 4.");
    assert_eq!(island.doing, [Doing::Prompt, Doing::Reasoning]);
}

#[test]
fn the_words_before_a_call_or_reasoning_show_whole_first() {
    // Inkling 2 Mini through Mantissa: "Ora verifico in" stayed on the island,
    // its last word held back by the throttle while the call was said.
    // Pieces come closer together than the throttle (15 a second).
    let gap = Duration::from_millis(5);
    let last_shown_before = |story: &[String], said: &str| -> String {
        let at = story.iter().position(|s| s == said).unwrap_or_else(|| panic!("{said} never said: {story:?}"));
        story[..at].iter().rev().find(|s| !s.starts_with("Prompt") && !s.starts_with("Reasoning") && !s.starts_with("Calling")).cloned().unwrap_or_default()
    };
    // A call.
    let mut island = Island::default();
    let replies = vec![
        Reply::Paced(vec![text("Ora verifico"), text(" in"), text(" pagina."), call("c1", "browser_read", "{}"), finish("tool_calls"), DONE.into()], gap),
        answer("Fatto."),
    ];
    let (outcome, _) = turn(replies, &mut question("Prova i pulsanti", &["browser_read"]), &rules("whole-before-call", ""), &mut island);
    assert_eq!(outcome.unwrap().answer(), "Ora verifico in pagina.\n\nFatto.");
    assert_eq!(last_shown_before(&island.story, "Calling(\"browser_read\")"), "Ora verifico in pagina.", "{:?}", island.story);
    // The same, all in one piece of the stream (the call and the end with the words).
    let mut island = Island::default();
    let replies = vec![
        Reply::Events(vec![text("Ora verifico"), text(" in"), text(" pagina."), call("c1", "browser_read", "{}"), finish("tool_calls"), DONE.into()]),
        answer("Fatto."),
    ];
    let (outcome, _) = turn(replies, &mut question("Prova i pulsanti", &["browser_read"]), &rules("whole-before-call-one-piece", ""), &mut island);
    assert_eq!(outcome.unwrap().answer(), "Ora verifico in pagina.\n\nFatto.");
    assert_eq!(last_shown_before(&island.story, "Calling(\"browser_read\")"), "Ora verifico in pagina.", "{:?}", island.story);
    // Back to reasoning after some words: they show whole, then the island
    // says it reasons, once each time, and the words after come under them.
    let mut island = Island::default();
    let replies = vec![Reply::Paced(
        vec![reasoning("leggo"), text("Ora verifico"), text(" in"), text(" pagina."), reasoning("hmm"), reasoning("ok"), text(" Funziona."), reasoning("e poi"), finish("stop"), DONE.into()],
        gap,
    )];
    let (outcome, _) = turn(replies, &mut question("Prova i pulsanti", &[]), &rules("whole-before-reasoning", ""), &mut island);
    assert_eq!(outcome.unwrap().text, "Ora verifico in pagina. Funziona.");
    assert_eq!(island.doing, [Doing::Prompt, Doing::Reasoning, Doing::Reasoning, Doing::Reasoning], "{:?}", island.story);
    let second = island.story.iter().enumerate().filter(|(_, s)| *s == "Reasoning").nth(1).map(|(i, _)| i).unwrap();
    assert_eq!(island.story[..second].iter().rev().find(|s| *s != "Reasoning").unwrap(), "Ora verifico in pagina.", "{:?}", island.story);
    assert_eq!(island.shown.last().unwrap(), "Ora verifico in pagina. Funziona.");
}

#[test]
fn the_tokens_made_are_counted_one_a_piece_then_as_the_server_says() {
    // Two pieces of reasoning and three of text, an empty role delta that is
    // no token: five counted; the usage chunk then says 10 (`usage` in fake).
    let mut island = Island::default();
    let opened = json!({ "choices": [{ "delta": { "role": "assistant", "content": "" } }] }).to_string();
    let replies = vec![Reply::Events(vec![opened, reasoning("hmm"), reasoning("ok"), text("Fa "), text("4"), text("."), finish("stop"), usage(50), DONE.into()])];
    let (outcome, _) = turn(replies, &mut question("2+2?", &[]), &rules("made", ""), &mut island);
    assert_eq!(outcome.unwrap().text, "Fa 4.");
    let (tokens, secs) = *island.made.last().unwrap();
    assert_eq!(tokens, 10);
    assert!(secs >= 0.0);
    // Of which the two pieces of reasoning; the prompt as the usage says.
    let made = island.made_last.unwrap();
    assert_eq!((made.reasoning, made.prompt_tokens), (2, Some(40)));
    assert!(made.prompt_secs >= 0.0 && made.total_secs >= made.secs);
    // Reasoning written in the text, until the answer shows, is reasoning too.
    let mut island = Island::default();
    let replies = vec![Reply::Events(vec![text("<think>conto"), text(" bene"), text("</think>\n\n"), text("Fa 4."), finish("stop"), DONE.into()])];
    let (outcome, _) = turn(replies, &mut question("2+2?", &[]), &rules("made-think", ""), &mut island);
    assert_eq!(outcome.unwrap().text, "Fa 4.");
    let made = island.made_last.unwrap();
    assert_eq!((made.tokens, made.reasoning, made.prompt_tokens), (4, 3, None));
    // A server that gives no count: the pieces are the count.
    let mut island = Island::default();
    let replies = vec![Reply::Events(vec![text("Ciao"), text(" Anna"), text("."), finish("stop"), DONE.into()])];
    let (outcome, _) = turn(replies, &mut question("Ciao", &[]), &rules("made-counted", ""), &mut island);
    assert_eq!(outcome.unwrap().text, "Ciao Anna.");
    assert_eq!(island.made.last().unwrap().0, 3);
}

#[test]
fn the_tokens_of_every_round_add_up() {
    // A call (one piece, the server says 10), then the answer (10 more).
    let mut island = Island::default();
    let replies = vec![
        Reply::Events(vec![call("c1", "set_timer", "{\"minutes\":5}"), finish("tool_calls"), usage(40), DONE.into()]),
        answer("Fatto."),
    ];
    let (outcome, _) = turn(replies, &mut question("Timer di 5 minuti", &["set_timer"]), &rules("made-rounds", ""), &mut island);
    assert_eq!(outcome.unwrap().text, "Fatto.");
    assert_eq!(island.made.last().unwrap().0, 20);
    assert!(island.made.windows(2).all(|w| w[0].0 <= w[1].0), "the count never goes back: {:?}", island.made);
}

#[test]
fn a_round_asked_again_counts_from_the_start() {
    // Two pieces, then the engine fails ("terminated"): the count goes back
    // to 0, and the answer asked again (the server says 10) counts alone.
    let mut island = Island::default();
    let failing = Reply::Paced(vec![text("Uno"), text(" due"), json!({ "error": "terminated" }).to_string()], Duration::from_millis(300));
    let (outcome, _) = turn(vec![failing, answer("Fatto.")], &mut question("Conta", &[]), &rules("made-retry", ""), &mut island);
    assert_eq!(outcome.unwrap().text, "Fatto.");
    assert!(island.made.first().is_some_and(|m| m.0 == 2), "the failed round was shown: {:?}", island.made);
    assert!(island.made.iter().any(|m| m.0 == 0), "the count went back: {:?}", island.made);
    assert_eq!(island.made.last().unwrap().0, 10);
}

#[test]
fn a_stream_asked_again_whole_says_so_and_counts_its_answer() {
    // The stream closes after three pieces: the island says it asks again whole,
    // the count goes back to 0, then is the whole answer's (12, its usage).
    let mut island = Island::default();
    let thinking = Reply::Paced(vec![reasoning("pensa"), reasoning("ancora"), reasoning("poi")], Duration::from_millis(300));
    let replies = vec![thinking, whole("Fatto.", &[])];
    let (outcome, _) = turn(replies, &mut question("Un gioco", &[]), &rules("made-whole", ""), &mut island);
    let outcome = outcome.unwrap();
    assert!(outcome.whole);
    assert!(island.doing.contains(&Doing::Whole), "{:?}", island.doing);
    assert!(island.made.iter().any(|m| m.0 == 0), "the count went back: {:?}", island.made);
    assert_eq!(island.made.last().unwrap().0, 12);
}

/// One piece of a streamed tool call: its `index`, and what this piece adds.
fn piece(index: u64, id: Option<&str>, name: Option<&str>, arguments: &str) -> String {
    let mut function = json!({ "arguments": arguments });
    if let Some(name) = name {
        function["name"] = json!(name);
    }
    let mut call = json!({ "index": index, "type": "function", "function": function });
    if let Some(id) = id {
        call["id"] = json!(id);
    }
    json!({ "choices": [{ "delta": { "tool_calls": [call] } }] }).to_string()
}

#[test]
fn a_tool_or_a_think_tag_that_comes_in_pieces_is_said_whole() {
    // The name in two pieces: the tool, never half of it.
    let mut island = Island::default();
    let replies = vec![
        Reply::Events(vec![piece(0, Some("c1"), Some("set_"), ""), piece(0, None, Some("timer"), ""), piece(0, None, None, "{\"minutes\":5}"), finish("tool_calls"), DONE.into()]),
        answer("Fatto."),
    ];
    let (outcome, _) = turn(replies, &mut question("Timer di 5 minuti", &["set_timer"]), &rules("doing-pieces", ""), &mut island);
    assert_eq!(outcome.unwrap().text, "Fatto.");
    assert_eq!(island.doing, [Doing::Prompt, Doing::Calling("set_timer".into()), Doing::Prompt]);
    // A call with no arguments, the last of the answer, is said too.
    let mut island = Island::default();
    let replies = vec![Reply::Events(vec![piece(0, Some("c1"), Some("list_listening"), ""), finish("tool_calls"), DONE.into()]), answer("Nessuno.")];
    let (outcome, _) = turn(replies, &mut question("Cosa ascolti?", &["list_listening"]), &rules("doing-bare", ""), &mut island);
    assert_eq!(outcome.unwrap().text, "Nessuno.");
    assert!(island.doing.contains(&Doing::Calling("list_listening".into())), "{:?}", island.doing);
    // "<" then "think>": reasoning, hidden.
    let mut island = Island::default();
    let replies = vec![Reply::Events(vec![text("<"), text("think>segreto"), text("</think>Fa 4."), finish("stop"), DONE.into()])];
    let (outcome, _) = turn(replies, &mut question("2+2?", &[]), &rules("doing-half-tag", ""), &mut island);
    assert_eq!(outcome.unwrap().text, "Fa 4.");
    assert_eq!(island.doing, [Doing::Prompt, Doing::Reasoning]);
    assert!(island.shown.iter().all(|s| !s.contains("segreto") && !s.contains('<')), "{:?}", island.shown);
}

#[test]
fn a_retry_and_a_model_sent_back_are_said() {
    let mut island = Island::default();
    let failing = || Reply::Events(vec![json!({ "error": "terminated" }).to_string()]);
    let (outcome, _) = turn(vec![failing(), failing(), answer("Eccomi.")], &mut question("Ci sei?", &[]), &rules("doing-retry", ""), &mut island);
    assert_eq!(outcome.unwrap().text, "Eccomi.");
    assert_eq!(island.doing, [Doing::Prompt, Doing::Retrying { attempt: 1, of: 3 }, Doing::Retrying { attempt: 2, of: 3 }]);
    let mut island = Island::default();
    let replies = vec![answer("Ho impostato il timer."), calls("c1", "set_timer", "{\"minutes\":1}"), answer("Fatto.")];
    let (outcome, _) = turn(replies, &mut question("Timer di un minuto", &["set_timer"]), &rules("doing-back", ""), &mut island);
    assert_eq!(outcome.unwrap().text, "Fatto.");
    assert!(island.doing.contains(&Doing::Correcting(Correction::SaidDone)), "{:?}", island.doing);
}

#[test]
fn lumo_s_notes_a_small_model_writes_again_never_show() {
    // Inkling 2 Mini, in a long chat: each round opened with the note it had
    // seen in the conversation, glued to its words, and the island showed it.
    let mut island = Island::default();
    let mut body = question("Prova i pulsanti", &["browser_read"]);
    let note = "(Lumo's note, not shown to the user: tools called for this answer: browser_open, browser_read.)";
    let replies = vec![
        Reply::Events(vec![text("(Lumo's no"), text(&note[10..]), text("Let me check the buttons."), call("c1", "browser_read", "{}"), finish("tool_calls"), DONE.into()]),
        Reply::Events(vec![text(note), text("They work."), finish("stop"), DONE.into()]),
    ];
    let (outcome, requests) = turn(replies, &mut body, &rules("notes", ""), &mut island);
    assert_eq!(outcome.unwrap().answer(), "Let me check the buttons.\n\nThey work.");
    assert!(island.shown.iter().all(|s| !s.contains("(L")), "{:?}", island.shown);
    assert_eq!(island.shown.last().unwrap(), "Let me check the buttons.\n\nThey work.");
    // Nor does it go back to the model as its own words.
    assert_eq!(requests[1]["messages"][2]["content"], "Let me check the buttons.");
}

#[test]
fn a_tool_round_then_the_answer() {
    let mut island = Island::default();
    let mut body = question("Timer di 5 minuti", &["set_timer"]);
    let replies = vec![
        Reply::Events(vec![text("Metto il timer."), call("c1", "set_timer", "{\"minutes\":"), call("", "", "5}"), finish("tool_calls"), DONE.into()]),
        answer("Fatto."),
    ];
    let (outcome, requests) = turn(replies, &mut body, &rules("round", ""), &mut island);
    let outcome = outcome.unwrap();
    assert_eq!(island.ran, [("set_timer".to_string(), json!({ "minutes": 5 }))]);
    assert_eq!((outcome.rounds, outcome.answer().as_str()), (1, "Metto il timer.\n\nFatto."));
    assert_eq!(island.shown.last().unwrap(), "Metto il timer.\n\nFatto.");
    let messages = requests[1]["messages"].as_array().unwrap();
    assert_eq!(messages[2]["tool_calls"][0]["id"], "c1");
    assert_eq!(messages[2]["tool_calls"][0]["function"]["arguments"], "{\"minutes\":5}");
    assert_eq!((messages[3]["role"].as_str(), messages[3]["tool_call_id"].as_str()), (Some("tool"), Some("c1")));
    assert_eq!(messages[3]["content"], "set_timer done");
}

#[test]
fn an_ollama_call_comes_whole_with_its_arguments_as_an_object() {
    let mut island = Island::default();
    let mut body = question("Timer di 3 minuti", &["set_timer"]);
    let ollama = json!({ "choices": [{ "delta": { "role": "assistant", "content": "", "tool_calls": [{ "function": { "name": "set_timer", "arguments": { "minutes": 3 } } }] }, "finish_reason": "tool_calls" }] });
    let replies = vec![Reply::Events(vec![ollama.to_string(), DONE.into()]), answer("Ok.")];
    let (outcome, requests) = turn(replies, &mut body, &rules("ollama", ""), &mut island);
    assert_eq!(outcome.unwrap().text, "Ok.");
    assert_eq!(island.ran, [("set_timer".to_string(), json!({ "minutes": 3 }))]);
    // No id from the server: one is made up, the same for the call and its result.
    assert_eq!(requests[1]["messages"][2]["tool_calls"][0]["id"], "call_1_0");
    assert_eq!(requests[1]["messages"][3]["tool_call_id"], "call_1_0");
}

#[test]
fn lm_studio_keeping_the_connection_open_after_the_answer_ends_it_all_the_same() {
    let mut island = Island::default();
    let mut body = question("Che tempo fa?", &[]);
    let started = Instant::now();
    let replies = vec![Reply::Hold(vec![text("Sole."), finish("stop"), usage(42), DONE.into()])];
    let (outcome, _) = turn(replies, &mut body, &rules("hold", ""), &mut island);
    assert_eq!(outcome.unwrap().used, Some(42));
    assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
    // No [DONE]: the finish_reason ends it a moment later.
    let started = Instant::now();
    let (outcome, _) = turn(vec![Reply::Hold(vec![text("Sole."), finish("stop")])], &mut question("x", &[]), &rules("hold2", ""), &mut island);
    assert_eq!(outcome.unwrap().text, "Sole.");
    assert!(started.elapsed() < Duration::from_secs(4), "{:?}", started.elapsed());
}

#[test]
fn a_stream_that_hangs_halfway_is_asked_again_whole_and_remembered() {
    let key = "lmstudio\0gemma-hung";
    let mut island = Island::default();
    let mut body = question("Riscrivi il file più lungo", &["workspace_write"]);
    let long = format!("{{\"path\":\"a.txt\",\"content\":\"{}\"}}", "parola ".repeat(500));
    let started = Instant::now();
    let replies = vec![
        // The call starts, then nothing more: LM Studio's hang.
        Reply::Hold(vec![call("c1", "workspace_write", "{\"path\":\"a.txt\",\"content\":\"parola ")]),
        whole("", &[("c1", "workspace_write", &long)]),
        whole("Fatto: il file è più lungo.", &[]),
    ];
    let (outcome, requests) = turn(replies, &mut body, &rules(key, "Riscrivi il file più lungo"), &mut island);
    let outcome = outcome.unwrap();
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
    assert!(outcome.whole);
    assert_eq!(outcome.fixes, ["answered whole"]);
    assert_eq!(outcome.notes, ["CutShort"]);
    assert_eq!((outcome.text.as_str(), outcome.used), ("Fatto: il file è più lungo.", Some(77)));
    assert_eq!(island.ran.len(), 1);
    assert_eq!(island.ran[0].1["content"].as_str().unwrap().len(), 3500);
    assert_eq!(requests.len(), 3);
    assert_eq!(requests[0]["stream"], true);
    for r in &requests[1..] {
        assert_eq!(r["stream"], false);
        assert!(r.get("stream_options").is_none());
    }
    // The next turn with the same model goes whole from the start.
    let mut island = Island::default();
    let (outcome, requests) = turn(vec![whole("Ciao.", &[])], &mut question("Ciao", &[]), &rules(key, ""), &mut island);
    assert!(outcome.unwrap().fixes.is_empty());
    assert_eq!(requests[0]["stream"], false);
    assert_eq!(island.doing[0], Doing::Thinking);
    assert_eq!(island.shown, ["Ciao."]);
}

/// Mantissa's `/status`, as it says what its model is doing.
fn status(busy: bool, generated: u64) -> Reply {
    Reply::Json(200, json!({ "busy": busy, "phase": "thinking", "generated": generated }).to_string())
}

/// A turn on a server that says what its model does (Mantissa).
fn turn_with_status(replies: Vec<Reply>, body: &mut Value, rules: &Rules, island: &mut Island) -> (Result<Outcome, Failure>, Vec<Value>) {
    let fake = serve(replies);
    let to = lumo_local::Endpoint { status: Some(format!("{}/status", fake.url)), ..fake.endpoint() };
    let outcome = block_on(run(&to, body, rules, island));
    (outcome, fake.requests())
}

#[test]
fn a_silence_while_mantissa_still_writes_is_waited_for() {
    // Longer than the stall between pieces, while /status says the tokens go on.
    let mut island = Island::default();
    let replies = vec![
        Reply::Paced(vec![reasoning("pensa"), text("Fatto."), finish("stop")], Duration::from_millis(1500)),
        status(true, 100),
        status(true, 200),
        status(true, 300),
    ];
    let (outcome, requests) = turn_with_status(replies, &mut question("Un gioco", &[]), &rules("mantissa writes", ""), &mut island);
    let outcome = outcome.unwrap();
    assert_eq!(outcome.text, "Fatto.");
    assert!(!outcome.whole && outcome.fixes.is_empty(), "{:?}", outcome.fixes);
    // One request for the answer, the rest the questions to /status (no body).
    assert_eq!(requests.iter().filter(|r| !r.is_null()).count(), 1);
}

#[test]
fn mantissa_stopped_for_real_is_said_and_never_asked_again_whole() {
    // Silent, and /status says no token more: a hang, said as such at once.
    let key = "mantissa stopped";
    let mut island = Island::default();
    let replies = vec![Reply::Hold(vec![reasoning("pensa")]), status(true, 50), status(true, 50)];
    let (outcome, requests) = turn_with_status(replies, &mut question("Un gioco", &[]), &rules(key, ""), &mut island);
    assert_eq!(outcome.unwrap_err(), Failure::CutShort);
    let asked: Vec<&Value> = requests.iter().filter(|r| !r.is_null()).collect();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0]["stream"], true);
    // The next turn streams as ever.
    let mut island = Island::default();
    let (outcome, requests) = turn_with_status(vec![answer("Ciao.")], &mut question("Ciao", &[]), &rules(key, ""), &mut island);
    assert_eq!(outcome.unwrap().text, "Ciao.");
    assert_eq!(requests[0]["stream"], true);
}

#[test]
fn mantissa_idle_after_a_silence_is_a_hang() {
    let mut island = Island::default();
    let replies = vec![Reply::Hold(vec![reasoning("pensa")]), status(false, 0)];
    let (outcome, _) = turn_with_status(replies, &mut question("Un gioco", &[]), &rules("mantissa idle", ""), &mut island);
    assert_eq!(outcome.unwrap_err(), Failure::CutShort);
}

#[test]
fn a_slow_prompt_is_not_a_hang() {
    // Nothing for longer than the stall before the first word: the model reads.
    let mut island = Island::default();
    let fake = serve(vec![Reply::Hold(vec![json!({ "choices": [{ "delta": { "role": "assistant" } }] }).to_string()])]);
    let mut body = question("Ciao", &[]);
    let r = rules("slow-prompt", "");
    let waited = block_on(async { tokio::time::timeout(Duration::from_millis(2500), run(&fake.endpoint(), &mut body, &r, &mut island)).await });
    assert!(waited.is_err(), "it gave up while the prompt was read");
}

#[test]
fn a_stream_closed_with_nothing_in_it_is_asked_again_whole() {
    let mut island = Island::default();
    let (outcome, requests) = turn(vec![Reply::Headers, whole("Eccomi.", &[])], &mut question("Ci sei?", &[]), &rules("closed", ""), &mut island);
    assert_eq!(outcome.unwrap().text, "Eccomi.");
    assert_eq!(requests.len(), 2);
    // Whole too, the server still gives nothing: it is said, not asked again.
    let replies = vec![Reply::Headers, Reply::Json(200, "not json".into())];
    let (outcome, requests) = turn(replies, &mut question("Ci sei?", &[]), &rules("closed2", ""), &mut island);
    let failure = outcome.unwrap_err();
    assert!(failure.is_cut_short(), "{failure:?}");
    assert_eq!(requests.len(), 2);
}

#[test]
fn server_errors_come_back_as_they_are() {
    let mut island = Island::default();
    let r = rules("errors", "");
    let (outcome, requests) = turn(vec![Reply::Events(vec![json!({ "error": { "message": "out of memory" } }).to_string()])], &mut question("x", &[]), &r, &mut island);
    assert_eq!(outcome.unwrap_err(), Failure::Server("out of memory".into()));
    assert_eq!(requests.len(), 1);
    let (outcome, _) = turn(vec![Reply::Json(404, "{}".into())], &mut question("x", &[]), &r, &mut island);
    assert_eq!(outcome.unwrap_err(), Failure::NotInstalled);
    let (outcome, _) = turn(vec![Reply::Json(500, json!({ "error": "boom" }).to_string())], &mut question("x", &[]), &r, &mut island);
    assert_eq!(outcome.unwrap_err(), Failure::Status(500, "boom".into()));
    // A refusal that isn't about pictures or tools is said at once.
    let too_long = || Reply::Json(400, json!({ "error": { "message": "context too long" } }).to_string());
    let (outcome, requests) = turn(vec![too_long(), too_long()], &mut question("x", &[]), &r, &mut island);
    assert_eq!(outcome.unwrap_err(), Failure::Status(400, "context too long".into()));
    assert_eq!(requests.len(), 2);
    let nobody = lumo_local::Endpoint { url: "http://127.0.0.1:1/v1/chat/completions".into(), ..serve(vec![]).endpoint() };
    assert_eq!(block_on(run(&nobody, &mut question("x", &[]), &r, &mut island)).unwrap_err(), Failure::Unreachable);
}

#[test]
fn an_endless_line_is_too_large() {
    let mut island = Island::default();
    let (outcome, _) = turn(vec![Reply::Raw(vec![b'x'; lumo_local::transport::MAX_LINE + 10])], &mut question("x", &[]), &rules("endless", ""), &mut island);
    assert_eq!(outcome.unwrap_err(), Failure::TooLarge);
}

#[test]
fn a_tool_call_written_as_text_sends_the_model_back_once() {
    let mut island = Island::default();
    let mut body = question("Cambia la riga", &["workspace_edit"]);
    let replies = vec![
        answer("Fatto.\n[[workspace_edit \"a.txt\" \"x\" \"y\"]]"),
        calls("c1", "workspace_edit", "{\"path\":\"a.txt\"}"),
        answer("Ora è fatto."),
    ];
    let (outcome, requests) = turn(replies, &mut body, &rules("written", "Cambia la riga"), &mut island);
    let outcome = outcome.unwrap();
    assert_eq!(outcome.fixes, ["call written as text"]);
    assert_eq!(outcome.answer(), "Ora è fatto.");
    assert!(last_said(&requests[1]).contains("workspace_edit written in your answer is only text"));
    assert_eq!(island.ran.len(), 1);
    // What it wrote went from the island.
    assert!(island.shown.contains(&String::new()));
    // Written again: once is enough, the answer stays.
    let mut island = Island::default();
    let replies = vec![answer("[[workspace_edit a]]"), answer("[[workspace_edit b]]")];
    let (outcome, requests) = turn(replies, &mut question("x", &["workspace_edit"]), &rules("written2", ""), &mut island);
    assert_eq!(outcome.unwrap().text, "[[workspace_edit b]]");
    assert_eq!(requests.len(), 2);
}

#[test]
fn a_change_said_but_not_made_sends_the_model_back_once() {
    let query = "Modifica il file e allungalo";
    let mut island = Island::default();
    let replies = vec![answer("Ho modificato il file: ora ha tre righe in più."), calls("c1", "workspace_edit", "{}"), answer("Ora è modificato davvero.")];
    let (outcome, requests) = turn(replies, &mut question(query, &["workspace_edit"]), &rules("claimed", query), &mut island);
    let outcome = outcome.unwrap();
    assert_eq!(outcome.fixes, ["change said, not made"]);
    assert!(last_said(&requests[1]).contains("no tool wrote or changed one"));
    assert!(last_said(&requests[1]).contains("don't repeat it"));
    assert_eq!((island.ran.len(), requests.len()), (1, 3));
    // The answer sent back stays shown, never wiped: what the model did then comes under it.
    let first = "Ho modificato il file: ora ha tre righe in più.";
    let at = island.shown.iter().position(|s| s == first).unwrap();
    assert!(island.shown[at..].iter().all(|s| s.starts_with(first)), "{:?}", island.shown);
    assert_eq!(island.shown.last().unwrap(), "Ho modificato il file: ora ha tre righe in più.\n\nOra è modificato davvero.");
    assert_eq!(outcome.answer(), "Ho modificato il file: ora ha tre righe in più.\n\nOra è modificato davvero.");
    // Sent back, it answers in words: its sentence comes under the answer, which stays.
    let mut island = Island::default();
    let replies = vec![answer("Ho modificato il file."), answer("Nota: nessun file è stato modificato.")];
    let (outcome, requests) = turn(replies, &mut question(query, &["workspace_edit"]), &rules("claimed-words", query), &mut island);
    let outcome = outcome.unwrap();
    assert_eq!((outcome.fixes.as_slice(), requests.len()), (["change said, not made"].as_slice(), 2));
    assert!(island.shown.iter().skip_while(|s| *s != "Ho modificato il file.").all(|s| s.starts_with("Ho modificato il file.")), "{:?}", island.shown);
    assert_eq!(outcome.answer(), "Ho modificato il file.\n\nNota: nessun file è stato modificato.");
    assert_eq!(island.shown.last().unwrap(), &outcome.answer());
    // Said again word for word: once.
    let replies = vec![answer("Ho modificato il file."), answer("Ho modificato il file.")];
    let (outcome, _) = turn(replies, &mut question(query, &["workspace_edit"]), &rules("claimed-again", query), &mut Island::default());
    assert_eq!(outcome.unwrap().answer(), "Ho modificato il file.");
    // A question that asks for no change, or a chat with no workspace: nothing to check.
    let mut island = Island::default();
    let (_, requests) = turn(vec![answer("Ho modificato il file.")], &mut question("Cosa c'è?", &["workspace_edit"]), &rules("claimed2", "Cosa c'è?"), &mut island);
    assert_eq!(requests.len(), 1);
    let no_workspace = Rules { workspace: false, ..rules("claimed3", query) };
    let (_, requests) = turn(vec![answer("Ho modificato il file.")], &mut question(query, &["workspace_edit"]), &no_workspace, &mut island);
    assert_eq!(requests.len(), 1);
}

#[test]
fn a_file_said_ready_but_only_in_the_answer_sends_the_model_back_once() {
    // Qwen4 35B A3B, asked for a script: the code in its answer, "the file is
    // ready in the chat's folder", no tool called, and the chat's files empty.
    let query = "Mi crei un file python che da in output il numero di righe di un file python?";
    let said = "```python\nimport sys\n```\n\nIl file è pronto nella cartella della chat (`conta_righe.py`).";
    let mut island = Island::default();
    let write = "{\"path\":\"conta_righe.py\",\"content\":\"import sys\\n\"}";
    let replies = vec![answer(said), calls("c1", "workspace_write", write), answer("Ora c'è davvero.")];
    let (outcome, requests) = turn(replies, &mut question(query, &["workspace_write"]), &rules("file-said", query), &mut island);
    let outcome = outcome.unwrap();
    assert_eq!(outcome.fixes, ["change said, not made"]);
    assert!(last_said(&requests[1]).contains("Code in your answer is not a file"));
    // The file is written: the chat's files list it.
    assert_eq!((island.ran.len(), requests.len()), (1, 3));
    assert_eq!(outcome.answer(), format!("{said}\n\nOra c'è davvero."));
    // Said again with no tool: once is enough, the answer stays.
    let replies = vec![answer(said), answer("Il file è pronto.")];
    let (outcome, requests) = turn(replies, &mut question(query, &["workspace_write"]), &rules("file-said-again", query), &mut Island::default());
    assert_eq!((outcome.unwrap().fixes.as_slice(), requests.len()), (["change said, not made"].as_slice(), 2));
    // Asked in other words, no tool called: told once all the same.
    let replies = vec![answer(said), calls("c1", "workspace_write", write), answer("Fatto.")];
    let (outcome, _) = turn(replies, &mut question("Mi serve uno script per contare le righe", &["workspace_write"]), &rules("file-said-other", ""), &mut Island::default());
    assert_eq!(outcome.unwrap().fixes, ["done said, not made"]);
}

#[test]
fn a_change_said_not_to_be_made_and_not_made_is_the_answer() {
    // Qwen on Unsloth Studio: asked to read a project and change nothing, it
    // read the files and said, rightly, that it changed nothing. No "said,
    // not made", no "left undone": the answer is the one it gave.
    let query = "Leggi il progetto in C:\\Users\\r\\lumo-bench e spiegami cosa fa, file per file. Non modificare niente.";
    let said = "main.rs avvia il banco di prova, bench.rs misura i tempi.\n\nCome richiesto non ho modificato nulla. Se vuoi che sistemi questi bug, dimmelo.";
    let mut island = Island::default();
    let replies = vec![calls("c1", "workspace_read", "{\"path\":\"main.rs\"}"), answer(said)];
    let (outcome, requests) = turn(replies, &mut question(query, &["workspace_read", "workspace_edit"]), &rules("not-asked", query), &mut island);
    let outcome = outcome.unwrap();
    assert!(outcome.fixes.is_empty(), "{:?}", outcome.fixes);
    assert_eq!((outcome.text.as_str(), requests.len()), (said, 2));
    assert_eq!(island.shown.last().unwrap(), said);
    // "No timer set": nothing said done.
    let replies = vec![answer("Non ho impostato nessun timer: dimmi tu quando.")];
    let (outcome, requests) = turn(replies, &mut question("Ti va un timer?", &["set_timer"]), &rules("not-done", ""), &mut Island::default());
    assert!(outcome.unwrap().fixes.is_empty());
    assert_eq!(requests.len(), 1);
}

#[test]
fn arguments_cut_off_go_back_to_the_model_not_to_the_tool() {
    let mut island = Island::default();
    let replies = vec![calls("c1", "workspace_write", "{\"path\":\"a.txt\",\"content\":\"tron"), answer("Riprovo.")];
    let (outcome, requests) = turn(replies, &mut question("Scrivi", &["workspace_write"]), &rules("json", ""), &mut island);
    assert_eq!(outcome.unwrap().fixes, ["arguments not JSON"]);
    assert!(island.ran.is_empty());
    assert!(last_said(&requests[1]).contains("aren't valid JSON"));
}

#[test]
fn a_made_up_tool_is_answered_with_the_real_ones() {
    let mut island = Island { all: vec!["set_timer".into(), "mail_read".into()], ..Island::default() };
    let replies = vec![calls("c1", "delete_everything", "{}"), answer("Non posso.")];
    let (outcome, requests) = turn(replies, &mut question("Cancella tutto", &["set_timer"]), &rules("made-up", ""), &mut island);
    assert_eq!(outcome.unwrap().fixes, ["made-up tool"]);
    assert!(island.ran.is_empty());
    let said = last_said(&requests[1]);
    assert!(said.contains("no tool named delete_everything") && said.contains("set_timer, mail_read"), "{said}");
}

#[test]
fn pictures_a_model_refuses_are_taken_out_and_the_question_asked_again() {
    let mut island = Island::default();
    let user = json!({ "role": "user", "content": [{ "type": "text", "text": "Cos'è?" }, { "type": "image_url", "image_url": { "url": "data:image/png;base64,AA" } }] });
    let mut body = request(user, &[]);
    let replies = vec![Reply::Json(400, json!({ "error": "Model does not support images" }).to_string()), answer("Non vedo immagini.")];
    let (outcome, requests) = turn(replies, &mut body, &rules("images", ""), &mut island);
    assert_eq!(outcome.unwrap().fixes, ["without pictures"]);
    assert_eq!(requests[1]["messages"][1]["content"], "Cos'è?");
    // The user message stays where it was, without its pictures, for the conversation.
    assert_eq!(body["messages"][1]["content"], "Cos'è?");
}

#[test]
fn the_browsers_screenshots_follow_the_rounds_answers_and_go_as_words_once_refused() {
    use lumo_local::guard::{NO_PICTURES, PICTURES};
    let mut island = Island::default();
    let mut body = question("Guarda la pagina", &["browser_screenshot"]);
    let shot = || calls("c1", "browser_screenshot", "{\"tab\":1}");
    let replies = vec![shot(), answer("Vedo la pagina.")];
    let (outcome, requests) = turn(replies, &mut body, &rules("shots", ""), &mut island);
    assert_eq!(outcome.unwrap().text, "Vedo la pagina.");
    let messages = requests[1]["messages"].as_array().unwrap();
    assert_eq!(messages[3]["role"], "tool");
    assert_eq!(messages[4]["role"], "user");
    assert_eq!(messages[4]["content"][0]["text"], PICTURES);
    assert_eq!(messages[4]["content"][1]["text"], "Screenshot 1:");
    assert_eq!(messages[4]["content"][2]["image_url"]["url"], "data:image/png;base64,SHOT1");
    // A model that refuses them gets words in their place, and no more pictures.
    let mut island = Island::default();
    let mut body = question("Guarda la pagina", &["browser_screenshot"]);
    let refused = Reply::Json(400, json!({ "error": "image input is not supported" }).to_string());
    let replies = vec![shot(), refused, calls("c2", "browser_screenshot", "{\"tab\":1}"), answer("Non vedo.")];
    let (outcome, requests) = turn(replies, &mut body, &rules("shots-refused", ""), &mut island);
    assert!(outcome.unwrap().fixes.contains(&"without pictures"));
    // Said in the tool's answer: no message of the user's after it.
    let retried = requests[2]["messages"].as_array().unwrap();
    assert_eq!(retried.len(), 4);
    assert!(retried[3]["content"].as_str().unwrap().ends_with(NO_PICTURES));
    let last = requests[3]["messages"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(last["role"], "tool", "none after the refusal");
    assert!(last["content"].as_str().unwrap().ends_with(NO_PICTURES));
    assert_eq!(requests[3]["messages"][1]["content"], "Guarda la pagina", "the question as it was");
    // Once a request with them was answered, a refusal is about something else: asked again as it was.
    let mut island = Island::default();
    // (the round in between takes none: what counts is that they were answered)
    let mut body = question("Guarda la pagina", &["browser_screenshot", "browser_click"]);
    let replies = vec![shot(), calls("c2", "browser_click", "{\"tab\":1,\"ref\":3}"), refused_again(), answer("Fatto.")];
    let (outcome, requests) = turn(replies, &mut body, &rules("shots-seen", ""), &mut island);
    assert_eq!(outcome.unwrap().fixes, ["asked again"]);
    assert_eq!(requests[3]["messages"][4]["content"][0]["text"], PICTURES, "the pictures still go");
}

fn refused_again() -> Reply {
    Reply::Json(400, json!({ "error": "Failed to parse tool call" }).to_string())
}

#[test]
fn a_long_turn_keeps_only_the_newest_screenshots() {
    use lumo_local::guard::{keep_last_pictures, pictures_message, PICTURES};
    let tool = |n: u32| json!({ "role": "tool", "tool_call_id": format!("c{n}"), "content": format!("shot {n}") });
    let mut body = json!({ "messages": [
        { "role": "system", "content": "s" }, { "role": "user", "content": "q" },
        tool(1), pictures_message(&["A".into(), "B".into()]),
        tool(2), pictures_message(&["C".into()]),
        tool(3), pictures_message(&["D".into()]),
    ] });
    keep_last_pictures(&mut body, 3);
    let m = body["messages"].as_array().unwrap();
    let urls: Vec<&str> = m.iter().filter_map(|m| m["content"].as_array()).flatten().filter_map(|p| p.pointer("/image_url/url").and_then(Value::as_str)).collect();
    assert_eq!(urls, ["data:image/png;base64,B", "data:image/png;base64,C", "data:image/png;base64,D"]);
    assert_eq!(m.len(), 8);
    // B keeps its name: it can't pass for the first call's.
    let first: Vec<&str> = m[3]["content"].as_array().unwrap().iter().filter_map(|p| p["text"].as_str()).collect();
    assert_eq!(first[0], PICTURES);
    assert!(first[1].starts_with("(The first of these were left out"));
    assert_eq!(first[2], "Screenshot 2:");
    keep_last_pictures(&mut body, 3);
    assert_eq!(body["messages"][3]["content"].as_array().unwrap().len(), 4, "said once");
    keep_last_pictures(&mut body, 1);
    let m = body["messages"].as_array().unwrap();
    assert_eq!(m.len(), 6, "the emptied ones are taken out");
    assert!(m[2]["content"].as_str().unwrap().starts_with("shot 1\n\n(Its screenshot was left out"));
    assert!(m[3]["content"].as_str().unwrap().starts_with("shot 2\n\n(Its screenshot"));
    assert_eq!(m[5]["content"][0]["text"], PICTURES);
}

#[test]
fn the_older_screenshots_go_all_at_once_so_the_prompt_s_start_stays_the_same() {
    use lumo_local::guard::{pictures_in, KEEP_PICTURES, MAX_PICTURES};
    let mut island = Island::default();
    let shot = |n: u32| calls(&format!("c{n}"), "browser_screenshot", &format!("{{\"tab\":{n}}}"));
    let mut replies: Vec<Reply> = (1..=8).map(shot).collect();
    replies.push(answer("Ho visto."));
    let mut body = question("Gioca", &["browser_screenshot"]);
    let r = Rules { max_rounds: 12, ..rules("shots-batch", "") };
    let (outcome, requests) = turn(replies, &mut body, &r, &mut island);
    assert_eq!(outcome.unwrap().text, "Ho visto.");
    let count: Vec<usize> = requests.iter().map(pictures_in).collect();
    assert_eq!(count, [0, 1, 2, 3, 4, 5, MAX_PICTURES, KEEP_PICTURES, KEEP_PICTURES + 1]);
    // Up to MAX_PICTURES, each request starts as the one before it did: the
    // server's cache of the prompt holds. Then the older ones go together.
    let messages = |i: usize| requests[i]["messages"].as_array().unwrap().clone();
    for i in 1..MAX_PICTURES {
        let (before, after) = (messages(i), messages(i + 1));
        assert_eq!(after[..before.len()], before[..], "request {}", i + 1);
    }
    let (before, after) = (messages(MAX_PICTURES), messages(MAX_PICTURES + 1));
    assert_ne!(after.get(..before.len()), Some(&before[..]), "the older pictures went, once");
    let (before, after) = (messages(MAX_PICTURES + 1), messages(MAX_PICTURES + 2));
    assert_eq!(after[..before.len()], before[..], "and the start holds again");
}

#[test]
fn a_pdf_s_pages_a_model_refuses_go_again_as_its_text() {
    let mut island = Island::default();
    let user = json!({ "role": "user", "content": [{ "type": "image_url", "image_url": { "url": "data:image/png;base64,AA" } }, { "type": "text", "text": "Cosa c'è?" }] });
    let text = json!({ "role": "user", "content": "File: a.pdf\nFile contents:\ne^x = 1 + x\n\nCosa c'è?" });
    let mut body = request(user, &[]);
    let replies = vec![Reply::Json(400, json!({ "error": "image input is not supported" }).to_string()), answer("Una formula.")];
    let r = Rules { text_only: Some(text.clone()), ..rules("pdf-pages", "") };
    let (outcome, requests) = turn(replies, &mut body, &r, &mut island);
    assert_eq!(outcome.unwrap().fixes, ["without pictures"]);
    assert_eq!(requests[1]["messages"][1], text);
    assert_eq!(body["messages"][1], text);
}

#[test]
fn tools_a_model_refuses_are_left_out_and_the_question_asked_again() {
    let mut island = Island::default();
    let refused = || Reply::Json(400, json!({ "error": { "message": "tools not supported" } }).to_string());
    let replies = vec![refused(), refused(), answer("Ciao.")];
    let (outcome, requests) = turn(replies, &mut question("Ciao", &["set_timer"]), &rules("no-tools", ""), &mut island);
    assert_eq!(outcome.unwrap().fixes, ["asked again", "without tools"]);
    assert!(requests[1].get("tools").is_some());
    assert!(requests[2].get("tools").is_none());
    assert_eq!(requests[2]["messages"][0]["content"], "system without tools");
}

#[test]
fn a_refusal_after_tools_ran_is_asked_again_with_them_never_without() {
    let mut island = Island::default();
    let refused = || Reply::Json(400, json!({ "error": "Failed to parse tool call" }).to_string());
    // Once: the same request again, and it goes.
    let replies = vec![calls("c1", "workspace_read", "{}"), refused(), answer("Letto.")];
    let (outcome, requests) = turn(replies, &mut question("Leggi", &["workspace_read"]), &rules("refused-once", ""), &mut island);
    let outcome = outcome.unwrap();
    assert_eq!((outcome.fixes.as_slice(), outcome.text.as_str()), (["asked again"].as_slice(), "Letto."));
    assert!(requests[2].get("tools").is_some());
    assert_eq!(outcome.notes, [r#"Status(400, "Failed to parse tool call")"#]);
    // Twice: said, the tools stay.
    let replies = vec![calls("c1", "workspace_read", "{}"), refused(), refused()];
    let (outcome, requests) = turn(replies, &mut question("Leggi", &["workspace_read"]), &rules("refused-twice", ""), &mut island);
    assert_eq!(outcome.unwrap_err(), Failure::Status(400, "Failed to parse tool call".into()));
    assert!(requests.iter().all(|r| r.get("tools").is_some()));
}

#[test]
fn an_answer_stopped_at_the_length_limit_says_so() {
    let mut island = Island::default();
    let replies = vec![Reply::Events(vec![text("Una storia lunga"), finish("length"), DONE.into()])];
    let (outcome, _) = turn(replies, &mut question("Scrivi una storia", &[]), &rules("length", ""), &mut island);
    assert_eq!(outcome.unwrap().end, End::Cut);
    // Answered whole, the same.
    lumo_local::turn::hung("length-whole", true);
    let (outcome, _) = turn(vec![Reply::Json(200, json!({ "choices": [{ "message": { "content": "Lunga" }, "finish_reason": "length" }] }).to_string())], &mut question("x", &[]), &rules("length-whole", ""), &mut island);
    assert_eq!(outcome.unwrap().end, End::Cut);
}

#[test]
fn a_tool_of_the_catalog_is_loaded_when_called_then_called_again() {
    let mut island = Island { catalog: vec!["mail_read".into(), "listen".into()], ..Island::default() };
    let replies = vec![calls("c1", "mail_read", "{}"), calls("c2", "mail_read", "{\"id\":1}"), answer("Ecco la mail.")];
    let (outcome, requests) = turn(replies, &mut question("Leggi la mail", &["set_timer", MORE]), &rules("catalog", ""), &mut island);
    assert_eq!(outcome.unwrap().fixes, ["tools loaded"]);
    assert_eq!(last_said(&requests[1]), "mail_read is loaded now, nothing was done yet: call it again with its arguments.");
    assert_eq!(offered(&requests[1]), ["set_timer", MORE, "mail_read"]);
    assert_eq!(requests[1]["messages"][0]["content"], "system with set_timer, lumo_tools, mail_read");
    assert_eq!(island.ran, [("mail_read".to_string(), json!({ "id": 1 }))]);
}

#[test]
fn tools_asked_for_by_name_are_loaded() {
    let mut island = Island { catalog: vec!["listen".into()], ..Island::default() };
    let replies = vec![calls("c1", MORE, "{\"names\":[\"listen\",\"nope\"]}"), calls("c2", MORE, "{\"names\":[\"nope\"]}"), answer("Ok.")];
    let (_, requests) = turn(replies, &mut question("Ascolta la cartella", &[MORE]), &rules("more", ""), &mut island);
    assert_eq!(last_said(&requests[1]), "Loaded: listen. Call them now.");
    assert_eq!(offered(&requests[1]), [MORE, "listen"]);
    assert_eq!(last_said(&requests[2]), "None of those is in the catalog: nothing was loaded.");
    assert!(island.ran.is_empty());
}

#[test]
fn a_model_that_keeps_calling_tools_stops_after_the_last_round() {
    let mut island = Island::default();
    let replies = (0..3).map(|i| calls(&format!("c{i}"), "set_timer", "{}")).collect();
    let r = Rules { max_rounds: 2, ..rules("rounds", "") };
    let (outcome, requests) = turn(replies, &mut question("x", &["set_timer"]), &r, &mut island);
    let outcome = outcome.unwrap();
    assert_eq!((outcome.end, outcome.rounds), (End::Rounds, 2));
    assert_eq!((island.ran.len(), requests.len()), (2, 3));
}

#[test]
fn stop_mid_answer_keeps_what_was_shown_and_the_question() {
    let mut island = Island::default();
    let mut body = question("Raccontami", &[]);
    let fake = serve(vec![Reply::Hold(vec![text("Mezza risposta")])]);
    let to = fake.endpoint();
    let r = rules("stop", "");
    let stopped = block_on(async { tokio::time::timeout(Duration::from_millis(800), run(&to, &mut body, &r, &mut island)).await });
    assert!(stopped.is_err());
    assert_eq!(island.shown.last().unwrap(), "Mezza risposta");
    assert_eq!(body["messages"][1]["content"], "Raccontami");
}

#[test]
fn lm_studio_s_engine_failing_is_asked_again_and_never_costs_the_tools() {
    let engine = "Engine protocol predict request failed: fetch failed";
    // In the stream, then as a 400: the same request again, tools and stream kept.
    let mut island = Island::default();
    let replies = vec![Reply::Events(vec![json!({ "error": engine }).to_string()]), Reply::Json(400, json!({ "error": "terminated" }).to_string()), answer("Eccomi.")];
    let (outcome, requests) = turn(replies, &mut question("Ci sei?", &["set_timer"]), &rules("engine", ""), &mut island);
    let outcome = outcome.unwrap();
    assert_eq!((outcome.text.as_str(), outcome.fixes.as_slice(), outcome.whole), ("Eccomi.", ["asked again", "asked again"].as_slice(), false));
    assert_eq!(outcome.notes.len(), 2);
    assert!(requests.iter().all(|r| r["stream"] == true && r.get("tools").is_some()));
    // Four times: whole for this turn, not remembered for the next.
    let mut island = Island::default();
    let failing = || Reply::Events(vec![json!({ "error": "terminated" }).to_string()]);
    let replies = vec![failing(), failing(), failing(), failing(), whole("Eccomi.", &[])];
    let (outcome, requests) = turn(replies, &mut question("Ci sei?", &[]), &rules("engine2", ""), &mut island);
    let outcome = outcome.unwrap();
    assert_eq!(outcome.fixes, ["asked again", "asked again", "asked again", "answered whole"]);
    assert_eq!((requests.len(), requests[4]["stream"].as_bool()), (5, Some(false)));
    let (_, requests) = turn(vec![answer("Ciao.")], &mut question("Ciao", &[]), &rules("engine2", ""), &mut island);
    assert_eq!(requests[0]["stream"], true);
    // Whole too, and again: said in the end.
    let replies = vec![failing(), failing(), failing(), failing(), Reply::Json(400, json!({ "error": "terminated" }).to_string())];
    let (outcome, _) = turn(replies, &mut question("Ci sei?", &[]), &rules("engine3", ""), &mut island);
    assert!(outcome.unwrap_err().is_engine());
}

#[test]
fn unsloth_studio_losing_llama_server_after_the_tools_is_asked_again() {
    // Its words when its stream from llama-server broke, the model still in
    // memory: the last request again, the tools' round not made twice.
    let lost = "Lost connection to the model server. It may have crashed -- try reloading the model.";
    let mut island = Island::default();
    let mut body = question("Scrivi il file", &["set_timer"]);
    let replies = vec![calls("c1", "set_timer", "{\"seconds\":5}"), Reply::Events(vec![json!({ "error": { "message": lost } }).to_string()]), answer("Fatto.")];
    let (outcome, requests) = turn(replies, &mut body, &rules("unsloth-lost", ""), &mut island);
    let outcome = outcome.unwrap();
    assert_eq!((outcome.text.as_str(), outcome.fixes.as_slice()), ("Fatto.", ["asked again"].as_slice()));
    assert_eq!(island.ran.len(), 1);
    assert_eq!(requests[1]["messages"], requests[2]["messages"]);
    assert!(Failure::Server(lost.into()).is_engine());
    assert!(Failure::Server("Lost connection to llama-server".into()).is_engine());
}

#[test]
fn lm_studio_s_engine_failing_keeps_the_pictures() {
    let terminated = || Reply::Json(400, json!({ "error": "terminated" }).to_string());
    // The browser's screenshots: asked again with them, and sent on after.
    let mut island = Island::default();
    let mut body = question("Guarda la pagina", &["browser_screenshot"]);
    let replies = vec![calls("c1", "browser_screenshot", "{\"tab\":1}"), terminated(), answer("Vedo la pagina.")];
    let (outcome, requests) = turn(replies, &mut body, &rules("engine-shots", ""), &mut island);
    assert_eq!(outcome.unwrap().fixes, ["asked again"]);
    assert_eq!(requests[2]["messages"][4]["content"][2]["image_url"]["url"], "data:image/png;base64,SHOT1");
    // The user's own picture: still there when asked again.
    let mut island = Island::default();
    let user = json!({ "role": "user", "content": [{ "type": "text", "text": "Cos'è?" }, { "type": "image_url", "image_url": { "url": "data:image/png;base64,AA" } }] });
    let mut body = request(user, &[]);
    let (outcome, requests) = turn(vec![terminated(), answer("Un gatto.")], &mut body, &rules("engine-images", ""), &mut island);
    assert_eq!(outcome.unwrap().fixes, ["asked again"]);
    assert_eq!(requests[1]["messages"][1]["content"][1]["image_url"]["url"], "data:image/png;base64,AA");
}

#[test]
fn each_request_has_its_own_retries_when_the_engine_fails() {
    // Three failures before the tool call, three before the answer: streamed throughout.
    let mut island = Island::default();
    let failing = || Reply::Events(vec![json!({ "error": "terminated" }).to_string()]);
    let replies = vec![failing(), failing(), failing(), calls("c1", "set_timer", "{\"minutes\":5}"), failing(), failing(), failing(), answer("Fatto.")];
    let (outcome, requests) = turn(replies, &mut question("Timer di 5 minuti", &["set_timer"]), &rules("engine-rounds", ""), &mut island);
    let outcome = outcome.unwrap();
    assert_eq!((outcome.text.as_str(), outcome.whole, outcome.fixes.len()), ("Fatto.", false, 6));
    assert!(requests.iter().all(|r| r["stream"] == true));
}

#[test]
fn a_thing_said_done_with_no_tool_or_only_announced_goes_back_once() {
    // "I set it" with no tool called: back once, and then the tool is called.
    let mut island = Island::default();
    let replies = vec![answer("Ho impostato l'ascolto per la cartella Downloads."), calls("c1", "set_timer", "{\"minutes\":1}"), answer("Fatto.")];
    let (outcome, requests) = turn(replies, &mut question("Avvisami quando cambia la cartella", &["set_timer"]), &rules("said-done", ""), &mut island);
    let outcome = outcome.unwrap();
    assert_eq!((outcome.text.as_str(), outcome.fixes.as_slice()), ("Fatto.", ["done said, not made"].as_slice()));
    assert!(requests[1]["messages"].to_string().contains("you called no tool"));
    // Its answer stays shown, the tool's round under it.
    assert_eq!(outcome.answer(), "Ho impostato l'ascolto per la cartella Downloads.\n\nFatto.");
    assert_eq!(island.shown.last().unwrap(), "Ho impostato l'ascolto per la cartella Downloads.\n\nFatto.");
    // "Let me read it first" and nothing more: back once; a second time, it is the answer.
    let mut island = Island::default();
    let replies = vec![answer("Let me read the file first."), answer("Let me read the file first.")];
    let (outcome, requests) = turn(replies, &mut question("Allungalo", &["workspace_read"]), &rules("announced", ""), &mut island);
    assert_eq!(outcome.unwrap().fixes, ["stopped before the tool"]);
    assert_eq!(requests.len(), 2);
    // A change asked for, the file copied, and the answer ends with nothing changed: back once.
    let mut island = Island::default();
    let replies = vec![calls("c1", "workspace_copy", "{\"path\":\"a.txt\"}"), answer("Copiato."), calls("c2", "workspace_edit", "{\"path\":\"a.txt\",\"old\":\"a\",\"new\":\"b\"}"), answer("Fatto.")];
    let (outcome, _) = turn(replies, &mut question("Nel file cambia a con b", &["workspace_copy", "workspace_edit"]), &rules("left-undone", "Nel file cambia a con b"), &mut island);
    let outcome = outcome.unwrap();
    assert_eq!((outcome.text.as_str(), outcome.fixes.as_slice()), ("Fatto.", ["stopped before the tool"].as_slice()));
    // A plain answer, or one with no tools offered, stays as it is.
    let (outcome, requests) = turn(vec![answer("Il file ha 12 righe.")], &mut question("Quante righe?", &["workspace_read"]), &rules("plain", ""), &mut Island::default());
    assert!(outcome.unwrap().fixes.is_empty());
    assert_eq!(requests.len(), 1);
}

#[test]
fn nothing_written_after_the_tools_asks_once_for_the_answer() {
    let mut island = Island::default();
    let replies = vec![calls("c1", "web_search", "{\"query\":\"Cracovia\"}"), answer(""), answer("Ecco le notizie.")];
    let (outcome, requests) = turn(replies, &mut question("Cerca Cracovia", &["web_search"]), &rules("silent", ""), &mut island);
    let outcome = outcome.unwrap();
    assert_eq!((outcome.text.as_str(), outcome.fixes.as_slice()), ("Ecco le notizie.", ["no answer after the tools"].as_slice()));
    assert!(requests[2]["messages"].to_string().contains("you wrote nothing after the tool results"));
    // Silent a second time: that is the answer (the chat says there was no text).
    let replies = vec![calls("c1", "web_search", "{\"query\":\"x\"}"), answer(""), answer("")];
    let (outcome, requests) = turn(replies, &mut question("Cerca x", &["web_search"]), &rules("silent-twice", ""), &mut Island::default());
    assert_eq!(outcome.unwrap().text, "");
    assert_eq!(requests.len(), 3);
}

#[test]
fn a_gemma_call_left_in_the_text_is_made() {
    let mut island = Island::default();
    let gemma = "<|tool_call>call:workspace_write{content:<|\"|>Mele\nPere\nBanane\n<|\"|>,path:<|\"|>frutti.txt<|\"|>}<tool_call|>";
    let replies = vec![answer(gemma), answer("Fatto: il terzo è Banane.")];
    let (outcome, requests) = turn(replies, &mut question("Crea frutti.txt", &["workspace_write"]), &rules("gemma-text", ""), &mut island);
    let outcome = outcome.unwrap();
    assert_eq!(outcome.fixes, ["call read from the text"]);
    assert_eq!(island.ran, [("workspace_write".to_string(), json!({ "content": "Mele\nPere\nBanane\n", "path": "frutti.txt" }))]);
    assert_eq!(requests[1]["messages"][2]["tool_calls"][0]["id"], "call_1_0");
    assert_eq!(outcome.answer(), "Fatto: il terzo è Banane.");
}

#[test]
fn the_same_change_asked_twice_is_made_once_and_said_once() {
    let mut island = Island::default();
    let write = "{\"path\":\"a.txt\",\"content\":\"lungo\"}";
    let replies = vec![
        Reply::Events(vec![text("Ho riscritto il file."), call("c1", "workspace_write", write), finish("tool_calls"), DONE.into()]),
        Reply::Events(vec![text("Ho riscritto il file."), call("c2", "workspace_write", write), finish("tool_calls"), DONE.into()]),
        answer("Ho riscritto il file."),
    ];
    let (outcome, requests) = turn(replies, &mut question("Riscrivi", &["workspace_write"]), &rules("twice", ""), &mut island);
    let outcome = outcome.unwrap();
    assert_eq!(island.ran.len(), 1);
    assert_eq!(outcome.fixes, ["same call again"]);
    assert!(last_said(&requests[2]).contains("already ran"));
    assert_eq!(outcome.answer(), "Ho riscritto il file.");
}

// ── The plan (plan.rs) ───────────────────────────────────────────────────────

const PLAN_ABC: &str = r#"{"plan":[{"step":"A","status":"in_progress"},{"step":"B","status":"pending"},{"step":"C","status":"pending"}]}"#;
const PLAN_DONE: &str = r#"{"plan":[{"step":"A","status":"completed"},{"step":"B","status":"completed"},{"step":"C","status":"completed"}]}"#;

#[test]
fn a_plan_left_behind_the_work_is_reminded_then_checked_at_the_end() {
    let mut island = Island::default();
    let replies = vec![
        calls("c1", "update_plan", PLAN_ABC),
        calls("c2", "workspace_write", "{\"path\":\"a\"}"),
        calls("c3", "workspace_write", "{\"path\":\"b\"}"),
        answer("Fatto!"),
        Reply::Events(vec![text("Aggiorno il piano."), call("c4", "update_plan", PLAN_DONE), finish("tool_calls"), DONE.into()]),
        answer("OK"),
    ];
    let mut body = question("Fai A, B e C", &["update_plan", "workspace_write"]);
    let (outcome, requests) = turn(replies, &mut body, &rules("plan-behind", ""), &mut island);
    let outcome = outcome.unwrap();
    assert_eq!(outcome.fixes, ["plan reminded", "plan behind the work"]);
    // One round of other tools: nothing yet; two: the reminder, under the result.
    assert_eq!(last_said(&requests[2]), "workspace_write done");
    let reminded = last_said(&requests[3]);
    assert!(reminded.starts_with("workspace_write done\n\n(Lumo: your plan on the Plan island shows step 1 \"A\" in progress"), "{reminded}");
    // The answer with the plan behind: sent back once, unseen. The answer
    // stays as it was shown, and nothing more is shown or said meanwhile.
    assert!(last_said(&requests[4]).contains("still shows 3 of 3 steps not completed"), "{}", last_said(&requests[4]));
    assert_eq!(outcome.answer(), "Fatto!");
    assert_eq!(island.shown.last().unwrap(), "Fatto!");
    assert!(!island.shown.iter().any(|s| s.contains("Aggiorno") || s.contains("OK")));
    assert_eq!(island.hushed, [true, false]);
    assert_eq!(island.doing.last(), Some(&Doing::Prompt), "{:?}", island.doing);
    assert_eq!(island.ran.last().unwrap(), &("update_plan".to_string(), serde_json::from_str::<Value>(PLAN_DONE).unwrap()));
    assert_eq!(requests.len(), 6);
}

#[test]
fn a_plan_kept_up_to_date_is_left_alone() {
    let mut island = Island::default();
    let a_done = r#"{"plan":[{"step":"A","status":"completed"},{"step":"B","status":"in_progress"}]}"#;
    let replies = vec![
        calls("c1", "update_plan", PLAN_ABC),
        calls("c2", "workspace_write", "{\"path\":\"a\"}"),
        calls("c3", "update_plan", a_done),
        answer("Ho fatto A, B te lo lascio."),
    ];
    let (outcome, requests) = turn(replies, &mut question("Fai A e B", &["update_plan", "workspace_write"]), &rules("plan-ok", ""), &mut island);
    assert!(outcome.unwrap().fixes.is_empty());
    assert_eq!(requests.len(), 4);
    // A question with no tools in a chat whose plan is under way: nothing about it.
    let earlier = Plan::from_input(&serde_json::from_str::<Value>(PLAN_ABC).unwrap());
    let r = Rules { plan: earlier, ..rules("plan-earlier", "") };
    let (outcome, requests) = turn(vec![answer("Sono le 15.")], &mut question("Che ore sono?", &["update_plan"]), &r, &mut Island::default());
    assert!(outcome.unwrap().fixes.is_empty());
    assert_eq!(requests.len(), 1);
}

#[test]
fn a_plan_from_an_earlier_question_left_behind_is_reminded_too() {
    let earlier = Plan::from_input(&serde_json::from_str::<Value>(PLAN_ABC).unwrap());
    let r = Rules { plan: earlier, ..rules("plan-earlier-behind", "") };
    let replies = vec![calls("c1", "workspace_write", "{\"path\":\"a\"}"), answer("Fatto A."), calls("c2", "update_plan", PLAN_DONE), answer("Fatto A.")];
    let (outcome, requests) = turn(replies, &mut question("Continua", &["update_plan", "workspace_write"]), &r, &mut Island::default());
    assert_eq!(outcome.unwrap().fixes, ["plan behind the work"]);
    assert!(last_said(&requests[2]).contains("step 1 \"A\" in progress"));
}

#[test]
fn a_plan_is_reminded_once_a_turn() {
    let mut island = Island::default();
    let write = |n: u32| calls(&format!("c{n}"), "workspace_write", &format!("{{\"path\":\"f{n}\"}}"));
    let mut replies = vec![calls("c0", "update_plan", PLAN_ABC)];
    replies.extend((1..=6).map(write));
    replies.extend([answer("Fatto!"), calls("c9", "update_plan", PLAN_DONE), answer("OK")]);
    let mut body = question("Fai A, B e C", &["update_plan", "workspace_write"]);
    let (outcome, requests) = turn(replies, &mut body, &rules("plan-once", ""), &mut island);
    // Six rounds with the plan left as it was: reminded after two, not again
    // after four and six (each reminder followed costs a round).
    assert_eq!(outcome.unwrap().fixes, ["plan reminded", "plan behind the work"]);
    let reminded: Vec<usize> = (1..=7).filter(|&i| last_said(&requests[i]).contains("(Lumo: your plan on the Plan island")).collect();
    assert_eq!(reminded, [3]);
    assert!(last_said(&requests[3]).contains("together with your next tool calls"), "{}", last_said(&requests[3]));
}

#[test]
fn a_list_of_steps_before_the_first_tools_is_shown_as_the_plan() {
    // The plan tool isn't loaded: it is, so the model can tick the list off.
    let mut island = Island { catalog: vec!["update_plan".into()], ..Island::default() };
    let first = Reply::Events(vec![
        text("Ecco come procedo:\n\n1. Creare la cartella\n2. Scrivere index.html\n\nInizio."),
        call("c1", "workspace_write", "{\"path\":\"a\"}"),
        finish("tool_calls"),
        DONE.into(),
    ]);
    let ticked = r#"{"plan":[{"step":"Creare la cartella","status":"completed"},{"step":"Scrivere index.html","status":"completed"}]}"#;
    let replies = vec![first, answer("Fatto."), calls("c2", "update_plan", ticked), answer("Fatto.")];
    let (outcome, requests) = turn(replies, &mut question("Fammi un sito", &["workspace_write"]), &rules("plan-list", ""), &mut island);
    let outcome = outcome.unwrap();
    assert_eq!(outcome.fixes, ["list shown as the plan", "plan behind the work"]);
    assert_eq!(island.plans, [json!({ "plan": [{ "step": "Creare la cartella", "status": "in_progress" }, { "step": "Scrivere index.html", "status": "pending" }] })]);
    assert_eq!(offered(&requests[1]), ["workspace_write", "update_plan"]);
    assert!(last_said(&requests[1]).contains("is now shown to the user as your plan on the Plan island, step 1 \"Creare la cartella\" in progress"), "{}", last_said(&requests[1]));
    assert_eq!(island.ran.last().unwrap().0, "update_plan");
}

#[test]
fn a_list_is_no_plan_when_the_tool_can_t_be_had_or_a_plan_was_made() {
    // No plan tool to load: the list stays text.
    let mut island = Island::default();
    let first = Reply::Events(vec![text("1. A\n2. B"), call("c1", "workspace_write", "{\"path\":\"a\"}"), finish("tool_calls"), DONE.into()]);
    let (outcome, requests) = turn(vec![first, answer("Ok.")], &mut question("Fai", &["workspace_write"]), &rules("plan-list-none", ""), &mut island);
    assert!(outcome.unwrap().fixes.is_empty());
    assert!(island.plans.is_empty());
    assert_eq!(last_said(&requests[1]), "workspace_write done");
    // Made with the tool in the same answer: the tool's plan is the plan.
    let mut island = Island::default();
    let first = Reply::Events(vec![text("1. A\n2. B"), call("c1", "update_plan", PLAN_ABC), finish("tool_calls"), DONE.into()]);
    let (_, requests) = turn(vec![first, answer("Ok.")], &mut question("Fai", &["update_plan"]), &rules("plan-list-tool", ""), &mut island);
    assert!(island.plans.is_empty());
    assert_eq!(last_said(&requests[1]), "update_plan done");
}

#[test]
fn a_job_of_several_changes_with_no_plan_is_asked_for_one_once() {
    let mut island = Island { catalog: vec!["update_plan".into()], ..Island::default() };
    let replies = vec![
        calls("c1", "workspace_write", "{\"path\":\"a\"}"),
        calls("c2", "workspace_write", "{\"path\":\"b\"}"),
        calls("c3", "update_plan", PLAN_ABC),
        answer("Fatto A."),
    ];
    let (outcome, requests) = turn(replies, &mut question("Fammi un sito", &["workspace_write"]), &rules("plan-ask", ""), &mut island);
    let outcome = outcome.unwrap();
    assert_eq!(outcome.fixes[0], "plan asked for");
    assert_eq!(last_said(&requests[1]), "workspace_write done");
    assert!(last_said(&requests[2]).starts_with("workspace_write done\n\n(Lumo: this job is taking several steps"), "{}", last_said(&requests[2]));
    assert_eq!(offered(&requests[2]), ["workspace_write", "update_plan"]);
    // Rounds that only read change nothing: no plan asked for.
    let replies = vec![calls("c1", "web_search", "{\"q\":1}"), calls("c2", "web_search", "{\"q\":2}"), answer("Ecco.")];
    let (outcome, _) = turn(replies, &mut question("Cerca", &["web_search", "update_plan"]), &rules("plan-ask-read", ""), &mut Island::default());
    assert!(outcome.unwrap().fixes.is_empty());
}

#[test]
fn an_answer_whose_plan_check_goes_back_to_work_stays() {
    // Asked, unseen, to put its plan right after its answer, the model goes
    // back to work with other tools: the answer it gave stays, on the island
    // and in what is kept of the turn.
    let mut island = Island::default();
    let replies = vec![
        calls("c1", "update_plan", PLAN_ABC),
        calls("c2", "workspace_write", "{\"path\":\"a\"}"),
        calls("c3", "workspace_write", "{\"path\":\"b\"}"),
        answer("Fatto A."),
        calls("c4", "workspace_write", "{\"path\":\"c\"}"),
        answer("Fatto anche C."),
    ];
    let mut body = question("Fai A, B e C", &["update_plan", "workspace_write"]);
    let (outcome, requests) = turn(replies, &mut body, &rules("plan-back-to-work", ""), &mut island);
    let outcome = outcome.unwrap();
    assert_eq!(requests.len(), 6);
    assert_eq!(island.hushed, [true, false]);
    assert_eq!(outcome.answer(), "Fatto A.\n\nFatto anche C.");
    assert_eq!(island.shown.last().unwrap(), "Fatto A.\n\nFatto anche C.");
}

#[test]
fn a_plan_check_whose_call_is_left_in_the_text_stays_unseen() {
    let mut island = Island::default();
    let check = format!("Aggiorno il piano.<tool_call>{{\"name\":\"update_plan\",\"arguments\":{PLAN_DONE}}}</tool_call>");
    let replies = vec![
        calls("c1", "update_plan", PLAN_ABC),
        calls("c2", "workspace_write", "{\"path\":\"a\"}"),
        calls("c3", "workspace_write", "{\"path\":\"b\"}"),
        answer("Fatto!"),
        answer(&check),
        answer("OK"),
    ];
    let mut body = question("Fai A, B e C", &["update_plan", "workspace_write"]);
    let (outcome, _) = turn(replies, &mut body, &rules("plan-check-text", ""), &mut island);
    let outcome = outcome.unwrap();
    assert_eq!(outcome.answer(), "Fatto!");
    assert!(!island.shown.iter().any(|s| s.contains("Aggiorno")), "{:?}", island.shown);
    assert_eq!(island.shown.last().unwrap(), "Fatto!");
    assert_eq!(island.ran.last().unwrap().0, "update_plan");
}

#[test]
fn a_long_call_after_some_text_is_said_until_it_is_made() {
    // The text before the call isn't sent again while the call comes in, or
    // the island would drop "Calling workspace_write" a moment after saying it.
    let mut island = Island::default();
    let mut events = vec![text("Scrivo il file."), call("c1", "workspace_write", "{\"path\":\"a\",\"content\":\"")];
    events.extend((0..6).map(|_| call("", "", "riga ")));
    events.extend([call("", "", "\"}"), finish("tool_calls"), DONE.into()]);
    let replies = vec![Reply::Paced(events, Duration::from_millis(100)), answer("Fatto.")];
    let (outcome, _) = turn(replies, &mut question("Scrivi a", &["workspace_write"]), &rules("long-call", ""), &mut island);
    assert_eq!(outcome.unwrap().answer(), "Scrivo il file.\n\nFatto.");
    assert!(island.doing.contains(&Doing::Calling("workspace_write".into())));
    let again = island.shown.iter().filter(|s| *s == "Scrivo il file.").count();
    assert!(again <= 2, "{:?}", island.shown);
}

#[test]
fn half_a_thinking_tag_never_shows() {
    let mut island = Island::default();
    let events = vec![text("Ecco. <thi"), text("nk>penso"), text(" ancora"), text("</think>Risposta."), finish("stop"), DONE.into()];
    let (outcome, _) = turn(vec![Reply::Paced(events, Duration::from_millis(100))], &mut question("x", &[]), &rules("half-tag", ""), &mut island);
    assert_eq!(outcome.unwrap().text, "Ecco. Risposta.");
    assert!(!island.shown.iter().any(|s| s.contains('<')), "{:?}", island.shown);
    assert_eq!(island.shown.last().unwrap(), "Ecco. Risposta.");
}

#[test]
fn endless_call_arguments_are_too_large() {
    let piece = "x".repeat(lumo_local::transport::MAX_LINE / 2);
    let mut events = vec![call("c1", "workspace_write", "{\"content\":\"")];
    events.extend((0..10).map(|_| call("", "", &piece)));
    events.extend([call("", "", "\"}"), finish("tool_calls"), DONE.into()]);
    let mut island = Island::default();
    let (outcome, _) = turn(vec![Reply::Events(events), answer("Fatto.")], &mut question("x", &["workspace_write"]), &rules("endless-args", ""), &mut island);
    assert_eq!(outcome.unwrap_err(), Failure::TooLarge);
    assert!(island.ran.is_empty());
}

#[test]
fn every_piece_of_the_stream_is_a_sign_of_life() {
    // A model that reasons for long shows nothing, yet each piece that comes
    // says it is at work: the island never takes it for stuck.
    let mut island = Island::default();
    let mut events: Vec<String> = (0..4).map(|_| reasoning("hmm")).collect();
    events.extend([text("Fa 4."), finish("stop"), DONE.into()]);
    let (outcome, _) = turn(vec![Reply::Paced(events, Duration::from_millis(50))], &mut question("2+2?", &[]), &rules("signal-chunks", ""), &mut island);
    assert_eq!(outcome.unwrap().text, "Fa 4.");
    // Before any text showed: the request, at least one piece of reasoning
    // read on its own, and the piece that brought the text. The network may
    // join pieces that come 50 ms apart, so this holds as soon as the first
    // reasoning is read before the text is written, 200 ms after it. The
    // answer is one more sign after the text.
    let before_text = island.signals_before_text.unwrap();
    assert!(before_text >= 3, "{before_text}");
    assert!(island.signals > before_text, "{}", island.signals);

    // A tool starting and ending is one too, and so is the whole answer of a
    // model that streams no more.
    let mut island = Island::default();
    let replies = vec![calls("c1", "set_timer", "{\"minutes\":5}"), answer("Fatto.")];
    let (outcome, _) = turn(replies, &mut question("Timer di 5 minuti", &["set_timer"]), &rules("signal-tools", ""), &mut island);
    assert_eq!(outcome.unwrap().text, "Fatto.");
    let before = island.signals_at_call[0];
    // Request, at least one piece, answer, then the call starting.
    assert!(before >= 4, "{before}");
    // The call ending, the next request, its piece and its answer.
    assert!(island.signals >= before + 4, "{}", island.signals);
    lumo_local::turn::hung("signal-whole", true);
    let mut island = Island::default();
    let (outcome, _) = turn(vec![whole("Ciao.", &[])], &mut question("Ciao", &[]), &rules("signal-whole", ""), &mut island);
    assert_eq!(outcome.unwrap().text, "Ciao.");
    assert_eq!(island.signals, 2, "the request and the whole answer");
}

#[test]
fn the_words_that_come_with_a_call_are_kept() {
    // Ollama, and servers that decode several tokens at once (MTP, a draft
    // model), send the last words of the text in the same piece as the call.
    let mut island = Island::default();
    let mut body = question("Leggi il progetto", &["workspace_read"]);
    let with_call = json!({ "choices": [{ "delta": { "content": " file uno per uno.", "tool_calls": [{ "index": 0, "id": "c1", "function": { "name": "workspace_read", "arguments": "{}" } }] } }] });
    let replies = vec![Reply::Events(vec![text("Ora leggo ogni"), with_call.to_string(), finish("tool_calls"), DONE.into()]), answer("Fatto.")];
    let (outcome, requests) = turn(replies, &mut body, &rules("with call", ""), &mut island);
    let outcome = outcome.unwrap();
    assert_eq!(outcome.said, ["Ora leggo ogni file uno per uno."]);
    assert!(island.shown.iter().any(|s| s == "Ora leggo ogni file uno per uno."), "{:?}", island.shown);
    assert_eq!(requests[1]["messages"][2]["content"], "Ora leggo ogni file uno per uno.");
    assert_eq!(island.ran.len(), 1);
}

#[test]
fn the_same_words_said_again_after_a_tool_show_once_while_the_turn_goes_on() {
    let mut island = Island::default();
    let mut body = question("Leggi il progetto", &["workspace_read"]);
    let said = "Ho copiato la cartella. Ora leggo i file uno per uno.";
    let replies = vec![calls_after(said, "c1"), calls_after(said, "c2"), answer("Ecco cosa fa.")];
    let (outcome, _) = turn(replies, &mut body, &rules("again", ""), &mut island);
    let outcome = outcome.unwrap();
    assert_eq!(outcome.answer(), format!("{said}\n\nEcco cosa fa."));
    // Never twice on the island, before the end either.
    assert!(island.shown.iter().all(|s| s.matches(said).count() <= 1), "{:?}", island.shown);
}

fn calls_after(said: &str, id: &str) -> Reply {
    Reply::Events(vec![text(said), call(id, "workspace_read", "{}"), finish("tool_calls"), DONE.into()])
}

#[test]
fn a_turn_can_run_on_another_thread() {
    // The app spawns it (tauri::async_runtime::spawn): its future must be Send.
    fn send<T: Send>(_: &T) {}
    let fake = serve(vec![answer("Ciao.")]);
    let to = fake.endpoint();
    let mut body = question("Ciao", &[]);
    let rules = rules("send", "");
    let mut island = Island::default();
    let turn = run(&to, &mut body, &rules, &mut island);
    send(&turn);
    drop(turn);
}

#[test]
fn the_context_fills_as_the_prompt_is_read_then_as_the_answer_comes() {
    // llama.cpp and Mantissa, asked with `return_progress`: 5 200 tokens kept from
    // before, 18 200 to read, said as it goes; then the answer on top.
    let mut island = Island::default();
    let replies = vec![Reply::Events(vec![progress(23_400, 5_200, 5_200), progress(23_400, 5_200, 14_600), progress(23_400, 5_200, 23_400), text("Memoria esaurita."), finish("stop"), usage(23_410), DONE.into()])];
    let r = Rules { before: Some(5_000), ..rules("progress", "") };
    let (outcome, _) = turn(replies, &mut question("Ecco il log: perché si è fermato?", &[]), &r, &mut island);
    assert_eq!(outcome.unwrap().used, Some(23_410));
    assert_eq!(island.filling[..3], [
        Filling { used: 5_200, estimate: false, reading: Some((0, 18_200)) },
        Filling { used: 14_600, estimate: false, reading: Some((9_400, 18_200)) },
        Filling { used: 23_400, estimate: false, reading: Some((18_200, 18_200)) },
    ]);
    // Then the prompt as the server said, and what the model made (its usage
    // says 10 at the end): no guess.
    assert_eq!(*island.filling.last().unwrap(), Filling { used: 23_410, estimate: false, reading: None });
    // And the words say how far it is.
    let reading = |read| Doing::Reading { read, total: 23_400, cache: 5_200, ms: 1000 };
    assert_eq!(island.doing, [Doing::Prompt, reading(5_200), reading(14_600), reading(23_400)]);
    // The exact count at the end, as before.
    assert_eq!(island.used, [23_410]);
}

#[test]
fn a_server_that_says_nothing_while_it_reads_fills_by_a_guess_as_it_writes() {
    // LM Studio, Ollama: the conversation as last counted, the new question
    // guessed (3 characters a token), and the tokens made on top: about.
    let mut island = Island::default();
    let question_text = "Ciao a tutti, come va?"; // 22 characters: 7 tokens
    let r = Rules { before: Some(5_000), ..rules("guess", "") };
    let (outcome, _) = turn(vec![answer("Bene.")], &mut question(question_text, &[]), &r, &mut island);
    outcome.unwrap();
    assert!(island.doing.iter().all(|d| !matches!(d, Doing::Reading { .. })));
    // (the 10 tokens its usage says it made at the end)
    assert_eq!(*island.filling.last().unwrap(), Filling { used: 5_000 + 7 + 10, estimate: true, reading: None });
}

#[test]
fn after_a_round_of_tools_the_guess_starts_from_what_the_server_counted() {
    let mut island = Island::default();
    let replies = vec![
        Reply::Events(vec![call("c1", "set_timer", r#"{"minutes":5}"#), finish("tool_calls"), usage(900), DONE.into()]),
        answer("Fatto."),
    ];
    let (outcome, _) = turn(replies, &mut question("Timer di 5 minuti", &["set_timer"]), &rules("guess-rounds", ""), &mut island);
    outcome.unwrap();
    // The second request: the 900 counted, the tool's answer guessed, 10 tokens made.
    let last = *island.filling.last().unwrap();
    assert!(last.estimate && last.used > 900 && last.used < 1_000, "{last:?}");
}

#[test]
fn the_answer_asks_no_more_than_the_context_leaves_as_the_tools_fill_it() {
    // Lumo asked Mantissa for 122,872 tokens on every round of a turn, set for
    // the question alone: once the tools' results grew the prompt to 12,399
    // tokens of its 131,072 the request asked more than was left, and the
    // server refused it.
    let mut island = Island::default();
    let mut body = question("Scrivi il gioco", &["workspace_write"]);
    body["max_tokens"] = json!(26_000);
    let wrote = Reply::Events(vec![call("c1", "workspace_write", r#"{"path":"a.txt","content":"x"}"#), finish("tool_calls"), usage(30_000), DONE.into()]);
    let fitting = Rules { context: 32_768, ..rules("fit", "Scrivi il gioco") };
    let (outcome, requests) = turn(vec![wrote, answer("Fatto.")], &mut body, &fitting, &mut island);
    assert_eq!(outcome.unwrap().text, "Fatto.");
    assert_eq!(requests[0]["max_tokens"], 26_000, "what fits is asked as it was");
    let second = requests[1]["max_tokens"].as_u64().unwrap();
    assert!((2_048..=32_768 - 30_000).contains(&second), "{second}: what 30,000 tokens leave of 32,768");

    // A context that isn't known, or a request that leaves the length to the server, stays as it is.
    let mut body = question("Scrivi il gioco", &["workspace_write"]);
    let wrote = Reply::Events(vec![call("c1", "workspace_write", r#"{"path":"a.txt","content":"x"}"#), finish("tool_calls"), usage(30_000), DONE.into()]);
    let (_, requests) = turn(vec![wrote, answer("Fatto.")], &mut body, &rules("fit-unknown", ""), &mut island);
    assert_eq!(requests[1]["max_tokens"], 8_192);
    let mut body = question("Scrivi il gioco", &["workspace_write"]);
    body.as_object_mut().unwrap().remove("max_tokens");
    let wrote = Reply::Events(vec![call("c1", "workspace_write", r#"{"path":"a.txt","content":"x"}"#), finish("tool_calls"), usage(30_000), DONE.into()]);
    let (_, requests) = turn(vec![wrote, answer("Fatto.")], &mut body, &Rules { context: 32_768, ..rules("fit-none", "") }, &mut island);
    assert!(requests[1].get("max_tokens").is_none());
}

#[test]
fn the_language_line_ends_each_rounds_last_tool_result() {
    // Qwen4 35B A3B on Mantissa answered an Italian question in English after a
    // web search: the line goes where it reads last, after every round's results.
    let mut island = Island::default();
    let mut body = question("Quindi conosci il finale di gta 6???", &["web_search", "web_fetch"]);
    let replies = vec![
        Reply::Events(vec![call("c1", "web_search", "{\"query\":\"GTA 6 ending\"}"), finish("tool_calls"), DONE.into()]),
        Reply::Events(vec![call("c2", "web_fetch", "{\"url\":\"https://example.com\"}"), finish("tool_calls"), DONE.into()]),
        answer("Sì, l'ultima missione si chiama The End of the Road."),
    ];
    let line = "(Lumo: answer in the language of the user's message \"Quindi conosci il finale di gta 6???\".)";
    let with_line = Rules { after_tools: Some(line.to_string()), ..rules("language-line", "Quindi conosci il finale di gta 6???") };
    let (outcome, requests) = turn(replies, &mut body, &with_line, &mut island);
    assert_eq!(outcome.unwrap().text, "Sì, l'ultima missione si chiama The End of the Road.");
    let last = |r: &Value| r["messages"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(last(&requests[1])["role"], "tool");
    assert_eq!(last(&requests[1])["content"], format!("web_search done\n\n{line}"));
    // The round before keeps its line as it was: the server reads on from it.
    assert_eq!(requests[2]["messages"][3]["content"], format!("web_search done\n\n{line}"));
    assert_eq!(last(&requests[2])["content"], format!("web_fetch done\n\n{line}"));
    // Without it nothing is added.
    let mut island = Island::default();
    let replies = vec![Reply::Events(vec![call("c1", "web_search", "{\"query\":\"x\"}"), finish("tool_calls"), DONE.into()]), answer("Ok.")];
    let (_, requests) = turn(replies, &mut question("x", &["web_search"]), &rules("no-language-line", "x"), &mut island);
    assert_eq!(last(&requests[1])["content"], "web_search done");
}
