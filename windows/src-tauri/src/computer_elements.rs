// The elements of the window an agent works in, read with Windows' UI
// Automation (as freefall reads an app's accessibility tree): its buttons,
// fields, menu items, tabs and links, numbered, with their names and where
// they are in the screenshot's pixels. The list comes with each screenshot
// (computer.rs), and the agent acts on an element by its number: `press`
// presses it and `set_text` fills it through Windows itself, without
// typing key by key, so it is faster and surer than a pixel. The mouse
// glides there first all the same, so the light and the arrow go together.
//
// One thread asks UI Automation (as computer.rs `automation_thread`): it
// keeps the elements of the last list, so an action finds its element again
// at once, and checks first that it is still the one listed (`stale`). An
// app that hangs is given up on quickly (the transaction timeout), and a
// list that takes too long to read is left out of the answer.

use std::time::Duration;

/// Elements listed at most: past them the list costs the model more than it saves.
pub const MAX_ITEMS: usize = 150;
/// A name or a value shown at most this long.
const MAX_TEXT: usize = 60;
/// How long a screenshot's answer waits for the list.
pub const READ_BUDGET: Duration = Duration::from_millis(900);
/// How long an action on an element waits for Windows.
pub const ACT_BUDGET: Duration = Duration::from_millis(2_500);

/// One element of the list.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    /// What it is, in a word ("button", "edit", "menu item").
    pub role: &'static str,
    pub name: String,
    /// A field's text, a check box's state…
    pub value: String,
    /// Where it is on the screen, in physical pixels: left, top, right, bottom.
    pub rect: (i32, i32, i32, i32),
    pub enabled: bool,
}

impl Item {
    pub fn center(&self) -> (i32, i32) {
        ((self.rect.0 + self.rect.2) / 2, (self.rect.1 + self.rect.3) / 2)
    }
}

/// The word for UI Automation's control type `id` (UIA_*ControlTypeId), for
/// the kinds an agent acts on; None for the rest (text, panes, groups…).
pub fn role_of(id: i32) -> Option<&'static str> {
    Some(match id {
        50000 => "button",
        50002 => "check box",
        50003 => "combo box",
        50004 => "edit",
        50005 => "link",
        50007 => "list item",
        50009 => "menu",
        50010 => "menu bar",
        50011 => "menu item",
        50013 => "radio button",
        50015 => "slider",
        50016 => "spinner",
        50019 => "tab",
        50024 => "tree item",
        50029 => "data item",
        50030 => "document",
        50031 => "split button",
        _ => return None,
    })
}

/// The control types `role_of` names, to ask UI Automation for only those.
pub const ROLE_IDS: [i32; 17] = [50000, 50002, 50003, 50004, 50005, 50007, 50009, 50010, 50011, 50013, 50015, 50016, 50019, 50024, 50029, 50030, 50031];

/// `text` on one line, cut at MAX_TEXT characters.
fn one_line(text: &str) -> String {
    let flat: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= MAX_TEXT {
        return flat;
    }
    let cut: String = flat.chars().take(MAX_TEXT - 1).collect();
    format!("{cut}…")
}

/// The elements worth listing, in order: named (or a field, which may be
/// empty), at a point of the screenshot (`in_shot`), each once. A menu,
/// a document or a menu bar without a name says nothing an agent can act on.
pub fn worth_listing(items: Vec<Item>, in_shot: impl Fn((i32, i32)) -> bool) -> Vec<Item> {
    let mut out: Vec<Item> = Vec::new();
    for item in items {
        let named = !item.name.trim().is_empty();
        let field = matches!(item.role, "edit" | "combo box");
        if !(named || field) || !in_shot(item.center()) {
            continue;
        }
        if item.rect.2 <= item.rect.0 || item.rect.3 <= item.rect.1 {
            continue;
        }
        if out.iter().any(|o| o.role == item.role && o.name == item.name && o.rect == item.rect) {
            continue;
        }
        out.push(item);
        if out.len() == MAX_ITEMS {
            break;
        }
    }
    out
}

/// The list as the agent reads it, after the screenshot's own words: the
/// window's title, then one line per element, `#12 button "Save" [640, 320]`,
/// its point in the screenshot's pixels (`to_shot`). Empty for no element.
pub fn list_text(title: &str, items: &[Item], to_shot: impl Fn((i32, i32)) -> (i64, i64)) -> String {
    if items.is_empty() {
        return String::new();
    }
    let mut out = format!(
        "\n\nElements of the window \"{}\" (press them with press, fill a field with set_text, by number; a click by point only for what isn't here):",
        one_line(title)
    );
    for (i, item) in items.iter().enumerate() {
        let (x, y) = to_shot(item.center());
        out.push_str(&format!("\n#{} {}", i + 1, item.role));
        if !item.name.trim().is_empty() {
            out.push_str(&format!(" \"{}\"", one_line(&item.name)));
        }
        if !item.value.trim().is_empty() {
            out.push_str(&format!(" = \"{}\"", one_line(&item.value)));
        }
        if !item.enabled {
            out.push_str(" (disabled)");
        }
        out.push_str(&format!(" [{x}, {y}]"));
    }
    out
}

/// An element read again at the moment of acting is still the one listed:
/// the same kind, the same name, and about where it was.
pub fn same(listed: &Item, now: &Item) -> bool {
    let (a, b) = (listed.center(), now.center());
    listed.role == now.role && listed.name == now.name && (a.0 - b.0).abs() <= 24 && (a.1 - b.1).abs() <= 24
}

/// What the agent reads when its element is gone or changed.
pub const STALE: &str = "That element changed since the list: take a screenshot for a new list, then try again.";
/// What it reads for a number the list doesn't have.
pub fn unknown(id: u32, count: usize) -> String {
    if count == 0 {
        "There is no list of elements: take a screenshot, then press or fill one by its number, or click by point.".into()
    } else {
        format!("The list has no #{id}: it goes from #1 to #{count}. Take a screenshot for a new list.")
    }
}

/// The element of `items` meant by its number `id` and its name `name`, as
/// the agent wrote them: the number when its element has that name (or no
/// name was written), else the only element with that name. A small model
/// can pick a number off by a few, as #28 "Quattro" for "Uno": the name says
/// what it meant.
pub fn pick(items: &[Item], id: u32, name: &str) -> Result<u32, String> {
    let wanted = one_line(name).to_lowercase();
    let is = |item: &Item| one_line(&item.name).to_lowercase() == wanted;
    if wanted.is_empty() || items.is_empty() {
        return Ok(id);
    }
    if (id as usize).checked_sub(1).and_then(|i| items.get(i)).is_some_and(is) {
        return Ok(id);
    }
    let named: Vec<u32> = items.iter().enumerate().filter(|(_, item)| is(item)).map(|(i, _)| i as u32 + 1).collect();
    match named.as_slice() {
        [one] => Ok(*one),
        [] => Err(format!("The list has no element called \"{}\". Take a screenshot for a new list.", one_line(name))),
        more => Err(format!(
            "More than one element is called \"{}\": {}. Write the number of the one you mean.",
            one_line(name),
            more.iter().map(|n| format!("#{n}")).collect::<Vec<_>>().join(", ")
        )),
    }
}

/// `pick` in the last list.
pub fn which(id: u32, name: &str) -> Result<u32, String> {
    pick(&imp::all_listed(), id, name)
}

/// An element of the last list, for the island's card: what it is, its
/// name, and its point on the screen.
pub fn listed(id: u32) -> Option<Item> {
    imp::listed(id)
}

/// A window's title and its elements.
pub type List = (String, Vec<Item>);

/// A list being read (`begin_read`), while the screenshot is taken.
pub struct Pending(Option<std::sync::mpsc::Receiver<Option<List>>>);

impl Pending {
    /// The list with the window's title, or None when it takes longer than
    /// `budget` or the window lists nothing.
    pub fn wait(self, budget: Duration) -> Option<List> {
        self.0?.recv_timeout(budget).ok().flatten()
    }
}

/// Starts reading the list of the window the agent works in, on the screen
/// part `rect` (physical pixels): the one in front, else the topmost there;
/// never Lumo's own.
pub fn begin_read(rect: (i32, i32, i32, i32)) -> Pending {
    Pending(imp::begin_read(rect))
}

/// Presses element `id` of the last list: what it did, or why it couldn't.
pub fn press(id: u32) -> Result<String, String> {
    imp::press(id)
}

/// Puts `text` in element `id` of the last list, in place of what it holds.
pub fn set_text(id: u32, text: &str) -> Result<String, String> {
    imp::set_text(id, text)
}

/// The words for an element in an answer: `#12 button "Save"`.
pub fn named(id: u32, item: &Item) -> String {
    if item.name.trim().is_empty() {
        format!("#{id} {}", item.role)
    } else {
        format!("#{id} {} \"{}\"", item.role, one_line(&item.name))
    }
}

#[cfg(windows)]
mod imp {
    use super::{Item, ACT_BUDGET, ROLE_IDS};
    use std::sync::mpsc::{channel, Sender};
    use std::sync::{Mutex, OnceLock};
    use std::time::Duration;
    use ::windows::core::{Interface, BSTR};
    use ::windows::Win32::Foundation::{HWND, LPARAM, RECT};
    use ::windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
    use ::windows::Win32::System::Variant::VARIANT;
    use ::windows::Win32::UI::Accessibility::{
        CUIAutomation, CUIAutomation8, ExpandCollapseState_Collapsed, IUIAutomation, IUIAutomation2, IUIAutomationCondition,
        IUIAutomationElement, IUIAutomationExpandCollapsePattern, IUIAutomationInvokePattern, IUIAutomationLegacyIAccessiblePattern,
        IUIAutomationSelectionItemPattern, IUIAutomationTogglePattern, IUIAutomationValuePattern, TreeScope_Descendants,
        UIA_BoundingRectanglePropertyId, UIA_ControlTypePropertyId, UIA_ExpandCollapsePatternId, UIA_InvokePatternId,
        UIA_IsEnabledPropertyId, UIA_IsOffscreenPropertyId, UIA_LegacyIAccessiblePatternId, UIA_NamePropertyId,
        UIA_SelectionItemPatternId, UIA_TogglePatternId, UIA_ValuePatternId, UIA_ValueValuePropertyId, UIA_CONTROLTYPE_ID,
    };
    use ::windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetForegroundWindow, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
        IsWindowVisible,
    };

    enum Ask {
        Read((i32, i32, i32, i32), Sender<Option<super::List>>),
        Press(u32, Sender<Result<String, String>>),
        SetText(u32, String, Sender<Result<String, String>>),
    }

    /// The items of the last list, for the card (the thread keeps their elements).
    static LISTED: Mutex<Vec<Item>> = Mutex::new(Vec::new());

    fn thread() -> &'static Mutex<Sender<Ask>> {
        static TX: OnceLock<Mutex<Sender<Ask>>> = OnceLock::new();
        TX.get_or_init(|| Mutex::new(spawn()))
    }

    fn ask<T>(make: impl FnOnce(Sender<T>) -> Ask, budget: Duration) -> Option<T> {
        let (tx, rx) = channel();
        thread().lock().unwrap_or_else(|e| e.into_inner()).send(make(tx)).ok()?;
        rx.recv_timeout(budget).ok()
    }

    pub fn listed(id: u32) -> Option<Item> {
        LISTED.lock().unwrap_or_else(|e| e.into_inner()).get((id as usize).checked_sub(1)?).cloned()
    }

    pub fn all_listed() -> Vec<Item> {
        LISTED.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn begin_read(rect: (i32, i32, i32, i32)) -> Option<std::sync::mpsc::Receiver<Option<super::List>>> {
        let (tx, rx) = channel();
        thread().lock().unwrap_or_else(|e| e.into_inner()).send(Ask::Read(rect, tx)).ok()?;
        Some(rx)
    }

    pub fn press(id: u32) -> Result<String, String> {
        ask(|tx| Ask::Press(id, tx), ACT_BUDGET).unwrap_or_else(|| Ok(pressed_slow(id)))
    }

    pub fn set_text(id: u32, text: &str) -> Result<String, String> {
        let text = text.to_string();
        ask(|tx| Ask::SetText(id, text, tx), ACT_BUDGET).unwrap_or_else(|| Err("Windows didn't answer in time: take a screenshot to see whether the text is there.".into()))
    }

    /// An app still busy with a press: it may well have opened a window that waits.
    fn pressed_slow(id: u32) -> String {
        format!("Pressed #{id}; the app is still busy with it, perhaps a window it opened. Take a screenshot to see.")
    }

    struct State {
        automation: Option<IUIAutomation>,
        elements: Vec<IUIAutomationElement>,
    }

    fn spawn() -> Sender<Ask> {
        let (tx, rx) = channel::<Ask>();
        std::thread::spawn(move || {
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let automation: Option<IUIAutomation> = unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) }
                .or_else(|_| unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) })
                .ok();
            // An app that hangs never holds an agent for long.
            if let Some(a2) = automation.as_ref().and_then(|a| a.cast::<IUIAutomation2>().ok()) {
                unsafe {
                    let _ = a2.SetConnectionTimeout(1_500);
                    let _ = a2.SetTransactionTimeout(2_000);
                }
            }
            let mut state = State { automation, elements: Vec::new() };
            while let Ok(asked) = rx.recv() {
                match asked {
                    Ask::Read(rect, reply) => {
                        let _ = reply.send(state.read(rect));
                    }
                    Ask::Press(id, reply) => {
                        let _ = reply.send(state.press(id));
                    }
                    Ask::SetText(id, text, reply) => {
                        let _ = reply.send(state.set_text(id, &text));
                    }
                }
            }
        });
        tx
    }

    fn is_lumo(hwnd: HWND) -> bool {
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        pid == std::process::id()
    }

    fn title(hwnd: HWND) -> String {
        let mut buf = [0u16; 512];
        let n = unsafe { GetWindowTextW(hwnd, &mut buf) }.max(0) as usize;
        String::from_utf16_lossy(&buf[..n.min(buf.len())])
    }

    fn class(hwnd: HWND) -> String {
        let mut buf = [0u16; 256];
        let n = unsafe { GetClassNameW(hwnd, &mut buf) }.max(0) as usize;
        String::from_utf16_lossy(&buf[..n.min(buf.len())])
    }

    /// A window an agent may work in on the screen part `rect`: shown, not
    /// minimised nor cloaked, not Lumo's, not the taskbar or the desktop, over `rect`.
    fn usable(hwnd: HWND, rect: (i32, i32, i32, i32)) -> bool {
        use ::windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
        if hwnd.is_invalid() || is_lumo(hwnd) || !unsafe { IsWindowVisible(hwnd) }.as_bool() || unsafe { IsIconic(hwnd) }.as_bool() {
            return false;
        }
        let mut cloaked = 0u32;
        let ok = unsafe { DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut _, std::mem::size_of::<u32>() as u32) };
        if ok.is_ok() && cloaked != 0 {
            return false;
        }
        if matches!(class(hwnd).as_str(), "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "Progman" | "WorkerW") || title(hwnd).trim().is_empty() {
            return false;
        }
        let mut r = RECT::default();
        if unsafe { GetWindowRect(hwnd, &mut r) }.is_err() {
            return false;
        }
        r.left < rect.2 && r.right > rect.0 && r.top < rect.3 && r.bottom > rect.1
    }

    /// The window in front if usable, else the topmost usable one (EnumWindows goes from the top).
    fn target(rect: (i32, i32, i32, i32)) -> Option<HWND> {
        let front = unsafe { GetForegroundWindow() };
        if usable(front, rect) {
            return Some(front);
        }
        struct Seek {
            rect: (i32, i32, i32, i32),
            found: Option<HWND>,
        }
        unsafe extern "system" fn each(hwnd: HWND, lparam: LPARAM) -> ::windows::core::BOOL {
            let seek = unsafe { &mut *(lparam.0 as *mut Seek) };
            if usable(hwnd, seek.rect) {
                seek.found = Some(hwnd);
                return false.into();
            }
            true.into()
        }
        let mut seek = Seek { rect, found: None };
        let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut seek as *mut Seek as isize)) };
        seek.found
    }

    fn type_is(automation: &IUIAutomation, kind: i32) -> Option<IUIAutomationCondition> {
        unsafe { automation.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(kind)) }.ok()
    }

    fn rect_of(r: RECT) -> (i32, i32, i32, i32) {
        (r.left, r.top, r.right, r.bottom)
    }

    fn item_now(el: &IUIAutomationElement) -> Option<Item> {
        unsafe {
            let kind: UIA_CONTROLTYPE_ID = el.CurrentControlType().ok()?;
            Some(Item {
                role: super::role_of(kind.0)?,
                name: el.CurrentName().map(|b| b.to_string()).unwrap_or_default(),
                value: String::new(),
                rect: rect_of(el.CurrentBoundingRectangle().ok()?),
                enabled: el.CurrentIsEnabled().map(|b| b.as_bool()).unwrap_or(true),
            })
        }
    }

    impl State {
        fn read(&mut self, rect: (i32, i32, i32, i32)) -> Option<super::List> {
            let automation = self.automation.as_ref()?;
            let hwnd = target(rect)?;
            let root = unsafe { automation.ElementFromHandle(hwnd) }.ok()?;
            let kinds: Vec<Option<IUIAutomationCondition>> = ROLE_IDS.iter().map(|k| type_is(automation, *k)).filter(Option::is_some).collect();
            let any = unsafe { automation.CreateOrConditionFromNativeArray(&kinds) }.ok()?;
            let shown = unsafe { automation.CreatePropertyCondition(UIA_IsOffscreenPropertyId, &VARIANT::from(false)) }.ok()?;
            let wanted = unsafe { automation.CreateAndCondition(&any, &shown) }.ok()?;
            let cache = unsafe { automation.CreateCacheRequest() }.ok()?;
            unsafe {
                let _ = cache.AddProperty(UIA_NamePropertyId);
                let _ = cache.AddProperty(UIA_ControlTypePropertyId);
                let _ = cache.AddProperty(UIA_BoundingRectanglePropertyId);
                let _ = cache.AddProperty(UIA_IsEnabledPropertyId);
                let _ = cache.AddProperty(UIA_ValueValuePropertyId);
            }
            let found = unsafe { root.FindAllBuildCache(TreeScope_Descendants, &wanted, &cache) }.ok()?;
            let count = unsafe { found.Length() }.unwrap_or(0).min(2_000);
            let mut pairs: Vec<(Item, IUIAutomationElement)> = Vec::new();
            for i in 0..count {
                let Ok(el) = (unsafe { found.GetElement(i) }) else { continue };
                let Some(role) = unsafe { el.CachedControlType() }.ok().and_then(|k| super::role_of(k.0)) else { continue };
                let Ok(r) = (unsafe { el.CachedBoundingRectangle() }) else { continue };
                let value = unsafe { el.GetCachedPropertyValue(UIA_ValueValuePropertyId) }
                    .ok()
                    .and_then(|v| BSTR::try_from(&v).ok())
                    .map(|b| b.to_string())
                    .unwrap_or_default();
                let item = Item {
                    role,
                    name: unsafe { el.CachedName() }.map(|b| b.to_string()).unwrap_or_default(),
                    value,
                    rect: rect_of(r),
                    enabled: unsafe { el.CachedIsEnabled() }.map(|b| b.as_bool()).unwrap_or(true),
                };
                pairs.push((item, el));
            }
            let inside = |p: (i32, i32)| p.0 >= rect.0 && p.0 < rect.2 && p.1 >= rect.1 && p.1 < rect.3;
            let kept = super::worth_listing(pairs.iter().map(|(i, _)| i.clone()).collect(), inside);
            // The elements of the kept items, in the same order.
            let mut elements = Vec::with_capacity(kept.len());
            let mut from = 0;
            for item in &kept {
                if let Some(at) = pairs[from..].iter().position(|(i, _)| i == item) {
                    elements.push(pairs[from + at].1.clone());
                    from += at + 1;
                }
            }
            if elements.len() != kept.len() {
                return None;
            }
            self.elements = elements;
            *LISTED.lock().unwrap_or_else(|e| e.into_inner()) = kept.clone();
            (!kept.is_empty()).then(|| (title(hwnd), kept))
        }

        /// Element `id`, checked to be still the one listed.
        fn element(&self, id: u32) -> Result<(IUIAutomationElement, Item), String> {
            let listed = LISTED.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let index = (id as usize).checked_sub(1).filter(|i| *i < self.elements.len()).ok_or_else(|| super::unknown(id, listed.len()))?;
            let el = self.elements[index].clone();
            let item = listed.get(index).cloned().ok_or_else(|| super::unknown(id, listed.len()))?;
            match item_now(&el) {
                Some(now) if super::same(&item, &now) => {
                    if !now.enabled {
                        return Err(format!("{} is disabled: it can't be used now.", super::named(id, &item)));
                    }
                    Ok((el, item))
                }
                _ => Err(super::STALE.into()),
            }
        }

        fn press(&mut self, id: u32) -> Result<String, String> {
            let (el, item) = self.element(id)?;
            let done = |how: &str| Ok(format!("{how} {}.", super::named(id, &item)));
            unsafe {
                if let Ok(p) = el.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) {
                    return match p.Invoke() {
                        Ok(()) => done("Pressed"),
                        // The transaction's time ran out: the app is busy with it (a window it opened waits).
                        Err(_) => Ok(super::named(id, &item) + " was pressed; the app is still busy with it. Take a screenshot to see."),
                    };
                }
                if let Ok(p) = el.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId) {
                    if p.Toggle().is_ok() {
                        return done("Switched");
                    }
                }
                if let Ok(p) = el.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId) {
                    if p.Select().is_ok() {
                        return done("Selected");
                    }
                }
                if let Ok(p) = el.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId) {
                    let collapsed = p.CurrentExpandCollapseState().map(|s| s == ExpandCollapseState_Collapsed).unwrap_or(true);
                    let r = if collapsed { p.Expand() } else { p.Collapse() };
                    if r.is_ok() {
                        return done(if collapsed { "Opened" } else { "Closed" });
                    }
                }
                if let Ok(p) = el.GetCurrentPatternAs::<IUIAutomationLegacyIAccessiblePattern>(UIA_LegacyIAccessiblePatternId) {
                    if p.DoDefaultAction().is_ok() {
                        return done("Pressed");
                    }
                }
            }
            Err(format!("{} can't be pressed without the mouse: click it at its point in the list instead.", super::named(id, &item)))
        }

        fn set_text(&mut self, id: u32, text: &str) -> Result<String, String> {
            let (el, item) = self.element(id)?;
            unsafe {
                if let Ok(p) = el.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) {
                    if p.CurrentIsReadOnly().map(|b| b.as_bool()).unwrap_or(false) {
                        return Err(format!("{} is read-only.", super::named(id, &item)));
                    }
                    return match p.SetValue(&BSTR::from(text)) {
                        Ok(()) => Ok(format!("Put {} characters in {}.", text.chars().count(), super::named(id, &item))),
                        Err(e) => Err(format!("Windows couldn't fill {}: {}. Click it and type instead.", super::named(id, &item), e.message())),
                    };
                }
            }
            Err(format!("{} takes no text this way: click it and type instead.", super::named(id, &item)))
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::Item;

    pub fn listed(_id: u32) -> Option<Item> {
        None
    }

    pub fn all_listed() -> Vec<Item> {
        Vec::new()
    }

    pub fn begin_read(_rect: (i32, i32, i32, i32)) -> Option<std::sync::mpsc::Receiver<Option<super::List>>> {
        None
    }

    pub fn press(id: u32) -> Result<String, String> {
        Err(super::unknown(id, 0))
    }

    pub fn set_text(id: u32, _text: &str) -> Result<String, String> {
        Err(super::unknown(id, 0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(role: &'static str, name: &str, rect: (i32, i32, i32, i32)) -> Item {
        Item { role, name: name.into(), value: String::new(), rect, enabled: true }
    }

    #[test]
    fn the_kinds_an_agent_acts_on_have_a_word_and_the_rest_none() {
        assert_eq!(role_of(50000), Some("button"));
        assert_eq!(role_of(50004), Some("edit"));
        assert_eq!(role_of(50011), Some("menu item"));
        assert_eq!(role_of(50020), None, "text");
        assert_eq!(role_of(50033), None, "pane");
        assert!(ROLE_IDS.iter().all(|id| role_of(*id).is_some()));
    }

    #[test]
    fn only_named_elements_or_fields_on_the_screenshot_are_listed_once() {
        let inside = |p: (i32, i32)| p.0 >= 0 && p.0 < 1000 && p.1 >= 0 && p.1 < 800;
        let items = vec![
            item("button", "Save", (10, 10, 90, 40)),
            item("button", "", (100, 10, 140, 40)),
            item("edit", "", (10, 60, 300, 90)),
            item("button", "Save", (10, 10, 90, 40)),
            item("button", "Off screen", (1200, 10, 1300, 40)),
            item("button", "Empty", (50, 50, 50, 50)),
        ];
        let kept = worth_listing(items, inside);
        assert_eq!(kept.iter().map(|i| (i.role, i.name.as_str())).collect::<Vec<_>>(), [("button", "Save"), ("edit", "")]);
        let many = (0..400).map(|i| item("button", &format!("b{i}"), (0, 0, 10, 10))).collect();
        assert_eq!(worth_listing(many, inside).len(), MAX_ITEMS);
    }

    #[test]
    fn the_list_says_each_element_with_its_number_and_its_point_in_the_screenshot() {
        let mut field = item("edit", "File name", (100, 200, 300, 220));
        field.value = "appunti.txt".into();
        let mut off = item("button", "Print", (0, 0, 20, 20));
        off.enabled = false;
        let text = list_text("appunti - Notepad", &[item("menu item", "Save as…", (10, 10, 110, 30)), field, off], |(x, y)| (x as i64 / 2, y as i64 / 2));
        assert!(text.starts_with("\n\nElements of the window \"appunti - Notepad\""), "{text}");
        assert!(text.contains("\n#1 menu item \"Save as…\" [30, 10]"), "{text}");
        assert!(text.contains("\n#2 edit \"File name\" = \"appunti.txt\" [100, 105]"), "{text}");
        assert!(text.contains("\n#3 button \"Print\" (disabled) [5, 5]"), "{text}");
        assert_eq!(list_text("x", &[], |_| (0, 0)), "");
        let long = list_text(&"t".repeat(200), &[item("button", &"n".repeat(200), (0, 0, 2, 2))], |_| (0, 0));
        assert!(long.lines().all(|l| l.chars().count() < 200), "names cut");
    }

    #[test]
    fn an_element_is_the_same_only_with_its_kind_its_name_and_about_its_place() {
        let a = item("button", "Save", (10, 10, 90, 40));
        assert!(same(&a, &item("button", "Save", (14, 12, 94, 42))));
        assert!(!same(&a, &item("button", "Save", (300, 10, 380, 40))), "moved");
        assert!(!same(&a, &item("button", "Cancel", (10, 10, 90, 40))));
        assert!(!same(&a, &item("menu item", "Save", (10, 10, 90, 40))));
        assert_eq!(named(3, &a), "#3 button \"Save\"");
        assert!(unknown(9, 4).contains("#1 to #4") && unknown(1, 0).contains("take a screenshot"));
    }

    #[test]
    fn the_name_says_which_element_was_meant() {
        let keys: Vec<Item> = ["Uno", "Due", "Tre", "Quattro", "Cinque"].iter().map(|n| item("button", n, (0, 0, 10, 10))).collect();
        assert_eq!(pick(&keys, 2, "Due"), Ok(2), "number and name agree");
        assert_eq!(pick(&keys, 4, "Uno"), Ok(1), "the number was off: the name wins");
        assert_eq!(pick(&keys, 4, " quattro "), Ok(4), "case and spaces don't count");
        assert_eq!(pick(&keys, 9, "Tre"), Ok(3), "a number past the list, a name in it");
        assert_eq!(pick(&keys, 3, ""), Ok(3), "no name: the number");
        assert!(pick(&keys, 3, "Sei").unwrap_err().contains("no element called \"Sei\""));
        let twice = vec![item("button", "OK", (0, 0, 10, 10)), item("button", "OK", (20, 0, 30, 10)), item("edit", "Nome", (0, 20, 10, 30))];
        assert!(pick(&twice, 3, "OK").unwrap_err().contains("#1, #2"));
        assert_eq!(pick(&[], 7, "Uno"), Ok(7), "no list: the number, and press says why");
    }
}
