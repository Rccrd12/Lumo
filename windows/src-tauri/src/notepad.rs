// Text typed into Windows 11's Notepad, for the computer use (computer.rs) and
// Gemini Live (typing.rs).
//
// Both type with SendInput and Unicode characters, 24 at a time. Windows keeps
// one such character per thread, the last one read from the queue, and the new
// Notepad's text field asks for it late: what was still in the queue comes out
// as the last character ("PROVA lllllll ........"), now and then even with one
// key every 15 ms. The other apps ask in time.
//
// So in that field the text goes in as one piece, with the message a rich text
// field has for it: at the caret, in place of the selection, one Ctrl+Z to undo
// it. Then it is read back, since "typed" must mean that it is there.

/// The new Notepad's text field. The old Notepad's is an "Edit", which takes
/// the keys as they are.
const FIELD: &str = "RichEditD2DPT";

/// The text with one kind of line break, `brk`, and no NUL, which would end it.
fn with_breaks(text: &str, brk: &str) -> String {
    text.replace('\0', "").replace("\r\n", "\n").replace('\r', "\n").replace('\n', brk)
}

/// Whether the text before the caret (`caret`, in UTF-16 units, a line break
/// being one) is the text that was put there.
fn is_there(document: &str, caret: usize, text: &str) -> bool {
    let document: Vec<u16> = with_breaks(document, "\n").encode_utf16().collect();
    let text: Vec<u16> = with_breaks(text, "\n").encode_utf16().collect();
    document.get(..caret).is_some_and(|before| before.ends_with(&text))
}

pub use imp::insert;

mod imp {
    use super::*;

    use std::time::Duration;

    use ::windows::Win32::Foundation::{GetLastError, ERROR_ACCESS_DENIED, HWND, LPARAM, WPARAM};
    use ::windows::Win32::UI::Controls::{EM_GETSEL, EM_REPLACESEL, EM_SCROLLCARET};
    use ::windows::Win32::UI::WindowsAndMessaging::{
        GetGUIThreadInfo, GetWindowThreadProcessId, SendMessageTimeoutW, GUITHREADINFO, SMTO_ABORTIFHUNG, WM_GETTEXT,
        WM_GETTEXTLENGTH, WM_NULL,
    };

    /// A busy computer's Notepad may take a while; one that hangs is left at once.
    const WAIT_MS: u32 = 10_000;

    /// The keys and clicks sent just before that Notepad may still have to take.
    const PENDING: usize = 10;

    fn ask(field: HWND, message: u32, w: usize, l: isize) -> Option<usize> {
        let mut answer = 0usize;
        let sent = unsafe {
            SendMessageTimeoutW(field, message, WPARAM(w), LPARAM(l), SMTO_ABORTIFHUNG, WAIT_MS, Some(&mut answer))
        };
        (sent.0 != 0).then_some(answer)
    }

    /// The new Notepad's text field, when it has the keyboard in `front`.
    fn field(front: HWND) -> Option<HWND> {
        let thread = unsafe { GetWindowThreadProcessId(front, None) };
        let mut info = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        unsafe { GetGUIThreadInfo(thread, &mut info) }.ok()?;
        let focus = info.hwndFocus;
        (!focus.is_invalid() && crate::selection::class_name(focus) == FIELD).then_some(focus)
    }

    /// Lets Notepad take the keys and clicks already sent (an Enter, a click in
    /// the text): a message goes past them, and the text would land before
    /// them. Each empty message it answers, it has taken one more. Whether it answers.
    fn caught_up(field: HWND) -> bool {
        (0..PENDING).all(|_| {
            let answered = ask(field, WM_NULL, 0, 0).is_some();
            std::thread::sleep(Duration::from_millis(5));
            answered
        })
    }

    /// The whole document and where the caret is.
    fn read(field: HWND) -> Option<(String, usize)> {
        let (mut start, mut end) = (0u32, 0u32);
        ask(field, EM_GETSEL, &mut start as *mut u32 as usize, &mut end as *mut u32 as isize)?;
        let mut buf = vec![0u16; ask(field, WM_GETTEXTLENGTH, 0, 0)? + 1];
        let len = ask(field, WM_GETTEXT, buf.len(), buf.as_mut_ptr() as isize)?.min(buf.len());
        Some((String::from_utf16_lossy(&buf[..len]), end as usize))
    }

    /// Puts `text` at the caret of the new Notepad, when the keyboard is in its
    /// text field in the window `front`: the characters put, a line break being
    /// one. None anywhere else, and nothing is done: the text is typed. Blocking.
    pub fn insert(front: HWND, text: &str) -> Option<Result<usize, String>> {
        let field = field(front)?;
        if !caught_up(field) {
            return Some(Err("Notepad isn't answering: nothing was typed. Try again in a moment.".into()));
        }
        let units: Vec<u16> = with_breaks(text, "\r\n").encode_utf16().chain(std::iter::once(0)).collect();
        if ask(field, EM_REPLACESEL, 1, units.as_ptr() as isize).is_none() {
            // Notepad run as administrator takes neither this nor the keys.
            return Some(Err(if unsafe { GetLastError() } == ERROR_ACCESS_DENIED {
                "Notepad refused the text: it runs as administrator. Nothing was typed.".into()
            } else {
                "Notepad didn't answer in time: the text may still come. Take a screenshot before typing it again.".into()
            }));
        }
        ask(field, EM_SCROLLCARET, 0, 0);
        Some(match read(field) {
            Some((document, caret)) if is_there(&document, caret, text) => Ok(with_breaks(text, "\n").chars().count()),
            _ => Err("Notepad doesn't show the text as it was sent. Take a screenshot before typing it again.".into()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_breaks_are_one_kind() {
        assert_eq!(with_breaks("a\r\nb\rc\nd", "\r\n"), "a\r\nb\r\nc\r\nd");
        assert_eq!(with_breaks("a\r\n\r\nb\0c", "\n"), "a\n\nbc");
    }

    #[test]
    fn the_text_is_there_only_as_it_was_sent() {
        let document = "PROVA 2: OK\r\nPROVA 3: è giusta 😀.\r\nFine";
        let text = "PROVA 3: è giusta 😀.\n";
        let caret = "PROVA 2: OK\nPROVA 3: è giusta 😀.\n".encode_utf16().count();
        assert!(is_there(document, caret, text));
        assert!(!is_there(document, caret - 1, text), "the caret is elsewhere");
        assert!(!is_there("PROVA 2: OK\r\nPROVA lllllllllllllll\r\nFine", caret, text), "the last character, over and over");
        assert!(!is_there("", caret, text));
    }
}
