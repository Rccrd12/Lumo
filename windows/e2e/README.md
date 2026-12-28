# End-to-end tests

The real Lumo, driven the way a person uses it, on every pull request that
touches `windows/` (`.github/workflows/windows-e2e.yml`, on `windows-latest`).

- **The app**: built with `--features e2e` and `src-tauri/tauri.e2e.conf.json`,
  the release's code plus the WebView2 DevTools port (9222) the WebDriver
  attaches to. That build is never shipped.
- **The page**: `msedgedriver` of the machine's WebView2 version attaches to the
  island and Settings windows (`lib/driver.mjs`, a WebDriver client on `fetch`,
  no dependencies).
- **The mouse**: a real one (`lib/input.mjs`, `SetCursorPos` and `mouse_event`).
  Lumo follows the OS cursor from Rust, so a page click alone never opens the
  island or drags a grip.
- **The agent**: a fake Claude Code that runs the real `lumo-hook.exe` with hook
  JSON on stdin and reads what it answers (`lib/hook.mjs`).
- **The profile**: each file starts Lumo in its own folder under
  `e2e-out/profiles` (`USERPROFILE`, `APPDATA`, `LOCALAPPDATA`), so a run never
  touches anyone's settings.

## Flows

| File | What it checks |
| --- | --- |
| `chat-text.test.mjs` | A sent question's multiplications (`8*10^-9`) keep their stars, with no italics; a long question folds, Show more opens it downwards from where it is read (the log is not carried to its end), Show less stays in sight in the middle of it and folds it back in view |
| `formula-ink.test.mjs` | No box cuts a formula's ink (subscripts, fractions, the last letter's lean): the chat's formulas, the steps card's step, the step before and the list, the calculator's top line; each box photographed as shown and with nothing cut, the two compared (`lib/ink.mjs`, `lib/png.mjs`) |
| `permission.test.mjs` | Allow and Deny reach Claude Code (closed island and full card), the 600 ms click guard, a small and a 400 KB Write (its whole numbers, and Allow), a 200 KB command (its beginning and its end, and Allow), two such commands in a row (the second card grows too, its Allow inside the island), arguments Lumo can't read (said on the card, no Allow, Deny reaches the agent), a long plan, a question, two requests in line |
| `never-block.test.mjs` | The relay answers at once when Lumo is closed, events nobody waits on, Lumo quitting while a card waits |
| `permission.test.mjs` (computer use) | A click on a computer action's card leaves the keyboard where it was, so what the agent opened stays open |
| `island-size.test.mjs` | The chat's size across a restart, and resizing the chat leaves the home's size alone |
| `mantissa-picker.test.mjs` | Mantissa connected and off: the chat's model picker shows Start Mantissa under its models (the folder doesn't exist, so nothing starts) |
| `photos-ahead.test.mjs` | Against a Mantissa of the test's own (a small server on Lumo's port): a photo pasted in the chat is told to it before it is sent, with the bytes the question carries later; its × takes it back, sending it doesn't |
| `pickers.test.mjs` | Choose… in the Listening form: Windows' folder picker belongs to the island, so it shows over it, and a click in it keeps the form open |
| `screen-capture.test.mjs` | A screen capture over the island (a small program of the test's own named `Greenshot.exe`, `lib/capture.mjs`): its overlay stays above the island even when the island climbed above it a moment before, the island neither hears nor opens under the capture's mouse, opens again once the capture ends, and keeps opening under the mouse while an image the tool pinned to the screen is in front; set to close on a click outside it, a click in a capture leaves the island open and one with no capture closes it; an overlay that never takes the front (as the Windows 11 Snipping Tool's can) keeps the island under it and closed, with Open on hover; with one overlay per display (as the Snipping Tool shows after Print Screen on a PC with two), the island goes under all of them, not only the one in front |
| `settings-island.test.mjs` | Settings inside the island: the relay installed from there after Windows' own Yes (Cancel writes nothing), the Settings window staying shut, no write without its preview, Settings the island folded on its own back from the tray icon's Open, Escape in them leaving a pinned island open, and the separate Settings window made only when first opened, showing its page |
| `other-devices.test.mjs` | Settings → Other devices on: the page answers on its port, and only itself (no other page of the app); a wrong number stays out, the one Settings shows gets in; the agent's request reaches the open page, Allow tapped there reaches Claude Code, a second tap finds nothing; an answer asked from there reaches it a piece at a time while it is written, not whole at its end; a photo sent from there lands in Lumo's folder and leaves it when it is taken off; Disconnect closes the page and lets the device in no more |
| `drag-under-island.test.mjs` | Under the island (a small program of the test's own, `lib/drag-source.mjs`): a file picked up there by a real OLE drag opens the drop zone at its own 640 × 176 (with sizes kept for other views, and a stale one under its own name) and arrives; a maximised window dragged by its title bar comes out of full screen and stays where it is let go; text selected by dragging is selected; a window carried across the island with Open on hover on does not open it, nor let go on it, and the next hover does. The island stays closed for all but the file |
| `browser.test.mjs` | The agents' browser through the real `lumo-hook --mcp --tools=browser` (`lib/mcp.mjs`), on pages of the test's own server: refused while Settings → Security → Let agents browse the web is off; once on, a tab opens with no window on screen, is read as text with `[k]` refs, typed into and clicked by ref (the page's script runs and calls the server), scrolled, and photographed (the page's colour in the middle of the picture); a second chat's tab works at the same time and neither chat reaches the other's; Watch gets the island its live picture of the tab (a JPEG, the address, the last click named as on the page with its box) while no window comes on screen, and the same on a real site when the machine has the web; a closed tab is gone |
| `webview-runtime.test.mjs` | The registry naming a WebView2 version that isn't on the disk, as in Windows Sandbox (written in the machine's registry and put back, so on the CI machine only): Lumo finds the runtime on the disk and starts |

A new flow is a `flow(group, name, app, async () => { … })` in a
`*.test.mjs` file; `step()` lines are printed in the run's log. A known bug can
be marked `{ todo: "…" }`: it runs and is reported without failing the run.

## Reading a run

The run's page shows a table of every flow (`summary.mjs`). On a failure the
`e2e` artifact holds a screenshot of the island and of the desktop
(`e2e-out/shots`), `results.jsonl` and each profile's `lumo.log`.

## Running them on your PC

They start and stop Lumo and move your mouse, so close your own Lumo first:

```powershell
cd windows
cargo build --release -p lumo-hook
npx tauri build --debug --no-bundle --features e2e --config src-tauri/tauri.e2e.conf.json
$env:MSEDGEDRIVER = "C:\path\to\msedgedriver.exe"   # the version of your WebView2
$env:LUMO_E2E_LOCAL = "1"
node --test --test-concurrency=1 --test-reporter=spec "e2e/*.test.mjs"
```
