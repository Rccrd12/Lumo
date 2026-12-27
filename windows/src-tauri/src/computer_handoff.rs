// The work on the screen handed to the models picked in Settings → Security
// (Plans, Carries out), whatever their provider. Claude Code hands it to
// Claude Code's own agents (claude_code.rs computer_agents); a model of
// another provider, an API one's or a local one's, Lumo runs itself, in a
// chat of its own the user never sees: `{chat}#plans` for the one that plans,
// `{chat}#carries-out` for the one that carries the plan out. Each is a turn
// on the screen like the chat's (chat.rs send), with only the tools
// its part needs, and its plan shows in the chat it works for.
//
// Two tools reach them, for the chat's model or the one that plans:
// `carry_out` hands a plan to the one that carries it out, `computer_task`
// hands the whole job to the one that plans (computer_tools.rs, read by
// lumo-hook too, which brings Claude Code's calls here: pipe.rs `lumo_handoff`).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use tauri::{AppHandle, Manager};

use crate::chat::Chat;
use crate::computer_tool_defs::{CARRY_OUT, CHECK_SCREEN, COMPUTER_NAMES, COMPUTER_TASK};
use crate::orchestra::Pick;

/// The chat of the model that plans, after the chat's id.
const PLANS: &str = "#plans";
/// The chat of the model that carries the plan out, after the chat's id.
const CARRIES_OUT: &str = "#carries-out";

/// The computer tools that only look: what the one that plans may use itself.
const LOOKING: &[&str] = &["screenshot", "zoom", "cursor_position", "wait"];

/// A part of the job, in a chat of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Plans,
    CarriesOut,
}

impl Part {
    fn suffix(self) -> &'static str {
        match self {
            Part::Plans => PLANS,
            Part::CarriesOut => CARRIES_OUT,
        }
    }
}

/// The chat `chat` works for and its part, when it is one Lumo runs here.
pub fn part_of(chat: &str) -> Option<(&str, Part)> {
    if let Some(parent) = chat.strip_suffix(PLANS) {
        return Some((parent, Part::Plans));
    }
    chat.strip_suffix(CARRIES_OUT).map(|parent| (parent, Part::CarriesOut))
}

/// The chat the user sees for `chat`: itself, or the one its part works for.
pub fn shown_chat(chat: &str) -> &str {
    part_of(chat).map_or(chat, |(parent, _)| parent)
}

/// A provider Lumo runs in a chat of its own for a part, on the screen
/// through Lumo's tools (chat.rs send): every API one, every local one,
/// Codex, Copilot CLI and Cursor CLI. Not Claude Code, whose own agents take
/// the parts (claude_code.rs computer_agents), nor Antigravity CLI, which
/// Google's terms keep from running unasked (antigravity_cli.rs).
pub fn by_lumo(provider: &str) -> bool {
    matches!(provider, crate::chat::ANTHROPIC | "google" | "openai" | "openrouter" | crate::codex_chat::PROVIDER | crate::acp_chat::COPILOT | crate::acp_chat::CURSOR)
        || crate::local_chat::is_local(provider)
}

/// lumo-hook's hand-off tool for a CLI's chat on the screen (`--tools=`,
/// hook/src/mcp.rs Kit), as it hands the work on (`hands`), none for its own hands.
pub fn cli_kit(hands: Hands) -> &'static str {
    match hands {
        Hands::Own => "",
        Hands::CarryOut => "carryout",
        Hands::Task => "computertask",
    }
}

/// A CLI's question with the hand-off's note (`note`) in front of it, under the computer's.
pub fn before(note: &str, text: &str) -> String {
    if note.is_empty() {
        text.to_string()
    } else {
        format!("{}\n\n{text}", note.trim())
    }
}

/// `--tools=` lists joined: `a` then `b`, either of them empty.
pub fn kits(a: &str, b: &str) -> String {
    [a, b].into_iter().filter(|k| !k.is_empty()).collect::<Vec<_>>().join(",")
}

/// What the chat's model does with work on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hands {
    /// It does it itself, or Claude Code's agents do (claude_code.rs).
    Own,
    /// It plans, and `carry_out` hands the plan to the model picked to carry it out.
    CarryOut,
    /// `computer_task` hands the whole job to the model picked to plan it.
    Task,
}

/// How a chat on `provider` works on the screen with the picks of Settings:
/// a pick Lumo runs takes its part (`by_lumo`); a Claude Code one is Claude
/// Code's own agents, for a Claude Code chat only; any other does nothing yet.
/// None picked to carry out: the one that plans does.
pub fn hands(provider: &str, planner: &Pick, executor: &Pick) -> Hands {
    if by_lumo(&planner.provider) {
        return Hands::Task;
    }
    let executor = if executor.provider.is_empty() { planner } else { executor };
    // Claude Code planning: its own agent hands the plan on (claude_code.rs computer_agents).
    let agent_plans = provider == crate::claude_code::PROVIDER && planner.provider == crate::claude_code::PROVIDER;
    if by_lumo(&executor.provider) && !agent_plans {
        return Hands::CarryOut;
    }
    Hands::Own
}

/// The picks, as Settings has them now.
fn picks(app: &AppHandle) -> (Pick, Pick) {
    let s = app.state::<crate::Shared>().settings.lock().unwrap_or_else(|e| e.into_inner()).clone();
    (s.computer_planner, s.computer_executor)
}

/// How chat `chat` on `provider` works on the screen now (`hands`): a chat of
/// a part, as its part says; nothing new for a chat that can't use the computer.
pub fn hands_now(app: &AppHandle, chat: &str, provider: &str) -> Hands {
    match part_of(chat) {
        Some((_, Part::Plans)) => Hands::CarryOut,
        Some((_, Part::CarriesOut)) => Hands::Own,
        None => {
            let (planner, executor) = picks(app);
            hands(provider, &planner, &executor)
        }
    }
}

/// The hand-off tools as the API providers take them: id, words, schema.
fn api_tool(v: Value) -> (String, String, Value) {
    (v["name"].as_str().unwrap_or("").to_string(), v["description"].as_str().unwrap_or("").to_string(), v["inputSchema"].clone())
}

/// The tools of a turn on the screen of chat `chat`, for what it hands on
/// (`hands`): the one that plans looks and hands on, the one that carries
/// out has only the screen and its plan, a chat that hands the whole job on
/// keeps none of the screen's.
pub fn shape_tools(chat: &str, hands: Hands, tools: &mut Vec<(String, String, Value)>) {
    let screen = |id: &str| COMPUTER_NAMES.contains(&id);
    match part_of(chat).map(|(_, part)| part) {
        Some(Part::CarriesOut) => tools.retain(|(id, _, _)| screen(id) || id == crate::island_tools::UPDATE_PLAN),
        Some(Part::Plans) => tools.retain(|(id, _, _)| LOOKING.contains(&id.as_str()) || id == crate::island_tools::UPDATE_PLAN),
        None => {}
    }
    match hands {
        Hands::Own => {}
        Hands::CarryOut => {
            if part_of(chat).is_none() {
                // It looks and plans; the clicks and keys are the other model's.
                tools.retain(|(id, _, _)| !screen(id) || LOOKING.contains(&id.as_str()));
            }
            tools.push(api_tool(crate::computer_tool_defs::carry_out_tool()));
            tools.push(api_tool(crate::computer_tool_defs::check_screen_tool()));
        }
        Hands::Task => {
            tools.retain(|(id, _, _)| !screen(id));
            tools.push(api_tool(crate::computer_tool_defs::computer_task_tool()));
        }
    }
}

/// What the chat's model hands on, said in its system prompt (text the model reads).
pub const CARRY_OUT_NOTE: &str = "\n\nFor work on the screen, the user picked another model to carry it out: \
give your plan with update_plan and look with a screenshot, then hand the steps to carry_out instead of clicking \
and typing yourself, in the same message as the plan. When it answers, check the result with check_screen, a short \
question the same model answers at once from the screen, or with a screenshot when you need to see it, and hand on \
what is left, if anything.";

/// What a chat that hands the whole job on is told.
pub const TASK_NOTE: &str = "\n\nFor work on the screen, the user picked other models to do it: hand the whole \
job to computer_task, with every detail it needs, and tell the user what it says was done. Never use the screen \
yourself.";

/// What the one that plans is told, after the computer's note.
pub const PLANS_NOTE: &str = "\n\nYou plan a job on the user's screen and have it carried out by another model \
the user picked. Give your plan with update_plan, short, each step a goal, in the same message as a screenshot to \
see where things stand. Then hand the steps to carry_out, with everything it must know: it sees only what you give \
it. Never click or type yourself. When it answers, check the result with check_screen, a short question the same \
model answers at once from the screen, or with a screenshot when you need to see it, and hand on what is left. \
When the job is done, or can't be done, answer in a few sentences with what was done, in the user's language.";

/// What the one that carries the plan out is told, after the computer's note.
pub const CARRIES_OUT_NOTE: &str = "\n\nYou carry out a plan on the user's screen that another model wrote. In \
your first message, give that plan with update_plan, its first step in_progress, together with a screenshot. \
Then do every step in a row, without stopping and without asking: send the actions you can already see together \
in one act call, and mark each step completed in update_plan in the same message as your next action. When every \
step is done, or one can't be done, answer in a few sentences with what you did and what the screen shows now.";

/// The note of chat `chat`'s turn on the screen, for what it hands on.
pub fn note(chat: &str, hands: Hands) -> &'static str {
    match part_of(chat).map(|(_, part)| part) {
        Some(Part::Plans) => PLANS_NOTE,
        Some(Part::CarriesOut) => CARRIES_OUT_NOTE,
        None => match hands {
            Hands::Own => "",
            Hands::CarryOut => CARRY_OUT_NOTE,
            Hands::Task => TASK_NOTE,
        },
    }
}

// ── The chats of the parts ──────────────────────────────────────────────────

/// The parts at work, by their chat's id: Stop on the chat stops them too.
static RUNNING: Mutex<Option<HashMap<String, Arc<Chat>>>> = Mutex::new(None);

fn running() -> std::sync::MutexGuard<'static, Option<HashMap<String, Arc<Chat>>>> {
    RUNNING.lock().unwrap_or_else(|e| e.into_inner())
}

/// A part's place in RUNNING, taken for as long as this lives: a call dropped
/// halfway (the chat stopped, the hook gone) leaves it too, and stops the
/// part's own chat.
struct Place {
    id: String,
    chat: Arc<Chat>,
}

impl Place {
    /// The place of the part whose chat is `id`; None while one is at work there.
    fn take(id: &str) -> Option<Place> {
        let mut running = running();
        let parts = running.get_or_insert_with(HashMap::new);
        if parts.contains_key(id) {
            return None;
        }
        let chat = Arc::new(Chat::new(id));
        parts.insert(id.to_string(), chat.clone());
        Some(Place { id: id.to_string(), chat })
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        if let Some(parts) = running().as_mut() {
            parts.remove(&self.id);
        }
        self.chat.stop();
    }
}

/// The chat `chat`'s Stop: its parts at work stop with it.
pub fn stop(chat: &str) {
    let parts: Vec<Arc<Chat>> =
        running().as_ref().map(|m| m.iter().filter(|(id, _)| shown_chat(id) == chat).map(|(_, c)| c.clone()).collect()).unwrap_or_default();
    for part in parts {
        part.stop();
    }
}

/// The steps of `carry_out`'s input, each with words in it.
fn steps_of(input: &Value) -> Vec<String> {
    input["steps"].as_array().map(|a| a.iter().filter_map(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect()).unwrap_or_default()
}

/// What the one that carries out is sent: the goal, then the plan.
pub fn carry_out_query(input: &Value) -> Result<String, String> {
    let steps = steps_of(input);
    if steps.is_empty() {
        return Err("carry_out needs steps: a list of at least one, each with words in it. Nothing was done.".into());
    }
    let goal = input["goal"].as_str().map(str::trim).unwrap_or("");
    let list: Vec<String> = steps.iter().enumerate().map(|(i, s)| format!("{}. {s}", i + 1)).collect();
    let goal = if goal.is_empty() { String::new() } else { format!("The goal: {goal}\n\n") };
    Ok(format!("{goal}The plan:\n{}\n\nCarry it out now.", list.join("\n")))
}

/// The model that takes `part` of chat `chat`'s job: the one picked for it
/// (none picked to carry out: the one that plans); one Lumo can't run, none.
fn pick_for(app: &AppHandle, part: Part) -> Option<Pick> {
    let (planner, executor) = picks(app);
    let pick = match part {
        Part::Plans => planner,
        Part::CarriesOut if executor.provider.is_empty() => planner,
        Part::CarriesOut => executor,
    };
    by_lumo(&pick.provider).then_some(pick)
}

/// Runs `part` of chat `parent`'s job in its own chat, with `query`: its
/// answer, or why it couldn't.
async fn run(app: &AppHandle, parent: &str, part: Part, query: String) -> Result<String, String> {
    let Some(pick) = pick_for(app, part) else {
        return Err(match part {
            Part::Plans => "No model Lumo can run is picked to plan work on the screen: do the job yourself.",
            Part::CarriesOut => "No model Lumo can run is picked to carry out work on the screen: do the steps yourself.",
        }
        .into());
    };
    let id = format!("{parent}{}", part.suffix());
    let Some(place) = Place::take(&id) else {
        return Err("That model is already at work on this job: wait for its answer.".into());
    };
    let base = app.state::<crate::Shared>().settings.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let mut settings = crate::chat::with_pick(base, Some(&pick.provider), Some(&pick.model), Some(&pick.effort));
    settings.chat_computer_use = true;
    let reply = crate::chat::send_boxed(app.clone(), place.chat.clone(), settings, query).await;
    drop(place);
    let reply = reply?;
    let text = reply.text.trim().to_string();
    if reply.stopped {
        return Err(format!("The user stopped it.{}", if text.is_empty() { String::new() } else { format!(" What it said: {text}") }));
    }
    Ok(if text.is_empty() { "It answered nothing: take a screenshot to see what it did.".into() } else { text })
}

/// What the fast model is told for a quick look (text the model reads).
const CHECK_SYSTEM: &str = "You look at a screenshot of the user's screen and answer a question about it in one \
short sentence, yes or no first when it asks one. Say only what the screenshot shows; if it doesn't show it, say so.";

/// Whether the model `pick` can answer a quick question about a picture
/// with one request: an API provider's or a local one's, not a CLI's.
fn looks_quickly(pick: &Pick) -> bool {
    pick.provider == crate::chat::ANTHROPIC || crate::openai_compat::provider(&pick.provider).is_some() || crate::local_chat::is_local(&pick.provider)
}

/// `check_screen`: the question asked of the model picked to carry out, with
/// the screen as it is now, in one request at its lightest.
async fn check(app: &AppHandle, question: &str) -> Result<String, String> {
    let pick = pick_for(app, Part::CarriesOut).filter(looks_quickly).ok_or(
        "The model picked to carry out can't answer quick questions about the screen: take a screenshot yourself.",
    )?;
    let app2 = app.clone();
    let jpeg = tauri::async_runtime::spawn_blocking(move || crate::computer::screen_for_check(&app2)).await.map_err(|e| e.to_string())??;
    let answer = if pick.provider == crate::chat::ANTHROPIC {
        crate::claude::look(&pick.model, CHECK_SYSTEM, question, &jpeg).await
    } else if let Some(p) = crate::openai_compat::provider(&pick.provider) {
        crate::openai_compat::look(p, &pick.model, CHECK_SYSTEM, question, &jpeg).await
    } else {
        let settings = app.state::<crate::Shared>().settings.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let server = crate::local_chat::server(&settings, &pick.provider).ok_or("The local server picked to carry out isn't set up anymore.")?;
        crate::local_chat::look(&server, &pick.model, CHECK_SYSTEM, question, &jpeg).await
    };
    let answer = answer.map_err(|e| format!("The quick look failed ({e}): take a screenshot yourself."))?;
    Ok(format!("The fast model looked at the screen now: {}", answer.trim()))
}

/// A call of `carry_out` or `computer_task` from chat `chat`: what goes back,
/// and whether it failed.
pub async fn call(app: &AppHandle, chat: &str, tool: &str, input: &Value) -> (String, bool) {
    let parent = shown_chat(chat).to_string();
    let answer = match tool {
        CARRY_OUT => match carry_out_query(input) {
            Ok(query) => run(app, &parent, Part::CarriesOut, query).await,
            Err(e) => Err(e),
        },
        COMPUTER_TASK => match input["task"].as_str().map(str::trim).filter(|t| !t.is_empty()) {
            Some(task) => run(app, &parent, Part::Plans, format!("The job: {task}")).await,
            None => Err("computer_task needs the task, with every detail it needs. Nothing was done.".into()),
        },
        CHECK_SCREEN => match input["question"].as_str().map(str::trim).filter(|q| !q.is_empty()) {
            Some(question) => check(app, question).await,
            None => Err("check_screen needs the question.".into()),
        },
        other => Err(format!("Lumo has no tool called {other}.")),
    };
    match answer {
        Ok(text) => (text, false),
        Err(e) => (e, true),
    }
}

/// The same call from lumo-hook (`{"lumo_handoff": {"tool", "input", "chat"}}`): `{"text"}` or `{"error"}`.
pub async fn serve(app: &AppHandle, request: &Value) -> Value {
    let tool = request["tool"].as_str().unwrap_or("");
    let chat = request["chat"].as_str().unwrap_or("");
    let input = request.get("input").cloned().unwrap_or_else(|| json!({}));
    match call(app, chat, tool, &input).await {
        (text, false) => json!({ "text": text }),
        (e, true) => json!({ "error": e }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pick(provider: &str) -> Pick {
        Pick { provider: provider.into(), model: if provider.is_empty() { String::new() } else { "m".into() }, effort: String::new() }
    }

    #[test]
    fn a_parts_chat_is_the_chats_own_with_its_part_after_it() {
        assert_eq!(part_of("c1#plans"), Some(("c1", Part::Plans)));
        assert_eq!(part_of("c1#carries-out"), Some(("c1", Part::CarriesOut)));
        assert_eq!(part_of("c1"), None);
        assert_eq!(shown_chat("c1#carries-out"), "c1");
        assert_eq!(shown_chat("c1"), "c1");
    }

    #[test]
    fn a_part_dropped_halfway_leaves_its_place_and_stops() {
        let id = "handoff-dropped#carries-out";
        let place = Place::take(id).unwrap();
        assert!(Place::take(id).is_none(), "one at a time");
        let chat = place.chat.clone();
        assert!(!chat.stopper().is_stopped());
        // The call that waits for the part's answer, dropped as Stop does.
        let mut call = Box::pin(async move {
            let _place = place;
            std::future::pending::<()>().await;
        });
        let waker = std::task::Waker::noop();
        assert!(std::future::Future::poll(call.as_mut(), &mut std::task::Context::from_waker(waker)).is_pending());
        assert!(Place::take(id).is_none(), "still at work");
        drop(call);
        assert!(chat.stopper().is_stopped());
        assert!(Place::take(id).is_some(), "the next job can take it");
    }

    #[test]
    fn each_pick_takes_its_part_where_lumo_can_run_it() {
        let (none, cc, google, local, codex) = (pick(""), pick("claude-code"), pick("google"), pick("mantissa"), pick("codex"));
        // Nothing picked, or Claude Code's agents: as before.
        assert_eq!(hands("claude-code", &none, &none), Hands::Own);
        assert_eq!(hands("claude-code", &cc, &cc), Hands::Own);
        assert_eq!(hands("anthropic", &none, &none), Hands::Own);
        // A model Lumo runs carries out: the chat plans and hands on, unless Claude Code's agent plans.
        assert_eq!(hands("claude-code", &none, &google), Hands::CarryOut);
        assert_eq!(hands("claude-code", &cc, &google), Hands::Own);
        assert_eq!(hands("openai", &none, &local), Hands::CarryOut);
        // A model Lumo runs plans: the whole job goes to it, whatever carries out.
        assert_eq!(hands("claude-code", &google, &none), Hands::Task);
        assert_eq!(hands("anthropic", &local, &cc), Hands::Task);
        // None picked to carry out: the one that plans does.
        assert_eq!(hands("openai", &google, &none), Hands::Task);
        // A CLI Lumo runs takes its part too; Claude Code for a chat of another provider doesn't.
        assert_eq!(hands("openai", &none, &codex), Hands::CarryOut);
        assert_eq!(hands("codex", &codex, &none), Hands::Task);
        assert_eq!(cli_kit(Hands::Own), "");
        assert_eq!(kits("computer", cli_kit(Hands::CarryOut)), "computer,carryout");
        assert_eq!(kits(cli_kit(Hands::Task), "mail"), "computertask,mail");
        assert_eq!(kits("", ""), "");
        assert_eq!(before("", "q"), "q");
        assert_eq!(before(TASK_NOTE, "q"), format!("{}\n\nq", TASK_NOTE.trim()));
        assert_eq!(hands("openai", &cc, &none), Hands::Own);
        assert!(["anthropic", "google", "openai", "openrouter", "ollama", "codex", "copilot-cli", "cursor-cli"].iter().all(|p| by_lumo(p)));
        assert!(!by_lumo("claude-code") && !by_lumo("antigravity-cli") && !by_lumo(""));
    }

    #[test]
    fn a_quick_look_is_one_request_to_an_api_or_local_model() {
        assert!(["anthropic", "google", "openai", "openrouter", "ollama"].iter().all(|p| looks_quickly(&pick(p))));
        assert!(!["codex", "copilot-cli", "cursor-cli", "claude-code", ""].iter().any(|p| looks_quickly(&pick(p))));
        assert!(CARRY_OUT_NOTE.contains("check_screen") && PLANS_NOTE.contains("check_screen"));
    }

    #[test]
    fn each_part_has_only_the_tools_its_part_needs() {
        let all = || -> Vec<(String, String, Value)> {
            ["screenshot", "left_click", "act", "zoom", "update_plan", "mail_send", "set_timer"].iter().map(|n| (n.to_string(), String::new(), json!({}))).collect()
        };
        let names = |t: &[(String, String, Value)]| t.iter().map(|t| t.0.clone()).collect::<Vec<_>>();
        let mut t = all();
        shape_tools("c#carries-out", Hands::Own, &mut t);
        assert_eq!(names(&t), ["screenshot", "left_click", "act", "zoom", "update_plan"]);
        let mut t = all();
        shape_tools("c#plans", Hands::CarryOut, &mut t);
        assert_eq!(names(&t), ["screenshot", "zoom", "update_plan", "carry_out", "check_screen"]);
        let mut t = all();
        shape_tools("c", Hands::CarryOut, &mut t);
        assert_eq!(names(&t), ["screenshot", "zoom", "update_plan", "mail_send", "set_timer", "carry_out", "check_screen"]);
        let mut t = all();
        shape_tools("c", Hands::Task, &mut t);
        assert_eq!(names(&t), ["update_plan", "mail_send", "set_timer", "computer_task"]);
        let mut t = all();
        shape_tools("c", Hands::Own, &mut t);
        assert_eq!(names(&t), names(&all()));
        assert_eq!(note("c#plans", Hands::CarryOut), PLANS_NOTE);
        assert_eq!(note("c", Hands::Task), TASK_NOTE);
        assert_eq!(note("c", Hands::Own), "");
    }

    #[test]
    fn the_plan_goes_on_with_its_goal_and_numbered_steps() {
        let q = carry_out_query(&json!({ "goal": "Rename the file", "steps": ["Open Explorer", " ", "Rename it to notes.txt"] })).unwrap();
        assert_eq!(q, "The goal: Rename the file\n\nThe plan:\n1. Open Explorer\n2. Rename it to notes.txt\n\nCarry it out now.");
        assert!(carry_out_query(&json!({ "goal": "x", "steps": [] })).unwrap_err().ends_with("Nothing was done."));
    }
}
