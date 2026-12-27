//! Lumo's tools to see and use the desktop, as an MCP server lists them. One
//! file for both sides: lumo-hook's MCP server offers them to the CLIs
//! (mcp.rs, `--tools=computer`), and the app reads this very file (`#[path]`,
//! tools.rs) to offer them to its API providers and local models, so the
//! names, words and inputs never drift apart. Only serde_json here.

use serde_json::{json, Value};

/// What the model is told when the computer tools are on.
pub const COMPUTER_INSTRUCTIONS: &str = "Lumo's tools to see and use the user's Windows desktop. Before any of them, give \
the user your plan with update_plan (one step is enough): Lumo refuses them until it has one. Keep the plan \
updated: mark each step completed as soon as it is done and the next one in_progress, in the same message as \
your next action, never in a message of its own, so the work never stops for it. Take a screenshot first, \
then click, type and press keys at coordinates in that screenshot's pixels. After each action Lumo answers \
with a screenshot of the screen once it has stopped changing: take a new one only when something was still \
loading. When only part of the screen changed, that screenshot shows the region alone and says where it is; when \
nothing changed, none comes. With a screenshot Lumo often lists the elements of the window in front, numbered: press one with press \
or fill a field with set_text, by its number and its name, rather than clicking its point: it is faster and \
surer. Numbers and text go in with type or set_text, never key by key on an on-screen keypad. When the screenshot tells you the next few actions, send them together in one act call: each starts \
as soon as you have written it, which is much faster than one call each. Keep the plan short: only the steps \
the job needs, a step being a goal, never a click or a key. Prefer other tools (commands, files) when they can do the job. The user can \
pause you at any time, with Esc or from their phone: an action not done yet is then never done, your next call waits until they resume, and may \
bring you their message, which you answer in update_plan's explanation. While paused, wait by calling \
screenshot, never by making an action again.";

/// One tool: its name, what it does, and the JSON schema of its input.
pub fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": {
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        },
    })
}

fn coordinate(what: &str) -> Value {
    json!({
        "type": "array",
        "items": { "type": "integer", "minimum": 0 },
        "minItems": 2,
        "maxItems": 2,
        "description": format!("[x, y] {what}, in the pixels of the last screenshot: one array of two numbers, e.g. [562, 790], not x and y apart."),
    })
}

/// An element of the list that comes with a screenshot, by its number.
fn element() -> Value {
    json!({ "type": "integer", "minimum": 1, "description": "The element's number in the list, #12 being 12." })
}

fn element_name() -> Value {
    json!({
        "type": "string",
        "description": "The element's name as the list writes it, \"Save\" for #12 button \"Save\": Lumo goes by the name when the number doesn't match it."
    })
}

fn modifiers() -> Value {
    json!({ "type": "string", "description": "Keys to hold during the action, e.g. \"shift\" or \"ctrl+shift\"." })
}

/// The computer tools, as `tools/list` gives them.
pub fn computer_tools() -> Vec<Value> {
    let click = |name: &str, what: &str| {
        tool(
            name,
            &format!("{what} at a point of the screen, given as coordinate: [x, y] (without a coordinate: where the mouse already is)."),
            json!({ "coordinate": coordinate("where to click"), "text": modifiers() }),
            &[],
        )
    };
    vec![
        tool(
            "screenshot",
            "Takes a screenshot of the screen Claude is working on. Lumo's own island is left out of it. \
Coordinates for every other tool are in this screenshot's pixels.",
            json!({ "display": { "type": "integer", "minimum": 1, "description": "Which screen, from 1, when there are several. Keeps the one in use when left out." } }),
            &[],
        ),
        tool(
            "zoom",
            "A closer, sharper look at a region of the screen, to read small text. Coordinates stay those of the full screenshot.",
            json!({
                "region": {
                    "type": "array",
                    "items": { "type": "integer", "minimum": 0 },
                    "minItems": 4,
                    "maxItems": 4,
                    "description": "[x0, y0, x1, y1]: top left and bottom right, in the pixels of the last screenshot.",
                },
            }),
            &["region"],
        ),
        click("left_click", "Left click"),
        click("right_click", "Right click"),
        click("middle_click", "Middle click"),
        click("double_click", "Double click"),
        click("triple_click", "Triple click (selects a line or a paragraph)"),
        tool(
            "mouse_move",
            "Moves the mouse without clicking, e.g. to show a tooltip or open a menu on hover.",
            json!({ "coordinate": coordinate("where to move the mouse") }),
            &["coordinate"],
        ),
        tool(
            "left_click_drag",
            "Presses the left button at one point, drags to another and lets go.",
            json!({ "start_coordinate": coordinate("where the drag starts"), "coordinate": coordinate("where it ends") }),
            &["start_coordinate", "coordinate"],
        ),
        tool(
            "scroll",
            "Turns the mouse wheel at a point (or where the mouse is).",
            json!({
                "coordinate": coordinate("where to scroll"),
                "scroll_direction": { "type": "string", "enum": ["up", "down", "left", "right"] },
                "scroll_amount": { "type": "integer", "minimum": 1, "maximum": 30, "description": "Wheel clicks, 3 is about a few lines." },
                "text": modifiers(),
            }),
            &["scroll_direction"],
        ),
        tool(
            "type",
            "Types text where the keyboard is (click the field first). A line break presses Enter.",
            json!({ "text": { "type": "string", "maxLength": 5000 } }),
            &["text"],
        ),
        tool(
            "key",
            "Presses a key or a combination: \"Return\", \"Tab\", \"Escape\", \"ctrl+s\", \"alt+tab\", \"Page_Down\", \"super\".",
            json!({
                "text": { "type": "string" },
                "repeat": { "type": "integer", "minimum": 1, "maximum": 100, "description": "How many times, 1 by default." },
            }),
            &["text"],
        ),
        tool(
            "wait",
            "Waits, e.g. for a page or an app to load. Lumo answers with a screenshot of the screen after it.",
            json!({ "duration": { "type": "number", "minimum": 0, "maximum": 60, "description": "Seconds." } }),
            &["duration"],
        ),
        tool("cursor_position", "Where the mouse is, in the pixels of the last screenshot.", json!({}), &[]),
        tool(
            "press",
            "Presses an element of the window by its number in the list that came with the last screenshot: a \
button, a menu item, a tab, a link, a check box. Lumo presses it through Windows itself, sure of the \
element, and answers with a screenshot. Use it rather than a click for anything the list has.",
            json!({ "element": element(), "name": element_name() }),
            &["element", "name"],
        ),
        tool(
            "set_text",
            "Puts text in a field of the window by its number in the list that came with the last screenshot, in \
place of what it holds, without typing key by key; an empty text clears it. It doesn't press \
Return: press it with key after, if the field needs it.",
            json!({ "element": element(), "name": element_name(), "text": { "type": "string", "maxLength": 5000 } }),
            &["element", "name", "text"],
        ),
        tool(
            "act",
            "Does several actions in a row in one call: the clicks, keys and text you would otherwise send one \
by one, e.g. click a field, select all, type, press Return. Lumo starts each one as soon as you have written it, \
waits after each for the screen to stop changing, stops at the first one that fails, and answers with one \
screenshot at the end. Use it whenever the screenshot you have tells you the next few actions; use the single \
tools only when you must see the screen between two actions.",
            json!({
                "actions": {
                    "type": "array",
                    "minItems": 1,
                    "maxItems": ACT_MAX,
                    "description": "The actions, in order, each with the fields of its own tool.",
                    "items": {
                        "type": "object",
                        "properties": {
                            "action": { "type": "string", "enum": ACT_ACTIONS },
                            "element": element(),
                            "name": element_name(),
                            "coordinate": coordinate("where to click, move or scroll, or where a drag ends"),
                            "start_coordinate": coordinate("where a drag starts"),
                            "text": { "type": "string", "maxLength": 5000, "description": "type and set_text: the text. key: the key or combination. A click or a scroll: keys to hold." },
                            "repeat": { "type": "integer", "minimum": 1, "maximum": 100 },
                            "scroll_direction": { "type": "string", "enum": ["up", "down", "left", "right"] },
                            "scroll_amount": { "type": "integer", "minimum": 1, "maximum": 30 },
                            "duration": { "type": "number", "minimum": 0, "maximum": 10, "description": "wait: seconds." },
                        },
                        "required": ["action"],
                        "additionalProperties": false,
                    },
                },
            }),
            &["actions"],
        ),
    ]
}

/// The actions `act` may do in a row: those of the single tools that change
/// the screen, and a wait (computer.rs reads them the same way).
pub const ACT_ACTIONS: &[&str] = &[
    "left_click", "right_click", "middle_click", "double_click", "triple_click", "mouse_move", "left_click_drag", "scroll", "type", "key",
    "press", "set_text", "wait",
];

/// At most this many actions in one `act`.
pub const ACT_MAX: usize = 12;

/// Every tool's name, as `computer_tools()` lists them.
pub const COMPUTER_NAMES: &[&str] = &[
    "screenshot", "zoom", "left_click", "right_click", "middle_click", "double_click", "triple_click", "mouse_move",
    "left_click_drag", "scroll", "type", "key", "wait", "cursor_position", "press", "set_text", "act",
];

// ── Handing the work on the screen to the models picked in Settings ─────────

/// The plan, handed to the model picked to carry it out (Settings →
/// Security → Carries out): it does every step and says what it did.
pub const CARRY_OUT: &str = "carry_out";

/// The whole job on the screen, handed to the model picked to plan it
/// (Settings → Security → Plans), which has it carried out and checks it.
pub const COMPUTER_TASK: &str = "computer_task";

/// A short question about the screen as it is now, answered by the fast
/// model picked to carry out work on it (Settings → Security → Carries out).
pub const CHECK_SCREEN: &str = "check_screen";

/// The hand-off tools' names.
pub const HANDOFF_NAMES: &[&str] = &[CARRY_OUT, COMPUTER_TASK, CHECK_SCREEN];

/// `check_screen`: the question.
pub fn check_screen_tool() -> Value {
    tool(
        CHECK_SCREEN,
        "Asks the fast model the user picked to carry out work on the screen a short question about the screen as \
it is now, such as whether a window opened or a field is filled, and gives back its answer in a line: much faster \
than a screenshot of your own. Take a screenshot when you need to see the screen yourself.",
        json!({ "question": { "type": "string", "minLength": 1, "maxLength": 500, "description": "The question, answered at a glance from the screen." } }),
        &["question"],
    )
}

/// `carry_out`: the plan's steps and what the job is for.
pub fn carry_out_tool() -> Value {
    tool(
        CARRY_OUT,
        "Hands your plan to the model the user picked to carry out work on the screen: it does every step in a row, \
without stopping, and answers with what it did and what the screen shows at the end. Give the steps as goals, in \
order, with anything it must know: names, text to type, where things are. Then check the result yourself with a \
screenshot.",
        json!({
            "goal": { "type": "string", "description": "What the whole job is for, in one sentence." },
            "steps": {
                "type": "array",
                "minItems": 1,
                "maxItems": 30,
                "items": { "type": "string", "minLength": 1 },
                "description": "The plan's steps, in order, each a goal.",
            },
        }),
        &["goal", "steps"],
    )
}

/// `computer_task`: the job, in the user's words and with what it needs.
pub fn computer_task_tool() -> Value {
    tool(
        COMPUTER_TASK,
        "Hands a job on the user's screen to the models the user picked for it: one plans it, one carries it out, \
and you get back what was done. Use it for anything that needs an app or a website on the screen. Say the whole \
job and everything it needs, as the models see only this.",
        json!({ "task": { "type": "string", "minLength": 1, "description": "The job, with every detail it needs." } }),
        &["task"],
    )
}
