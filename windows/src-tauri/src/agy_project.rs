// A project led by Antigravity CLI (orchestra.rs): one agy session the user
// writes to over ACP, as in the chat. Google's terms don't let Lumo send agy
// messages on its own (antigravity_cli.rs), so its coordinator answers only
// the user, and there are no threads Lumo runs: agy plans with its planning
// model and hands each plan to its execution model itself. Lumo reads what it
// did from the transcript agy keeps of the session (never writing to it) and
// shows each plan it handed over as a thread to follow.
//
// The transcript: %USERPROFILE%\.gemini\antigravity-cli\brain\<session>\
// .system_generated\logs\transcript_full.jsonl, a line per step
// (`step_index`, `source`, `type` USER_INPUT / PLANNER_RESPONSE / GENERIC /
// SYSTEM_MESSAGE, `model`, `content`, `tool_calls` [{name, args}]). The
// planner ends its plan with `exit_plan_mode` {plan}; the executor keeps its
// steps with `update_steps` {steps: [{title, status}]} and hands the work back
// with `enter_plan_mode`.

use std::path::PathBuf;

use serde_json::Value;

/// The most of a transcript read: a session's whole work, and no more.
const MAX_READ: u64 = 16 * 1024 * 1024;
/// The most characters of what a plan's thread said kept per message.
const MAX_SAID: usize = 8_000;

/// One step of agy's transcript, as far as a project needs it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Step {
    pub kind: String,
    pub model: String,
    pub content: String,
    pub tools: Vec<(String, Value)>,
}

/// How a plan's work ended.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum End {
    /// The executor is still on it.
    #[default]
    Running,
    /// It answered: the plan is carried out.
    Finished,
    /// It gave the work back to the planner (`enter_plan_mode`).
    HandedBack,
}

/// A plan the planner handed to the executor, and what the executor did with it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    /// The plan, as the planner wrote it.
    pub plan: String,
    /// The model that carried it out ("" until it starts).
    pub model: String,
    /// Its steps (`update_steps`): (title, "pending" | "in_progress" | "completed").
    pub steps: Vec<(String, String)>,
    /// What it wrote, message by message.
    pub said: Vec<String>,
    /// The files it wrote ("edit") or read ("read"), in order, each once.
    pub files: Vec<(String, String)>,
    /// What it does now: (kind, detail) as the island's activities say it.
    pub activity: Option<(String, String)>,
    pub end: End,
}

/// Where agy keeps session `session`'s transcript. None for an id that is not a plain one.
pub fn transcript_path(session: &str) -> Option<PathBuf> {
    let plain = !session.is_empty() && session.len() <= 128 && session.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if !plain {
        return None;
    }
    Some(
        crate::platform::home_dir()
            .join(".gemini")
            .join("antigravity-cli")
            .join("brain")
            .join(session)
            .join(".system_generated")
            .join("logs")
            .join("transcript_full.jsonl"),
    )
}

/// The transcript's length and when it last changed: it is read again only when they do.
pub fn stamp(session: &str) -> Option<(u64, std::time::SystemTime)> {
    let meta = std::fs::metadata(transcript_path(session)?).ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

/// Session `session`'s steps; none when agy has not written them (yet).
pub fn read(session: &str) -> Vec<Step> {
    let Some(path) = transcript_path(session) else { return Vec::new() };
    let Ok(meta) = std::fs::metadata(&path) else { return Vec::new() };
    if meta.len() > MAX_READ {
        return Vec::new();
    }
    std::fs::read_to_string(&path).map(|text| parse(&text)).unwrap_or_default()
}

/// The steps of a transcript's lines; a line being written (not whole yet) is left out.
pub fn parse(text: &str) -> Vec<Step> {
    text.lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .map(|v| Step {
            kind: v["type"].as_str().unwrap_or("").to_string(),
            model: v["model"].as_str().unwrap_or("").to_string(),
            content: v["content"].as_str().unwrap_or("").to_string(),
            tools: v["tool_calls"]
                .as_array()
                .map(|calls| calls.iter().map(|c| (c["name"].as_str().unwrap_or("").to_string(), args_of(&c["args"]))).collect())
                .unwrap_or_default(),
        })
        .collect()
}

/// A call's arguments: transcript.jsonl keeps each as JSON text, transcript_full.jsonl as it is.
fn args_of(args: &Value) -> Value {
    let Some(map) = args.as_object() else { return Value::Null };
    let out = map
        .iter()
        .map(|(k, v)| {
            let v = match v.as_str().map(serde_json::from_str::<Value>) {
                Some(Ok(parsed)) => parsed,
                _ => v.clone(),
            };
            (k.clone(), v)
        })
        .collect();
    Value::Object(out)
}

/// The plans of a session, in order: from each `exit_plan_mode` to the
/// executor's `enter_plan_mode` or the user's next message. A plan still
/// running at the end of the steps stays `Running`: the caller knows whether
/// the turn is over.
pub fn plans(steps: &[Step]) -> Vec<Plan> {
    let mut plans: Vec<Plan> = Vec::new();
    let mut open = false;
    for step in steps {
        match step.kind.as_str() {
            "USER_INPUT" => {
                if open {
                    if let Some(p) = plans.last_mut() {
                        p.end = End::Finished;
                        p.activity = None;
                    }
                }
                open = false;
            }
            "PLANNER_RESPONSE" if open => {
                let Some(p) = plans.last_mut() else { continue };
                if p.model.is_empty() {
                    p.model = step.model.clone();
                }
                let said = step.content.trim();
                if !said.is_empty() {
                    p.said.push(clip(said));
                }
                for (name, args) in &step.tools {
                    match name.as_str() {
                        "update_steps" => p.steps = steps_of(args),
                        "enter_plan_mode" => {
                            p.end = End::HandedBack;
                            p.activity = None;
                            open = false;
                        }
                        _ => {
                            if let Some((kind, file)) = touch_of(name, args) {
                                p.activity = Some((kind.to_string(), file_name(&file)));
                                if !p.files.iter().any(|(k, f)| k == kind && *f == file) {
                                    p.files.push((kind.to_string(), file));
                                }
                            } else {
                                p.activity = Some(activity_of(name));
                            }
                        }
                    }
                }
                // Words with no call: its answer, the plan carried out.
                if open && step.tools.is_empty() && !said.is_empty() {
                    p.activity = None;
                }
            }
            "PLANNER_RESPONSE" => {
                for (name, args) in &step.tools {
                    if name == "exit_plan_mode" {
                        let plan = args["plan"].as_str().unwrap_or("").trim().to_string();
                        plans.push(Plan { plan, activity: Some(("thinking".into(), String::new())), ..Plan::default() });
                        open = true;
                    }
                }
            }
            _ => {}
        }
    }
    plans
}

/// `update_steps`' steps as a plan's: agy's "done" is Lumo's "completed".
fn steps_of(args: &Value) -> Vec<(String, String)> {
    args["steps"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|s| {
                    let title = s["title"].as_str().or_else(|| s["step"].as_str())?.trim();
                    let status = match s["status"].as_str().unwrap_or("") {
                        "done" | "completed" => "completed",
                        "in_progress" => "in_progress",
                        _ => "pending",
                    };
                    (!title.is_empty()).then(|| (title.to_string(), status.to_string()))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// A call that reads or writes a file: ("read" | "edit", its path).
fn touch_of(name: &str, args: &Value) -> Option<(&'static str, String)> {
    let path = ["Path", "path", "TargetFile", "AbsolutePath", "file_path"].iter().find_map(|k| args[*k].as_str())?.trim();
    if path.is_empty() {
        return None;
    }
    let kind = match name {
        "read_file" | "view_file" | "view_file_outline" => "read",
        "write_file" | "write_to_file" | "edit_file" | "replace_file_content" | "multi_replace_file_content" | "create_file" => "edit",
        _ => return None,
    };
    Some((kind, path.to_string()))
}

/// What another call is, as the island's activities say it.
fn activity_of(name: &str) -> (String, String) {
    let kind = match name {
        "run_command" | "send_command_input" => "command",
        "grep_search" | "find_by_name" | "codebase_search" | "list_dir" => "search",
        "read_url_content" | "search_web" | "browser" => "web",
        _ => "thinking",
    };
    (kind.to_string(), String::new())
}

fn file_name(path: &str) -> String {
    path.rsplit(['\\', '/']).next().unwrap_or(path).to_string()
}

fn clip(text: &str) -> String {
    if text.chars().count() <= MAX_SAID {
        return text.to_string();
    }
    let mut out: String = text.chars().take(MAX_SAID).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn line(v: Value) -> String {
        v.to_string()
    }

    /// The shape of a real session's transcript_full.jsonl (an Orchestrator
    /// asked to write three poems): planner, plan handed over, executor.
    fn session() -> String {
        [
            line(json!({"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","content":"<USER_REQUEST>\nwrite three poems\n</USER_REQUEST>"})),
            line(json!({"step_index":1,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","model":"gemini-4-neon-medium","tool_calls":[{"name":"ask_question","args":{"questions":[{"question":"Where?","options":["Desktop","Documents"]}]}}]})),
            line(json!({"step_index":2,"source":"MODEL","type":"GENERIC","status":"DONE","content":"A1: Desktop"})),
            line(json!({"step_index":3,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","model":"gemini-4-neon-medium","tool_calls":[{"name":"exit_plan_mode","args":{"plan":"Write three poems on the Desktop.\n\n1. poem_1.txt"}}]})),
            line(json!({"step_index":4,"source":"MODEL","type":"GENERIC","status":"DONE","content":"Plan mode is off."})),
            line(json!({"step_index":5,"source":"SYSTEM","type":"SYSTEM_MESSAGE","status":"DONE","content":"Plan mode is off: this turn runs on the execution model."})),
            line(json!({"step_index":6,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","model":"gemini-4-hydrogen-medium","tool_calls":[
                {"name":"update_steps","args":{"steps":[{"status":"in_progress","title":"Write the files"},{"status":"pending","title":"Check them"}]}},
                {"name":"write_file","args":{"Content":"Dawn","Path":"C:\\Users\\me\\Desktop\\poem_1.txt"}},
                {"name":"write_file","args":{"Content":"Leaves","Path":"C:\\Users\\me\\Desktop\\poem_2.txt"}}]})),
            line(json!({"step_index":7,"source":"MODEL","type":"GENERIC","status":"DONE","content":"Created file."})),
            line(json!({"step_index":8,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","model":"gemini-4-hydrogen-medium","tool_calls":[
                {"name":"update_steps","args":{"steps":[{"status":"done","title":"Write the files"},{"status":"in_progress","title":"Check them"}]}},
                {"name":"read_file","args":{"Path":"C:\\Users\\me\\Desktop\\poem_1.txt"}}]})),
        ]
        .join("\n")
    }

    #[test]
    fn a_plan_handed_over_is_followed_step_by_step() {
        let plans = plans(&parse(&session()));
        assert_eq!(plans.len(), 1);
        let p = &plans[0];
        assert_eq!(p.plan, "Write three poems on the Desktop.\n\n1. poem_1.txt");
        assert_eq!(p.model, "gemini-4-hydrogen-medium", "the executor's model, not the planner's");
        assert_eq!(p.steps, vec![("Write the files".to_string(), "completed".to_string()), ("Check them".to_string(), "in_progress".to_string())]);
        assert_eq!(
            p.files,
            vec![
                ("edit".to_string(), "C:\\Users\\me\\Desktop\\poem_1.txt".to_string()),
                ("edit".to_string(), "C:\\Users\\me\\Desktop\\poem_2.txt".to_string()),
                ("read".to_string(), "C:\\Users\\me\\Desktop\\poem_1.txt".to_string()),
            ]
        );
        assert_eq!(p.activity, Some(("read".to_string(), "poem_1.txt".to_string())));
        assert_eq!(p.end, End::Running, "the steps end in the middle of its work");
        assert!(p.said.is_empty());
    }

    #[test]
    fn its_answer_ends_the_activity_and_the_next_message_the_plan() {
        let mut text = session();
        text.push('\n');
        text.push_str(&line(json!({"type":"PLANNER_RESPONSE","model":"gemini-4-hydrogen-medium","content":"Done: three poems on the Desktop."})));
        let p = plans(&parse(&text)).remove(0);
        assert_eq!(p.said, vec!["Done: three poems on the Desktop.".to_string()]);
        assert_eq!(p.activity, None);
        assert_eq!(p.end, End::Running, "the turn may still go on");
        text.push('\n');
        text.push_str(&line(json!({"type":"USER_INPUT","content":"<USER_REQUEST>\nthanks\n</USER_REQUEST>"})));
        text.push('\n');
        text.push_str(&line(json!({"type":"PLANNER_RESPONSE","model":"gemini-4-neon-medium","content":"You're welcome."})));
        let all = plans(&parse(&text));
        assert_eq!(all.len(), 1, "the planner's answer is no plan");
        assert_eq!(all[0].end, End::Finished);
        assert_eq!(all[0].said.len(), 1, "what the planner says next is not the plan's");
    }

    #[test]
    fn handed_back_then_planned_again_is_a_second_plan() {
        let mut text = session();
        for v in [
            json!({"type":"PLANNER_RESPONSE","model":"gemini-4-hydrogen-medium","content":"The folder is not there.","tool_calls":[{"name":"enter_plan_mode","args":{}}]}),
            json!({"type":"PLANNER_RESPONSE","model":"gemini-4-neon-medium","tool_calls":[{"name":"exit_plan_mode","args":{"plan":"Use Documents instead."}}]}),
            json!({"type":"PLANNER_RESPONSE","model":"gemini-4-hydrogen-medium","tool_calls":[{"name":"run_command","args":{"CommandLine":"dir"}}]}),
        ] {
            text.push('\n');
            text.push_str(&line(v));
        }
        let all = plans(&parse(&text));
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].end, End::HandedBack);
        assert_eq!(all[0].said, vec!["The folder is not there.".to_string()]);
        assert_eq!(all[0].activity, None);
        assert_eq!(all[1].plan, "Use Documents instead.");
        assert_eq!(all[1].activity, Some(("command".to_string(), String::new())));
        assert_eq!(all[1].end, End::Running);
    }

    #[test]
    fn the_lighter_transcript_keeps_arguments_as_json_text() {
        let text = line(json!({"type":"PLANNER_RESPONSE","model":"m","tool_calls":[{"name":"exit_plan_mode","args":{"plan":"\"Do it.\""}}]}))
            + "\n"
            + &line(json!({"type":"PLANNER_RESPONSE","model":"x","tool_calls":[{"name":"update_steps","args":{"steps":"[{\"status\":\"done\",\"title\":\"One\"}]"}}]}));
        let p = plans(&parse(&text)).remove(0);
        assert_eq!(p.plan, "Do it.");
        assert_eq!(p.steps, vec![("One".to_string(), "completed".to_string())]);
    }

    #[test]
    fn no_plan_without_exit_plan_mode_and_a_half_written_line_is_skipped() {
        let text = line(json!({"type":"USER_INPUT","content":"hi"})) + "\n" + &line(json!({"type":"PLANNER_RESPONSE","model":"m","content":"Hello!"})) + "\n{\"type\":\"PLAN";
        assert_eq!(parse(&text).len(), 2);
        assert!(plans(&parse(&text)).is_empty());
    }

    #[test]
    fn only_a_plain_session_id_names_a_folder() {
        assert!(transcript_path("a730e4a8-3486-47ae-aa15-294f538899bb").is_some_and(|p| p.ends_with("a730e4a8-3486-47ae-aa15-294f538899bb/.system_generated/logs/transcript_full.jsonl")
            || p.ends_with("a730e4a8-3486-47ae-aa15-294f538899bb\\.system_generated\\logs\\transcript_full.jsonl")));
        assert!(transcript_path("../x").is_none());
        assert!(transcript_path("").is_none());
        assert!(transcript_path("a/b").is_none());
    }
}
