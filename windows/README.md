<div align="center">

<img src="src-tauri/icons/128x128.png" width="96" alt="Lumo icon">

# Lumo for Windows

**Lumo doesn't get a notch on a PC — so it lives at the top of your screen instead.**

Approve Claude Code permissions, watch your session work, drop a file, chat with Claude, keep an eye on your services — without leaving what you're doing.

![Windows 10/11](https://img.shields.io/badge/Windows-10%2F11-0078D4?logo=windows)
![Tauri 2](https://img.shields.io/badge/Tauri-2-FFC131?logo=tauri&logoColor=black)
![Rust](https://img.shields.io/badge/Rust-backend-000?logo=rust)
![Code: MIT](https://img.shields.io/badge/code-MIT-green)

</div>

<img src="screenshots/home.png" width="760" alt="Lumo's home: a permission waiting with N and Y, two sessions at work, a timer, the music, the next meeting and the newest email as tiles, the services and the field to the chat">

> [!IMPORTANT]
> **Antigravity CLI is headless again (since 0.25.0).** Since December 1, 2026 Google's terms let apps like Lumo run the official, unmodified Antigravity CLI with your Google account, headless or over ACP. So Lumo runs agy as it did before 0.24.0, with one change kept: agy names the chat in its first answer. The ACP way of 0.24.0 stays in the code behind one switch. [Details](#chat-with-your-google-account-antigravity-cli)

---

## Install

Download **[Lumo-Windows.msi](https://github.com/Rccrd12/Lumo/releases/download/windows-latest/Lumo-Windows.msi)**
(Windows Installer) or **[Lumo-Windows-setup.exe](https://github.com/Rccrd12/Lumo/releases/download/windows-latest/Lumo-Windows-setup.exe)**,
always the newest version, and run it. The .exe installs for the current user only, with no admin prompt; the .msi may ask for admin rights.

**Windows will show a warning the first time — that's expected.** The installer isn't code-signed yet, so SmartScreen doesn't know the publisher:

1. A **"Windows protected your PC"** screen appears, with *Publisher: Unknown publisher*.
2. Click **More info** (*Informations complémentaires* in French). This reveals a **Run anyway** button.
3. Click **Run anyway** (*Exécuter quand même*). The installer starts normally.

This is only because the app isn't signed with a paid certificate yet. Lumo is open source, and Microsoft Defender scans the installer as clean.

Microsoft Defender once flagged the installer by mistake (`Trojan:Win32/Wacatac.H!ml`,
a machine-learning false positive); Microsoft reviewed it and removed the detection.
If Defender still blocks it on your PC, update its definitions (`Update-MpSignature`
in PowerShell) and try again.

You can also [build it yourself](#build-it-yourself).

### Updates

**Settings… → Updates** shows the version you run. **Check for updates** asks
GitHub for the newest `windows-v*` release of
[Rccrd12/Lumo](https://github.com/Rccrd12/Lumo/releases). Lumo also asks once
each time it opens, and when a newer version is out the island says so for a
few seconds and Settings opens on Updates with it; **Check when Lumo opens**
turns that off. When there is a newer one, **Update
now** downloads the installer you installed Lumo with into a temporary folder,
with a progress bar in Settings. A connection that drops on the way is tried
again by itself, up to four times in about 15 seconds; if GitHub still can't be
reached, Settings says so and keeps the button to try once more, and `lumo.log`
has the reason. A `Lumo-Windows-X.Y.Z-setup.exe` runs without
any window (`/S /UPDATE /R`). A `Lumo-Windows-X.Y.Z.msi` runs through `msiexec`
with its own progress bar (`/passive`), after Windows asks for an
administrator's consent, since the .msi installs for every user. Either way
Lumo quits so the installer can replace it, and the installer opens the new
Lumo when it is done, a few seconds later. Nothing is downloaded without that click. Only installers from that
repository's GitHub releases are accepted, and only one that matches, byte for
byte, the SHA-256 GitHub published for it, and whose signature by Lumo's own
key holds, is run. The release and beta workflows sign each installer with
the `LUMO_UPDATE_KEY` secret of the repository's `release` environment and
publish the signature beside it
(`<installer>.sig`, `windows/scripts/sign-update.mjs`), with a second one of
its name and SHA-256 (`<installer>.name.sig`): the name carries the version
and the channel, so an older installer or a beta's, published again under
another name, is refused. The public half of the
key is `UPDATE_PUBLIC_KEY` in `windows/src-tauri/src/updater.rs`. The
installer is saved in Lumo's own folder and held open, so no other program can
change it between the check and the start.
`node windows/scripts/update-key.mjs` makes a new pair; the Lumo builds already
installed accept only the key they carry.

**Beta versions** (off unless you turn it on) also offers the beta: one build
with main and every open pull request the repository's owner opened from one
of its branches merged into it, so
changes can be tried before they are released, with no terminal and no
branch to check out. The **Windows beta** workflow
(`.github/workflows/windows-beta.yml`, steps in `windows/scripts/beta.mjs`)
rebuilds it each time Windows CI ends, on main or on a pull request. It merges the pull requests whose own CI passed one
at a time, leaves out any that fails its checks, is still being checked or
conflicts (Settings says why), runs the tests, and publishes the
`windows-beta` pre-release in place of the one before. A build under way is
never cancelled: a newer one waits for it. Nothing is published
when the tests fail. Its version is the next patch with the build's number
(`0.18.1-312`), so the release that follows is newer and comes as a plain
update. Settings lists the pull requests in the beta, with **Install the
beta**; on a beta, **Back to the release** reinstalls the latest release.
Pull requests from forks never take part, nor drafts: a draft is not in
the list, not even as left out, until it is marked ready for review.

Under it, the **Changelog** lists what changed in every version, the installed
one marked. It is the repository's `CHANGELOG.md`, built into the app, so it is
there offline and always matches the build.

### Your data

Settings are in `%APPDATA%\com.rccrd12.lumo`; the relay, the inbox, the log,
the weekly recap and the chat history in `%LOCALAPPDATA%\com.rccrd12.lumo`;
keys in the system
keychain under `com.rccrd12.lumo`. Updating from 0.4.0 or earlier moves them
there at the first launch, keys and chat history included. Hooks you installed
before keep working; installing them again (Settings → Agents → Reinstall)
points them at the new folder, and once none uses the old one it goes. With
**Open at login** on, Lumo writes its autostart entry again at every launch for
the exe it runs from.

### Setup

Click the Lumo icon in the system tray → **Settings…**

| What | Why | Where the key goes |
|---|---|---|
| **Claude Code hooks** | live sessions and approvals | Settings → Agents → Claude Code → Terminal sessions in the island → **Connect…** — Lumo backs up `~/.claude/settings.json`, merges its hooks and shows you the diff before writing anything |
| **Other agents** | their sessions in the island | Settings → Agents, same backup, diff and confirmation |
| **Plan usage** | Claude, Codex and Antigravity CLI limits in the island's header | Settings → Agents → the Claude Code, Antigravity and Codex cards |
| **Anthropic API key** | chat and questions about files | Settings → Chat → Claude · Windows Credential Manager |
| **Google AI, OpenAI, OpenRouter keys** | chat with other providers | Settings → Chat → Chat providers · Windows Credential Manager |
| **Local models** | chat with Ollama, LM Studio or an OpenAI-compatible server | Settings → Chat → Local models |
| **Email** | new emails on the island, the newest in the live activities | Settings → Pills & integrations → Email: **Outlook on this PC** (the classic Outlook, nothing to type) and/or **IMAP**, one or more accounts, each with address, IMAP server and an app password · Windows Credential Manager |
| **Calendar** | the next events in the live activities and on the closed island | Settings → Island → Calendar: your calendar's secret iCal address · Windows Credential Manager |
| Stripe, n8n, GitHub, Vercel, Resend, Notion, Cal.com | the service pills | Settings → Pills & integrations · Windows Credential Manager, all optional |

If Lumo isn't running, the hook exits immediately: **Claude Code is never blocked.**

The full list of supported agents, what each one installs and how it answers is in [Supported agents](#supported-agents).

## Using it

<img src="screenshots/closed.png" width="326" alt="The closed island: Lumo's eyes, Codex writing main.py and a timer">
<img src="screenshots/approval.png" width="640" alt="A Claude Code permission request, with Deny and Allow as two big buttons and Allow for this session under them">
<img src="screenshots/chat.png" width="640" alt="Chatting with Claude from the island">
<img src="screenshots/drop.png" width="640" alt="The island ready for a file: Drop your files here">

Since 0.18 Lumo is two eyes in the open island's top bar and on the closed
island, and the island's light runs along its edge, in the colour of what is
going on (picked in the wardrobe). Open it and **the home** holds everything
that used to sit in tabs: what waits for you (with `N` and `Y` right on it),
the sessions at work and the chats answering in the background, the plans
under way, the live activities as tiles (the timer with its ring round the
tile's edge, the music, the calendar, the email), the services and the plans'
usage, and the field to the chat. The chat is one field, with **+** for the
rest and past chats in the top bar; **…** at the top right holds Settings,
Sounds, Keep the island open, Wardrobe, Hide in the edge of the screen and
Quit. The look of 0.17, with the ring of light and the tabs, is gone since
0.21.0.

| What you do | What happens |
|---|---|
| Move the mouse to the very top-centre of the screen (to the piece of edge where the island was, as long as the closed island, if you moved it) | Lumo peeks out |
| Click the small island | It opens |
| Click Lumo | It gets annoyed for a moment |
| Rest the pointer on Lumo for two seconds | Hearts |
| Right-click Lumo | The wardrobe: it picks the light along the island's edge (**Full light**, **Soft light**, **Line only**, **Glow only**, the default) and Claude's mouse for computer use |
| Drag a file onto the island | Lumo turns into a box, swallows it, then offers to answer questions about it |
| Click a file in the session ticker | Its diff opens in the island; ↗ opens the file in VS Code, ‹ or `Esc` goes back |
| Drag the island by its top bar (the closed island from anywhere, or `Alt` + drag anywhere) | Picks it up; let go and it docks on the nearest edge of the screen under the mouse: top, bottom, or upright on the left or right side, centred when dropped near the middle of the edge, anywhere else along it up to its end. Dropped near a corner, it docks in that corner, top or bottom, and stays against it closed or open (the gap from the edge in Settings applies to the side too: with none it touches both edges). **Put the island back in the centre** (tray menu or Settings) brings it home to the top |
| **…** → Hide in the edge of the screen | Hides the island into the edge of the screen nearest to it, wherever it is, as **Hide when unused** does: its two ends close toward each other and toward that edge together and meet as they reach it, leaving nothing on the edge. Bring the mouse to that piece of the edge and it opens back out of it to where it was. A request waiting for your answer is folded instead, never hidden |
| **…** → Quit | Quits Lumo altogether, tray icon included (open it again from the Start menu) |
| Drag an edge or a corner of the open island | Resizes it (560–1200 px wide, up to 640 px tall); along the edge it hangs from, both sides move together so it stays in place. A double click on the grip puts the usual size back |
| Take a screen capture: `Win+Shift+S`, `Print Screen`, or ShareX, Greenshot, Lightshot, Snagit, PicPick, Flameshot, Snipaste, FastStone Capture, Screenpresso, PowerToys' Text Extractor | The island stays under the capture, dimmed with the rest of the screen, so it can be captured where it is, on any display (with several, under the capture of each); it neither opens under the capture's mouse nor covers its toolbar. An image such a tool pins to the screen is no capture: the island goes on opening under the mouse while it is in front. Once the capture ends, the island is back on top (Windows) |
| In the open island: `Ctrl +` / `Ctrl −` / `Ctrl 0` | A bigger or smaller island, or the usual size (also **Settings… → Island → Island size**, 80–160 %, 115 % by default). **Icon size** (100–150 %, 125 % by default) sits next to it |
| `Esc` | Closes the island |
| Tray icon | A left click hides the island into the edge nearest to it, or brings it back (Windows). A right click: Open, Weekly recap, Wardrobe…, Settings…, Pause (**Resume** while paused), Quit |
| `Ctrl+Alt+Space` | Opens the chat, from any app |
| `Ctrl+Alt+P` | **Ask about my screen**: takes a screenshot of the screen under the mouse and opens the chat with it waiting in the attachments (its × takes it back). Each press adds one more, a row of its own. Type the question and press Enter; nothing is sent before that (Windows) |
| `Ctrl+Alt+L` | **Talk with Gemini Live**: starts a spoken call with Gemini (see [Talk with Gemini](#talk-with-gemini-gemini-live)) without opening the island when it is closed; pressed again, pauses the call (the microphone goes off) or picks it up again. End is in the call view |
| `Ctrl+Alt+X` | **Ask about the selected text**: opens the chat with the text selected in the app in front, from a PDF, a web page or anything else. Lumo copies it for you and puts your clipboard back as it was; in terminals and code editors it copies with `Ctrl+Insert`, so a running command is never interrupted |
| `Ctrl+Alt+B` | **Ask about the page in the browser**: opens the chat with the page on screen in the front-most Edge or Chrome window, read with your login (its text and address), waiting in the attachments. A tab that shows a file (a PDF opened from the disk or the web) attaches that file instead of the text the viewer shows |
| The folder beside the past chats | **Everything attached** to your next question, with a number on the folder for how many (none, no number), so the chat keeps its whole height. One row each — every file, screenshot, window, tab, folder and selected text on its own, even two of the same screen; what comes from the computer (screenshots, windows, tabs, folders, selected text) sits in a **Computer** folder, with how many it holds on its right, that a click opens — with its picture or its kind's icon, its name, what it is ("Screenshot", "Window · Code", "File · PDF") and a × that takes back that one only; **Remove all** when there are several. A click on a row shows **what goes with your question**: the screenshot or attached picture shown big, the text read from a window or a tab (and how it was read), the selected text, the folder's listing, a file's name and path. **Close** keeps it, **Remove** takes it back, and either brings the attachments back. A click on a picture there fills the whole island with it (Lumo steps aside until a click or `Esc`) |
| **Chat files**, beside the attachments' title | The files of the chat you are in, kept with it (in Past chats too): what you attached once it went, and the files Claude Code (its subagents too), Codex or Antigravity CLI (its subagents too, from their transcripts) read, edited or created while answering, in a folder for each: **Attached**, **Read by the AI**, **Edited by the AI**, **Created by the AI** (a file attached and then read is in both; only the folders with something in them show, with how many on their right). Each row has the folder the file is in, and a × (or **Remove from the chat's context** in its right click) that takes it out of the chat: the AI is told with your next question to leave it alone, and a fresh Claude Code session isn't given it again. Editing a message takes out the files of the messages after it, and what the AI read or wrote for them. A click opens a file in its app (a picture shows in its preview); a program or a script is only shown in File Explorer, never run. A right click: **Open**, **Open file location**, **Copy path**. A file deleted or moved since says No longer found |
| **The files of an answer**, in it and under it | A file or folder an answer names, by its name, its path, in inline code or as a link to its path (every provider is told to write one so), becomes a small blue button with its icon once Lumo finds it among the chat's files, the inbox and the folders beside them; anything else stays text, and a place on another computer is never looked at. Under the answer, a card for each file it made or changed (a picture shows small), up to three; more are one line, **15 files from the AI · 4 created · 11 edited**, that opens into their list with **All**, **Created** and **Edited** and **Open the folder**. A click opens the file on the computer (a folder in File Explorer; a program or a script is only shown there, never run); a right click: **Open**, **Open file location**, **Open with…**, **Copy file** (to paste in a folder or another app), **Copy path**, **Show in the chat's files**. A file gone since says No longer found |
| A chat's name, in **Past chats** | Once the first answer is in, **the chat's own AI names the chat** in a few words, in the language you wrote in (after the second answer when the first question was a word or two, "hi"). Only the chat's provider is asked, which has already read it: with its lightest model (Haiku for Claude and Claude Code, Flash for Gemini and Antigravity CLI, a mini or nano for OpenAI and Codex, the lightest Copilot CLI or Cursor CLI offers), the chat's own for OpenRouter and for a local model (the one already loaded, so nothing leaves the PC). It gets the first two questions and the start of their answers, no files and no tools. A name that doesn't come (no network, no key, no quota, the server off, too slow) changes nothing: the chat keeps the start of its first question, and Lumo asks once more after the next answer. The **pencil** beside the bin renames a chat in its row: `Enter` (or a click away) keeps it, `Esc` cancels, and its AI never renames it again. **Settings → Chat → Chat names** turns it off, or names with the chat's own model. Chats named before keep their names |
| On a question in the chat | **What went with it**, as small icons in a capsule on its bubble's top right corner: one for each kind (a file, a picture with its own small picture, a screenshot, a window, a web page, a folder, selected text), in the attachments' colours, with how many beside it. A click lists them under the bubble; a click on one opens it: a file in its app, a picture or a screenshot big, the selected text, what a window or a page showed. Kept with the chat |
| Under a message in the chat | Its actions, as in Claude's app, under the mouse (always under the last answer): under an answer **Copy**, **Retry** and when it came ("2 min ago"); under a question when you sent it, **Retry**, **Edit** and **Copy**. **Copy** takes the text as written, Markdown included. **Edit** puts the question back in the field, and what went with it back in the attachments (its × takes any of it out): sending it replaces it and drops what followed. Over the field, a line says what comes back with it and what leaves the context — what went with the questions after it, and in a chat opened again what can't come back (a window, a tab or a folder showed what it showed then; a file deleted since). **Retry** sends it again with the same. **Retry** is on the last question and its answer only: the question goes again, unchanged, in place of its answer; when an answer failed, it stays in sight under the question. Chats saved before 0.21.0 have no times |
| Settings: the search field above the list of sections | Shows the matching settings, shortcuts and pills of every section at once ("lingua", "suono", "ctrl+alt"), the best first (a section named so, then a setting named so, then a description that says it), the words found marked; accents, case and singular or plural aside. A word is found where a word starts ("tema" never finds "sistema"), by a setting's English name too and by a few words of its own ("volume" finds Sound, "notifiche" finds Say what's going on); the changelog is never searched. Each section of the list says how many settings it has among those found, and each section found has its page at its right: a click opens it there. `Esc` empties it |
| In the chat: the screen button → **Folder open in File Explorer** | Shares the folder of the File Explorer window you used last; with several folders open (windows or tabs), **Folders open in File Explorer** lists them, to share one or all. Their files and subfolders (names, sizes, dates) go with your next question, and a file of it you name ("read file.pdf") is attached as if picked with the paperclip (Windows) |
| `Ctrl+Alt+A` | Jumps to the waiting permission or question |
| `Ctrl+Alt+T` | Brings the session's window forward ("Open terminal") |
| `Ctrl+Alt+→` / `Ctrl+Alt+←` | Next / previous pill |
| `Ctrl+Alt+S` | Mutes or unmutes Lumo |
| `Ctrl+Alt+G` | Opens the wardrobe |
| `Ctrl+Alt+N` | Opens and closes the island (off until you turn it on) |
| In the open island: `Ctrl+→` `Ctrl+←`, `Ctrl+1`–`Ctrl+9` | Switch pills |
| In the open island: `Ctrl+Enter`, `Ctrl+K` | Send, start a new chat |
| In the open island: `Ctrl+,`, `Ctrl+P` | Settings, keep the island open |

### The closed island

Like a Dynamic Island, the closed island says what is going on next to Lumo,
and grows a little to say it (on the top and bottom edges; upright on a side
it stays as it is), only as wide as what it says. One thing alone sits in
the middle; several sit side by side, each more compact (what the AI is doing, the next
event, up to two timers, the music). Their buttons work: resting the mouse on
them never opens the island, even with Open on hover. Nor does a window
dragged or resized across it, nor letting go of that window on it: the
island opens on hover again once the mouse has left it and come back. A
file dragged near it still opens it for the drop.

- **What the AI is doing**: "Haiku · Reading main.ts", "Haiku · Writing…",
  "Gemini Live · Looking at the screen", "Claude Code · Waiting for your
  OK" — every pill fed by hooks counts, VS Code, Cursor, Codex and
  Antigravity included, and two at work show side by side. GitHub says
  "GitHub · CI running on lumo#12" while the CI of a pull request of yours
  or of a default branch runs (after a push or a merge). Nothing at all
  while nothing is going on.
- **What just happened**, for a few seconds: "Haiku answered" when the chat
  answers while it isn't on screen, "Haiku answered" or "Claude Code
  answered" when Gemini Live's helper is done, a session on another pill
  that finished, a deploy or a workflow, GitHub's CI passing or failing
  and a review asked of you.
- **A new email** (the **Email** pill): the sender, when it came, the
  subject and the first lines, with **Summarize**, **Draft a reply** and
  **Open**. It stays while the mouse is on it, and resting there a moment
  opens it wider with all its text, which the wheel scrolls (web addresses
  in it show as their site's name, opened with a click); leaving it closes it. Summarize and Draft a reply open the chat with
  the email attached and ask; nothing is ever sent: you copy the draft and
  send it yourself.
- **Timers**: ask any model in the chat or Gemini Live ("set a 10 minute
  timer for the pasta"), type `/timer 10m pasta`, or start one in the live
  activities. The time left counts down; it rings and says so when it is
  over.
- **The next event**: "Stand-up · in 5 min", from the calendar in the live
  activities.
- **The music playing**, with previous, play/pause and next: Spotify, a
  browser, any player that shows in the system's media controls. Gemini Live can play, pause and skip too.

### Energy saving

**Settings → General → Energy saving** says how hard Lumo works:

| Choice | What it does |
|---|---|
| **None — near real time** | Everything is asked more often: the inbox looks again every 5 s besides IMAP IDLE, GitHub's pulse every 10 s (5 s while a CI runs) and the contributions every 5 minutes, the calendar every 5 minutes (Google refuses an iCal address read every minute), the other services six times as often (5 s at least), the music every second |
| **Light** | As Lumo always was |
| **On — save energy** | The closed island draws 15 frames a second instead of 30; with the mouse far from it Lumo dozes — eyes shut, grey, no motion at all — and with the mouse at rest for a second he stops moving; the cursor far from the island is read 10 times a second instead of 60 (the mouse button still 60 times, so a quick click is not missed); everything is asked half as often (the inbox every minute, GitHub every 10 minutes, the calendar every 30). A permission or a question waiting keeps him awake; an agent finished or failed is not slept through either: with the mouse away he shows it in its colour, still. Opening and closing the island stay smooth |
| **Automatic** (the default) | On while the computer runs on its battery or Windows' own energy saver is on (Settings → System → Power & battery, which can be on while plugged in too); otherwise what **On mains power** says (Light, or None) |

While it saves energy, a green leaf shows at the closed island's right end.

Whether the computer runs on its battery, and whether Windows' energy saver
is on, is asked of the system every 20 seconds (the power status). A desktop
has no battery, so Automatic there is the mains-power choice unless Windows'
energy saver is on. A change of choice, or of power source, reaches every
service at once: one waiting the 10 minutes of saving energy asks as soon as
its new, shorter wait is over, not when the old one ends.

Whatever the choice, while the computer is locked nobody sees the island: it
draws nothing, the mouse is not read and the music is not asked until it is
unlocked (whether it is locked is looked at about once a second).

### Live activities

They are tiles on the home: **Timer** (the running ones, with their ring
round the tile's edge, or 1, 5, 10 or 25 minutes in one click, or type
`15m pasta`), **Music** (what plays, with the player's own icon and name,
and previous, play/pause and next; with nothing playing, a click opens the
music app installed, or a menu of them when there are several: Spotify,
Apple Music, Amazon Music, Deezer, TIDAL, VLC, foobar2000 and others the
Start menu lists, Windows' Media Player only when there is no other),
**Calendar** (the next events) and **Email** (the newest unread; a click opens
the inbox in Gmail or Outlook). **Live Activities** in the **…** menu and in
the right-click menu puts them away, and brings them back.

Up to 0.20.1 they were also a panel beside the open island that could be
dragged off into a window of its own. Both are gone since 0.21.0: if you had
moved them out of the island, that window no longer opens, and they are on
the home like everyone's. Settings → Island → Live Activities and Follow the
island's height, which only that panel read, are gone with it.

The calendar is read from its **secret iCal address**, pasted in Settings →
Island → Calendar (Google Calendar: Settings → your calendar → Integrate
calendar → Secret address in iCal format; Outlook and iCloud publish one
too). It stays in the system keychain, and is fetched every 15 minutes, only
read.

Google's iCal file is written again only every few hours, so an event added
on the phone may show long after. For real time, sign in to **Google
Calendar** just above it, with your own Google account and your own OAuth
client (free, made once in Google Cloud Console; the row walks you through
it: a project, the Google Calendar API turned on, the consent screen
published — in Testing Google ends the access every 7 days — and a client of
type Desktop app, whose ID and secret you paste). Sign-in happens in your
browser, on Google's page (which warns that Google hasn't verified the app:
it is your own client, so choose Advanced, then go to your project), and
comes back to Lumo on 127.0.0.1; Lumo asks
only to see the events and the list of calendars
(`calendar.events.readonly`, `calendar.calendarlist.readonly`). The client's
ID and secret and Google's permission stay in the system keychain, the
hour-long token only in memory. Every minute (every 15 while saving energy,
and when the home shows if not asked for a minute) Lumo asks Google what
changed since the last look, an answer nearly always empty, and reads the
next days again when something did (and anyway every half hour and when the
day changes; the list of calendars too every half hour): a new event shows
within a minute. Pick which of the account's calendars go on the island (by
default, the ones Google Calendar shows; 20 at most). With both set, the
events of the iCal address and of Google join, each once; when the iCal
address is one of the calendars Google sign-in reads, its copy (hours behind)
is left out. A calendar that can't be read keeps its last events while the
others go on; one Google no longer lets the account read (no longer shared,
or deleted) says so on its row in Settings. Invitations you declined are left
out, as Google Calendar does. When Google ends the access, the tile says to
sign in again. Disconnect tells Google to forget the access (and says so when
Google can't be reached) and removes it from the keychain; the client's ID
and secret stay, since Google Cloud Console may not show the secret again,
and go with Remove client. Lumo talks only to Google
(`accounts.google.com`, `oauth2.googleapis.com`, `www.googleapis.com`), only
once you signed in.

Settings → Island → **Say what's going on** and **Show the music playing**
turn them off on the closed island. While the island is hidden nothing is
asked or counted: the music is only asked about while the closed island is on
screen.

### Plan

The plan an agent follows, step by step. It is shut and out of reach until
an agent makes one: give an agent a job and, as soon as it writes its to-do
list (Claude Code's TodoWrite or the plan it leaves
Plan Mode with; Codex's `update_plan`, Gemini CLI's `write_todos` and
OpenCode's `todowrite` when their hooks pass those calls on), it shows.
Each step shows where it
stands (to do, under way, done, dropped), with who follows the plan, in which
folder, and how far along it is; it moves on live as the agent works. Nothing is
asked of the agents: the plan is read off the hooks Lumo already has. In the
island's own chat, Claude Code (its task list) and Antigravity CLI (Lumo's own
`update_plan` tool, which Lumo gives it) are asked to write their plan for any
job of more than one step, and to move it on as each step starts and ends; the
island shows it the same way. The chats with an API key (Anthropic,
OpenAI, Google, OpenRouter) get the same `update_plan` tool when the question
asks for a plan or the chat is on Plan only; the local models get it always,
and are asked to make a plan for any job of more than one step (one that goes
on changing files for two rounds with no plan is asked for one). A local
model is kept at it: when its tools go past the step the plan shows, Lumo
reminds it; when it answers with the plan behind the work, Lumo asks it once,
unseen, to put each step where it stands (the answer stays as it was); a list of steps it writes right before its
first tools becomes the plan, and it is told so; and each new question in a
chat whose plan isn't done says where the plan stands.

Each chat shows its own plan: a chip beside the model says how far along it
is and opens its steps over the chat, and the home lists the plans under way
of the chats at work, each under its agent's name and its chat's title. A chat
stopped, or done without ticking its last step, keeps its plan in its own chat
but is no longer "In progress" on the home.
A plan made while the island is closed is there when it opens. Its **–**
folds it into an icon left of the usage ring, which brings it back; a new
plan opens it again. A finished plan stays a few seconds, then folds into its
icon, as it does when the session ends. The plans done are kept (the newest twenty, until Lumo
quits).

Up to 0.20.1 the plan was also a third island beside the main one, the Plan
island, which could be dragged off into a window of its own. Both are gone
since 0.21.0: if you had moved it out of the island, that window no longer
opens, and the plan is in the chat and on the home like everyone's.

### Keyboard shortcuts

| Do this | Lumo does that |
|---|---|
| Move the mouse to the very top-centre of the screen | peeks out and says hi 👋 |
| Click the small island | opens |
| Click Lumo | annoyed for a moment |
| Right-click Lumo | the wardrobe |
| Drag files onto the island | it opens, takes them and sends them up to Lumo, into the chat |
| `Ctrl+Alt+Space` | opens the chat, from any app |
| `Ctrl+Alt+P` / `Ctrl+Alt+X` | asks about your screen / the selected text |
| `Ctrl+Alt+L` | talks with Gemini Live |
| `Ctrl+Alt+A` | jumps to the waiting permission or question |
| `Ctrl+Alt+T` | brings the session's window forward |
| `Ctrl+Alt+→` / `Ctrl+Alt+←` | next / previous pill |
| `Ctrl+Alt+S` | mutes or unmutes Lumo |
| `Ctrl+Alt+G` | opens the wardrobe |
| `Esc` | closes the island |

Every global shortcut can be changed or turned off in **Settings… → Shortcuts**:
click it and press the new keys. A combination another app already holds is
flagged *In use*, and two Lumo shortcuts on the same keys are flagged *Used
twice*. While you record a new one, Lumo lets go of its own so the keys reach
the recorder.

On Windows, `Ctrl+Alt` is `AltGr`,
so a global `Ctrl+Alt+E` would swallow every `€` typed on a French or German
keyboard. The defaults were checked against the AltGr layer of the French,
German, Spanish, Italian, Portuguese and Brazilian (ABNT2) layouts — that is why
pill switching uses the arrows rather than `[` `]`, and mute is `S` rather than
`M` (`AltGr+M` is `µ` in German). On top of that, Lumo asks Windows what each
`Ctrl+Alt` combination types on the layouts you have installed and leaves any
that types a character unregistered, flagged *Types “ą”* in Settings: Polish,
for one, puts `ą` on `AltGr+A` and `ś` on `AltGr+S`. The recorder refuses such
a combination too.

Older Intel graphics drivers rotate the screen on `Ctrl+Alt+←` / `→`; if yours
still does, those two show up as *In use*.

Everything else happens on its own: a Claude Code permission request opens the
island with **Deny / Allow**, a question from Claude Code shows its options to
pick from, a finished session shows what it did, and
your integrations sit in the coloured pills next to Lumo.

A permission card or a question stays until you answer it: the mouse leaving
never folds it, it comes up even when the island is already open or another
pill is in front, and the pill you were on comes back once you answer. To keep
it for later, fold it with the **⌃** in its corner (or `Esc` in the island): the
island shrinks to its compact size and stays on screen, nothing is answered, and
opening it again shows the card. Under the request, a line says what it is
for: the agent's own words when it gave some (Claude Code and Gemini CLI
describe each command), else what the request does ("Only looks: changes
nothing.", "Changes a file."). While the island has the keyboard, **Y** allows
and **N** denies the card on screen, as the buttons say, even with the chat
field focused: a card you clicked or reached with `Ctrl+Alt+A`, one that came
up by itself in the chat, the next one in line after an answer. In another app
they are just letters, never an answer. A letter typed as part of a word is
never taken as an answer: the card ignores keys for its first 600 ms, and a Y
or N pressed less than 800 ms after another key. While an agent uses the
computer, and on a computer action's card, a click on the card does not give
the island the keyboard: the window the agent works in keeps the front, so
what it opened (the Start menu, Search, a drop-down) stays open. Its buttons
are clicked as usual, and Y and N answer it only once you clicked it or
pressed `Ctrl+Alt+A`, so keys meant for that window never do. Questions and
emails have no keys.
**Open terminal** brings the window the session
runs in to the front.

Lumo always stays in the island: he can't be dragged out onto the desktop
(earlier versions let him; one left there comes home).

**Live diff.** Every file Claude edits (Edit, MultiEdit, Write) shows up in the
session ticker with its **+N −M** lines; click it for the diff. Past 200 KB or
4 000 lines only the counts are kept, at most 50 diffs per
session, and they are forgotten an hour after the last edit or when the session
ends. When Claude finishes, the card keeps the first paragraph of its final
answer on one line, still, until the next prompt.

## Your pills

**Settings… → Pills & integrations** lists the tools you use. Pick your **main tool** — VS Code, Cursor, Codex or Antigravity —
which is always there and doesn't take a slot, then declare up to four more:
agents (Copilot CLI, Muse Code, OpenCode, Amp, Hermes, Claude
Desktop), the chat providers (Anthropic, Google AI, OpenAI, Ollama, LM Studio),
and the services under **Integrations**. A pill fed by hooks says whether its
hooks are installed, never asks for a key; a local model server's pill says
whether the chat is connected to it. A session on a pill you didn't
declare still shows up, for as long as it runs.

### Email

The **Email** pill (Settings… → Pills & integrations) reads your inbox from
two sources, each with its switch, one or both on:

- **Outlook on this PC**: the classic Outlook (Office, Microsoft 365) already
  set up on the computer, every account in it, through Outlook's own
  automation (COM): no password, nothing typed, nothing sent on the network by
  Lumo. Lumo asks Outlook what the inboxes hold as often as it looks at IMAP
  (every 20 seconds as usual, see Energy), and the row under the switch shows
  the accounts it found. Lumo never starts Outlook, unless **Settings →
  Security → Open Outlook if it's closed** is on (on when Lumo is first
  installed, and shown there only while Outlook is one of the Email pill's
  sources): then it
  starts it once, in the background with no window, when Lumo starts; if you
  close Outlook, Lumo doesn't start it again until it next starts. An Outlook
  with no window never fetches the mail by itself, so Lumo asks it to send and
  receive every 5 minutes (15 in Energy saver), and before an agent or the
  Email view reads, waiting up to 8 seconds for the new emails; an Outlook
  with its window open keeps itself in sync. Outlook
  closed only pauses its emails. The new Outlook for Windows can't be read by
  other apps: with it, use IMAP. The sender, the text and the headers, which
  Outlook guards ("A program is trying to access e-mail address
  information"), Lumo reads through MAPI, Outlook's own mail library, so
  Outlook never asks; nothing of its security settings is touched. With a
  32-bit Office, whose MAPI a 64-bit Lumo can't load, the island shows only
  the subject of Outlook's emails, and Outlook may ask when an agent reads one
  or when an email is written.
- **IMAP** (on as before): one or more accounts, up to five, listed under
  the switch.

The rest of this section is about IMAP; Outlook's emails come with it to the
island, the chat and the email tools (their ids start with `outlook-`, their
folders with `outlook:`), and a reply, a forward, a move or a trash goes to
the mailbox the email is in. A new email goes out of Outlook when it is on
(into its Sent Items), over SMTP otherwise. Open on an Outlook email of the
island shows it in Outlook.

IMAP: Gmail, Outlook, iCloud, Yahoo or any IMAP server, with an **app
password**. The connection stays open and the server says when an email
arrives (IMAP IDLE); Lumo also looks every 20 seconds in case the server is
slow to say, fetching only new emails. An email you read elsewhere (in Gmail,
on the phone) stops counting as unread at the next look: Gmail doesn't say so
in IDLE, so each look opens the inbox again to see every email as it is now.
A server without IDLE is asked every 30 seconds. Its card lists the newest unread emails, and a new one
shows on the closed island (see [The closed island](#the-closed-island)).
The pill only reads: the inbox is opened read only, emails stay unread, and
nothing is ever deleted for good. An email is sent, or one changed, only as
below, each time with your click. The address, the server and the app password are in the system keychain.

**Several accounts**: each account in the list has a dot (green when it read
the inbox, red with the server's reason when it was refused, grey while
paused), a switch that pauses it without removing it, and **Remove**.
**+ Add an account** opens one form (address, app password, and the IMAP
server, found from the address when left empty): **Check and save** signs in
first and keeps the account only if the server takes it; otherwise it says
why and saves nothing. The emails of every account on come together on the
island, in the chat and in the email tools, whose ids then start with the
account's address (`work@example.com:inbox:12`) so each tool reaches the
right mailbox. The first account is the **Default**: a new email goes out of
it; a reply, a forward or a draft in reply goes out of the account the email
came to. The account set up before this list became the first one, with
nothing to type again.

**The Email view**: a click on the home's Email tile opens it on the island.
With more than one address (IMAP accounts and Outlook on this PC), a row of
buttons at the top: **All**, then each address with its colour and how many
emails are unread, or a red **!** when it can't be read (the list then says
why, with **Settings**). **Unread** or **Recent** (read ones too): the newest
20 of each address, newest first, the dot on each avatar saying which
address an email came to. A click on an email reads it there, with ‹ and ›
for the next ones, **Summarize** and **Draft a reply** as on its card, and
**Open in the browser** (or in Outlook); under the emails of one address,
**Open the inbox** opens its webmail (Gmail, Outlook.com, Microsoft 365) or
Outlook. Each account is asked on a short connection of its own when the
view opens, and again when the inbox changes while it is open; nothing is
marked read.

An email with HTML is shown as its sender drew it (**Original**), on a white
page shrunk to fit, or as its text (**Text only**), the choice kept for the
next emails. It is shown in a frame where nothing of it runs (no scripts,
forms or plug-ins) and nothing of it is fetched from the web (the frame has a
CSP of its own: its CSS, fonts, SVG and videos reach nowhere): its links open
in the browser only on a click, as the corner shows them, the corner saying
where each really goes (a mailto: link opens the mail program with its
address only; a link to a place in the email scrolls there), and the pictures
it links to and its backgrounds stay hidden, so the sender can't tell it was
opened, until **Load images** downloads them as the chat's images are (https,
an http picture asked on https, public sites, images only, the first 60;
**Images from the web** off in Settings → Security keeps them hidden).
**Always load**, or **Email images always** in Settings → Security, shows
every email's pictures at once, and the email says so, with **Turn off**.
Either way the tracking pixels Lumo recognises (2 × 2 px or less, or from a
service made to count openings) are never downloaded, and the email says how
many were left out. The pictures inside the email itself come with it. From
Outlook, the HTML is read through MAPI, with no prompt, in the code page
Outlook keeps it in when it doesn't say its own; where MAPI can't be had (a
32-bit Office), the text is shown.

**Hide promotional emails** (under the Email pill's fields, off by default)
leaves the promotions out of the card and the closed island: on Gmail, the
emails in its Promotions tab; with other providers, the emails that carry an
unsubscribe link (`List-Unsubscribe`: newsletters, offers). A server that
cannot search that way still shows every unread email.

For Gmail: turn on 2-Step Verification in your Google account, create an app
password at <https://myaccount.google.com/apppasswords>, and paste it in
Settings with your address; the server is found from the address. Your
Google account's own password is refused ("Application-specific password
required").

No email goes with a question by itself: when you ask about your email, the
AI reads what it needs with Lumo's email tools (below), each call shown on
the island. Summarize and Draft a reply send the whole email with their
question, like a selected text.

Antigravity CLI, which has no email of its own as Claude Code has its Gmail
tools, also gets Lumo's email tools while the Email pill is on, and so do the
chat's Claude Code and Codex: the newest emails of the inbox or of another
folder, a search of every folder (Gmail's own search of all the mail on
Gmail; elsewhere every folder but the trash and spam), one email in full with
the list of its files, the list of folders (`mail_folders`), and
`mail_attachment`, which saves one file of an email with the files attached to
the chat, so the AI reads it (a PDF that came by email). Lumo adds them to the
MCP configuration of its own folder (`~/Lumo/.agents/mcp_config.json`, your
other entries kept, taken out when the pill is off), and they answer only
while an agent answers in the island, in the chat or for Gemini Live. They
only read, so they need no card.

**Settings… → Security → Email** says what the AI may do with
it: **Read, send and manage** (when Lumo is first installed; an
installation from before keeps what it had, Read only unless it was
changed), **Read and send**, **Read only** or **No access** (nothing of the
mailbox reaches any AI: no email tools, nothing for Gemini Live). With Read
and send, the chat's Claude Code, Codex and Antigravity CLI also get
`mail_send`, `mail_reply` (an answer in the email's own conversation, with
`In-Reply-To` and `References`, to the sender or everyone, the email quoted
under it) and `mail_forward` (with the email's files, or without): the email
they want to send comes up on a card on the island, whole (from, to, cc,
subject, the files attached with their size, text), and goes only when you
click **Send**; **Discard** sends nothing. No permission mode (Auto included)
and no key skips that card. Before **Send** you can change it right on the
card: a click on a field turns it into a form, with who it goes to (each
address with its ×, and **+ Cc**), the subject, the text, the files (each
with its ×, and **Attach** for more, picked in Windows' own picker), and with
more than one IMAP account who it is from. An address that isn't complete,
no one to send to or files over the limits dim **Send** and say why;
**Undo changes** puts the AI's email back. What you change is checked again
before it goes, and the agent is told what went, not what it wrote. The card
waits up to 5 minutes, room to change it. `mail_draft` saves an email in your mailbox's
Drafts instead (IMAP `APPEND`), to finish and send yourself: nothing is sent.
With Read, send and manage, they also get `mail_mark` (read or unread,
starred or not), `mail_move`, `mail_archive` and `mail_trash`, one email at a
time and each on a card of its own (what it does, the sender and subject),
done only when you click Allow. The trash is a folder like the others: Lumo
never deletes an email for good, nor renames or deletes folders. The AI attaches a file by its full path:
one you attached to the chat, or another one you ask for, never one in app
data (`%APPDATA%`, `%LOCALAPPDATA%`) or in a hidden folder; at most 10 files,
18 MB together.
It goes from your account over SMTP (Gmail, Outlook, iCloud, Yahoo, or the
`smtp.` server next to your IMAP one), with the same app password, over TLS.
Gmail keeps a copy in Sent by itself; with another provider, Lumo looks in
Sent ten seconds later and puts a copy there (IMAP `APPEND`) when the server
didn't.
The calendar, read from its address or from Google, stays read only:
**Calendar** has Read only and No access, and shows in Security only once a
calendar is set. **GitHub** shows there only once its token is saved, Read
only when Lumo is first installed.

## Claude Code

<img src="screenshots/settings.png" width="640" alt="Settings inside the island: the search and the sections on top, General below">

Open **Settings… → Agents**. Claude Code, Antigravity and Codex have a card each that
says in plain words what works: installed (with its version, or the PowerShell
command that installs it), the sign-in (**Open sign-in…** opens the CLI in a
window of its own; Lumo never sees or keeps it), the terminal sessions in the
island and the plan in the header. Files, the relay and the status line are under
**Technical details**. In the chat, a CLI that isn't signed in or installed
shows a card that does the same, with **Retry**; an answer of agy's that skipped
commands because Lumo isn't connected to it yet has a card that leads here.

On Claude Code's card, **Terminal sessions in the island → Connect…** shows the exact diff of what
will change in `%USERPROFILE%\.claude\settings.json`, the path of the dated backup
that will be taken, and nothing is written until you click. Your own hooks are
never touched, and uninstalling removes only Lumo's entries.

The relay is a tiny executable, `lumo-hook.exe`, copied to
`%LOCALAPPDATA%\com.rccrd12.lumo\bin\` at launch. It is given 300 ms to reach Lumo and
exits cleanly if the app is closed, slow or crashed — **a Claude Code session is
never blocked or slowed down by Lumo.** If nobody answers a permission request
in time, Lumo stays quiet and Claude Code asks in the terminal as usual.

It works from any terminal — Windows Terminal, PowerShell, VS Code, Git Bash.

### Sessions in the background

A program that starts Claude Code on its own (`claude -p`, the Agent SDK), say a
tool asking about a hundred files eight at a time, gets one row on the home for
all of them: "37 done · 8 running", with one sound when it starts and one notice
when it is done, instead of a sound and an alert for every answer. The row is named
after the program. A click shows what runs (what each session is about, from the
path in its prompt), the last answer and the errors; the last answer opens them all. Permission requests still come up as
cards. **Settings → Agents → Background sessions** shows them grouped, one by one or
not at all. A program that sets `LUMO_BATCH_TOTAL` (how many questions in all) gets
"37 of 120 done" and a progress bar. Any other agent can be counted in with `LUMO_BACKGROUND=1` (see
[`docs/AGENTS.md`](../docs/AGENTS.md)).

### Plan usage

The island's header can show your plan limits: a small pill
("Claude 73%", green below 75 %, orange up to 90 %, red above) for the 5-hour and
weekly Claude limits, another for Codex and one for Antigravity CLI. Click one for
the details and the reset times. All are off by default; turn them on in
**Settings… → Agents**: **Plan usage** on the Claude Code, Antigravity and
Codex cards.

- **Claude** (paid plans): the numbers come from Claude Code's own status
  line. **Plan usage** on Claude Code's card first shows you the diff of the `statusLine` change in
  `%USERPROFILE%\.claude\settings.json`, takes a dated backup and writes only
  after your click, with the same writer as the hooks: the status line becomes `lumo-hook --statusline`, which
  passes only the limits on (300 ms at most) and runs the status line you had
  before — kept in `statusline-previous.json` next to the relay — with the same
  input, printing what it prints. On Windows that one runs through Git Bash, as
  Claude Code runs it (`CLAUDE_CODE_GIT_BASH_PATH`, then the Git for Windows that
  `git.exe` on `PATH` belongs to, then the usual install folders); it gets 10 s
  and 64 KB of output. **Uninstall relay** puts your status line back. The
  numbers arrive with Claude Code's replies.
- **Codex**: nothing is installed. When the pill shows (or is clicked, at most
  once a minute) Lumo starts `codex app-server` and asks it
  `account/rateLimits/read`, as Codex's `/status` does, then stops it (15 s at
  most, never while paused). Codex must be signed in with ChatGPT.
- **Antigravity CLI**: the quotas come from agy's own status line, which agy
  draws in its terminal window (not in the island's chat, which talks to agy
  over ACP). **Plan usage** on the Antigravity card first shows you the diff of
  the `statusLine` change in `%USERPROFILE%\.gemini\antigravity-cli\settings.json`,
  takes a dated backup and writes only after your click: the status line
  becomes `lumo-hook --statusline agy` (by its short path when Lumo's folder
  has a space, since agy runs it through `cmd /c`), with agy's own still drawn
  under it. agy hands it a JSON of its state; only `quota` goes on to Lumo
  (each bucket's fraction left and reset), never the email, the folder or the
  conversation. A status line you had before is kept in
  `statusline-agy-previous.json` next to the relay and run through `cmd /c`,
  as agy would; **Uninstall relay** puts it back. agy sends the quotas as soon
  as it opens, before you write anything, and after each answer: the card
  shows the last ones with their age, kept across restarts, and **Open agy**
  opens agy in a window of its own. **Refresh by opening agy in the
  background** (off by default, your choice) has Lumo open agy in a hidden
  console window when the island shows the quotas and none are known yet, then
  again only after agy has answered you in Lumo's chat (which its status line
  doesn't see), never twice within 10 minutes, or on the card's **Refresh**: it
  sends agy nothing and closes it once the quotas have come (20 s at most,
  never while paused). A window that resets shows reset by itself. Google then
  sees agy open with your account, as when you open it. The agy chat's usage
  menu shows the same quotas under the context, with **Refresh** under them
  while the background option is on. Lumo makes no network call of
  its own and reads no credential.

  Since 0.25.0 Lumo asks agy headless again, the way before 0.24.0, as
  Google's terms now allow ([why](#chat-with-your-google-account-antigravity-cli)),
  and nothing is installed (the relay above is for a build with that switch
  off). When the
  pill shows (or is clicked, at most once a minute) Lumo runs
  `agy -p /usage --output-format json --log-file NUL`, agy's own `/usage` printed
  once, with agy's own sign-in (20 s at most, never while paused). The pill shows
  the most used of agy's quotas; the card shows Gemini's 5-hour and weekly limits
  first, then the other model groups (Claude and GPT). agy must be signed in with
  your Google account. With **Show remaining usage in the chat** on, the chat's
  usage ring shows the same quotas while you chat with Antigravity CLI (asked
  when the chat opens and after each answer, at most once a minute), even
  with the pill off.

## Weekly recap

On Monday from 8 am, the first time Lumo starts, an agent starts working or
you wake the island, a card sums up the past week: time spent, sessions, files
and lines changed, commands run, permissions and questions, your top agent,
top project, busiest day and longest session. **Tray → Weekly recap** opens it
any day.

**Share image** turns it into a 1080 × 1920 picture with Lumo. **Save image**
writes it to your Pictures folder (Downloads if there is none) as
`Lumo weekly recap YYYY-MM-DD.png`, never over an existing file; **Copy** puts
it on the clipboard. **Hide project names** leaves the project out of the image.

The history is `recap.json` next to the log, a 12-week rolling window: counts,
the agent and the project folder's name — never a command, a file path, file
contents or a prompt. It never leaves your machine. **Settings → General →
Weekly recap** turns it off or clears it.

## Languages

Lumo speaks eleven languages — English, 简体中文, हिन्दी, Español,
العربية, Français, বাংলা, Português (Brasil), Русский, Bahasa Indonesia
and Italiano (Italian for the catalog's strings is in
`src/i18n/strings-it.json`). **Settings… → General → Language** picks one; **System** (the
default) follows your system's language when it is one of these, English
otherwise. The island, the settings window and the tray menu switch at once —
nothing restarts, and the island keeps its sessions, steps and chat.

In Arabic the island's cards read right to left; Lumo, the pills and the
header stay where they are, and commands, code and file paths stay left to
right. Steps already in a session's ticker keep the language they were
written in.

The translations come from the string catalog (`i18n-source/Localizable.xcstrings`,
turned into `src/i18n/strings.json` by `node scripts/gen-strings.mjs`), plus
`src/i18n/extra.json`, written by hand. Both are keyed by
the English text; a string missing in a language shows in English. The Rust
side (tray, errors) embeds the same two files.

## Chat and keys

**Settings… → Chat → Claude** takes your Anthropic API key. Keys live in the **Windows
Credential Manager**, never on disk and never in the interface — the island can
only ask whether a key exists. Same for every integration key.

The chat also talks to **Google AI (Gemini)**, **OpenAI** and **OpenRouter**:
add their keys in **Settings… → Chat → Chat providers**, then click the model name
above the chat box to switch provider and model. The model list
is fetched from the provider only once you pick it and it has a key. Switching
mid-conversation carries the conversation over as plain text, so nothing in one
provider's format is ever sent to another. Back on a CLI (Claude Code,
Antigravity CLI, Codex, Copilot CLI, Cursor CLI), the chat continues that CLI's
own session, one for each, and its next question carries the turns the others
answered meanwhile, as a record of what was said; that holds after the chat is
opened again from Past chats too. The record holds as much of the
chat as the model has room for: about 480,000 characters with Gemini in
Antigravity CLI and Claude's 1M models, 240,000 with the other Claude models and
Codex, 120,000 with the rest. The newest turns go first, and a very long pasted
text is shortened rather than taking away what came before it. With an Anthropic API key, Lumo's
instructions, its tools and the conversation so far are read from Claude's
prompt cache when the next request comes within five minutes: until then the tools'
rounds go again as they were sent, later a shorter record of them does, and a long
use of the computer drops its old screenshots many at a time, past 18. These providers get the island's
tools, the email and listening tools and your own tools. Anthropic, Google AI and OpenAI can also search the web and read a page, as the CLIs do; OpenRouter only with **Lumo's web search** turned on (Bing, with Bing News for the latest, and Wikipedia only when neither answers; Bing is asked once more when its results ignore the question, and the model is told when they still do; with Unsloth Studio, its own web search when Lumo has its key), which is off
until you turn it on. Under it, **Search service** picks Tavily, Brave Search or Exa with your own API key (kept in Windows Credential Manager): Lumo then always asks that service first, and the free search answers only when the service gives nothing (no answer, the key refused, no credits left), the model being told so. `/compact` summarises a long chat into a short one.

**This PC, as a CLI has it**: the API providers (Anthropic, Google AI, OpenAI,
OpenRouter) work on your computer as Claude Code, Codex and Antigravity CLI do
(`pc_tools.rs`): `pc_read` reads a file (an image as a picture) or lists a
folder, `pc_glob` finds files by name and `pc_grep` searches inside them,
`pc_write` and
`pc_edit` write and change your files where they are, and `pc_run` runs a
command with `cmd.exe` or PowerShell, with your own rights (your programs, the
graphics card, the internet), stopped with everything it started after 2
minutes, or up to 10 when the model asks. A server or a long job (`llama-server`,
a dev server) runs in the background instead: its output goes to a log in
`%LOCALAPPDATA%\com.rccrd12.lumo\pc-runs` the model reads, and `pc_stop`
ends it; it also ends when its chat goes or Lumo quits. The commands show
while they run and the files in the chat's files, as a CLI's. The chat's shield
decides the cards, on the island's own Bash, PowerShell, Write and Edit cards:
**Ask for approval** asks for every change and command, and **Allow for this
session** lets that chat's next ones of the same kind go until Lumo quits;
**Approve for me** works as Claude Code's Auto: a
command that only looks (`dir`, `type`, `git status`, a program asked its
version) runs at once, and never a file of the folder with that command's name;
any other is first judged by the chat's own model, asked apart as in a new chat
that never saw this one, with the text of the scripts the command names: what
it finds safe runs (and isn't judged again in that chat and folder until one of
those scripts changes), what it finds risky asks on a card with its reason, and
so does a check that fails. A command that names a network path always asks.
Changes of files go;
**Plan only** keeps `pc_read`, `pc_glob` and `pc_grep` alone. Reading never asks, but in every mode a file of keys or
passwords (read, changed or named in a command), Lumo's own data, and a change
in Windows' and the programs' folders or of something that later runs by itself
(the Startup folder, PowerShell's profiles and modules, git's configuration and
hooks, Git Bash's startup files, a program in a folder of `PATH`) ask each time,
by whatever name the path is given (a short 8.3 name, a link, a wildcard in a
command), and `pc_grep` leaves such files out of a folder's search. The card
shows where the file really is. A command is read as text: one that puts a path
together while it runs, or reads a whole folder and what is under it, isn't
caught by name (on Approve for me the check judges it). **Run automatically**
asks for nothing else and has nothing judged, and runs your own tools without a
card too, until the chat reads something somebody else wrote ([Text from
outside](#text-from-outside)); an email still waits
for the click. These file tools, an email's attachments and a project's file
tools never open a network path. A project's coordinator never gets `pc_read` and
the others.

The logs of your Claude Code sessions (all of `%USERPROFILE%\.claude\projects`
but Claude's notes, `memory`) are the exception: they sit beside Claude Code's
sign-in, but only Ask for approval asks before each reading. In the other
modes `pc_read`, `pc_glob` and `pc_grep` open them at once, and a command that
names them, in a variable or with `Join-Path` too, is judged first, on Run
automatically too: it asks when the check finds it risky, such as one that
sends them out. Changing them with `pc_write` or `pc_edit`, Claude's notes and
the rest of `.claude` ask as above.

Another mode picked on the shield while an answer is written, here or on
another device, holds from the answer's next step; Plan only then asks for
what the answer would still change. Each card of these tools leaves a line in
`%LOCALAPPDATA%\com.rccrd12.lumo\lumo.log` with why it asked, in Lumo's own
words and never with the command or the file's name.

With these providers and Anthropic's API the picker has an **Effort** slider
for the models that reason, with the levels the model list says (Anthropic's,
low to max, sent as `output_config.effort`; OpenRouter's for the models that
declare it) or, where the list says nothing, for the families that reason
(Gemini 2.5 and later, the o-series and GPT-5: low, medium, high, sent as
`reasoning_effort`). **Auto** sends none, and a model that refuses the level
is asked again at its own. With **Show remaining usage in the chat** on, the
usage ring shows how full the chat's context is, read off each answer's own
token count (no call of its own), next to Anthropic's and OpenAI's rate limits
and OpenRouter's credits; its menu has **Compact the chat**. Their tools run on
this PC, so the shield offers the local models' four modes and sandbox (below).

**Local models**: **Settings… → Chat → Local models** connects **Ollama** or **LM
Studio** (leave the address empty for the usual one on this PC; Ollama's
`OLLAMA_HOST` is honoured) or any server that speaks the OpenAI API (vLLM,
llama.cpp…), with an optional key kept in the credential store, and **Unsloth
Studio** as a server of its own, with its key. Installed on this PC, Unsloth
Studio needn't be open: when you pick it in the chat or write to it, Lumo starts
it in the background, with no window, and stops it again after 15 minutes with
no question (**Start and stop it by itself** and **Stop after**, which also
offers 5 minutes, 1 hour, when Lumo quits or never). Lumo only ever stops one it
started: an Unsloth Studio you opened stays on, and one opened from its
shortcut and still starting is waited for, not started twice. Its models are
listed with their version (`Inkling-2-Mini-GGUF · UD-Q3_K_XL`), so a chat comes
back on the one it used. **Mantissa** takes the folder of
[Mantissa](https://github.com/Rccrd12/mantissa), a local engine with two
models: **Inkling 2 Mini** and **Qwen4-35B-A3B**. The folder is a clone set up
with `START-MANTISSA.bat` or its Windows release (**Get Mantissa**
opens the release page). Lumo finds it by itself: where `Mantissa-Setup.exe`
installed it (the folder Windows' installed apps name, else
`%LOCALAPPDATA%\Programs\Mantissa`), then `%USERPROFILE%\mantissa` and a few
usual places. When Lumo opens and the folder it had is no Mantissa any more
(moved, deleted, a clone replaced by the installer), or it had none, the
Mantissa found this way takes its place and is connected, so Lumo never has
to be pointed at it again; a folder that is still a Mantissa stays as it is,
connected or not (a folder of the engine before
Mantissa, which ran Inkling alone, is let go so that Mantissa is found). Under the folder,
a tab per model picks the one the chat runs (the chat's model picker does the same)
and shows that model's own settings below it, the same menu for each; a model
not there yet is only shown, with what it lacks and what gets it. **Set up** (Qwen4) runs Mantissa's own
setup, `START-MANTISSA.bat --setup`, in a console window of its own, with the
files picked under **Qwen4's files** (unsloth's quants, the size of each
beside it) and the context picked (on **Automatic** the setup offers the one
it recommends for this PC's card); Qwen4 then runs with the config the setup
wrote; its context goes up to 1M, the most Qwen4 was trained for, as
Mantissa's setup offers it. Once Qwen4 is set up, its **Context** changes without setting it up
again: a Qwen4 that runs (Lumo's, or one you started) is reloaded in place
with it by Mantissa itself (`POST /api/context`, as its own Context size does
it), after the answer it writes, the line under the folder saying **Reloading
Qwen4 with 256K of context…** and the chat's question waiting for it; Mantissa
saves it into Qwen4's config, so its next start keeps it. Off, Lumo writes it
there. A size the card can't hold puts the one before back, and Settings says
so. A context changed on Mantissa's own page no longer makes Lumo start it
again. Its **Drafting** is the same setting as Drafting on Mantissa's Models
page, kept in that config and changed through Mantissa's own code
(`serve/models.py`, run with the folder's Python), so the two always agree:
**DFlash 2** (the default, as Mantissa's setup has it since 2.0.2), **Auto**
(DFlash 2 and the MTP drafter take turns by the text), **MTP** or **Off**, each
offered when its drafter is on the PC. A config an older setup left on Auto
drafts with DFlash 2 alone from Lumo's next start, once; Auto picked afterwards
stays. A DFlash 2 already on the PC (Mantissa's models folders, the Hugging
Face cache) is used where it is; without one, **Download** fetches its two
files (about 0.8 GB, pinned to the revision and sha256 of Mantissa's
`tools/qwen/download_qwen4_35b_dflash2.json`) into Mantissa's models folder,
in a window of its own that asks first, and then drafts with it. DFlash 2
drafts on one graphics card: a config split over several offers MTP and Off. Inkling's files are looked for in Mantissa's models folders, then where
other apps keep them (the Hugging Face cache, Unsloth Studio's, and LM Studio's
models), and, when its model file is in none of them, on every drive of the PC
in the background, once while Lumo runs and only while Settings shows Mantissa
(the place found is kept in `model-files.json`, beside Lumo's config for it); a
copy found is used where it is. **Download** (Inkling) downloads what is still
missing and makes the tokenizer, in a window of its own that asks before it
starts. Lumo writes Inkling's
config itself from **Graphics card** (**Automatic**, the default, reads this
PC's card with `nvidia-smi`; 24 GB or more keeps every expert on the card and
allows the drafter; below that the engine's plug and play fits Inkling to the
card, the experts in the PC's memory with a cache on the card, and the drafter
stays off),
**Context** (up to 1M on any card, as Mantissa's setup offers it: unpicked,
the most the card holds, 128K under 24 GB and 344K above, 256K with the
drafter; a longer one costs nothing until a chat gets past what the card holds,
and the menu says so, because there the engine stops), **Images** (its image encoder, on the processor; on the card when
it was built for it and the card has room for its 1.3 GB: 24 GB or more, no
drafter, up to 256K) and **Drafter** (Thinking Machines' `mtp.safetensors`),
in `%LOCALAPPDATA%\com.rccrd12.lumo\mantissa`, with the server's log beside it
(the run before kept as `server.previous.log`), and starts and stops Mantissa
as it does Unsloth Studio, on `127.0.0.1:18000` with `--fit-max-tokens`. A
change of model or of those settings applies at its next start: one Lumo
started is started again at the next question, never under an answer. In the
chat's model picker, **Start Mantissa** under its model starts it without a
question to send, and **Stop Mantissa** stops the one Lumo started. The chat
reads its real context and offers the model's reasoning levels (Inkling Off to
Max, Qwen4 Off, Low, High and Max); on Auto Inkling reasons at Medium and
Qwen4 as Mantissa's default. A photo or a screenshot in the attachments is read
while you type its question, when Mantissa reads pictures on the processor
(Mistral 5 Nano, 10 to 60 seconds a photo): sent once it is read, the answer
doesn't wait for it. Taking it out stops the reading; a Mantissa on another
computer gets a picture only when you send it, as does one that doesn't say it
reads ahead (`photos_ahead.rs`). Settings, chats and projects from before the
engine was called Mantissa move to it by themselves the first time Lumo opens.
Answers stream in as they are
written, and the `<think>` blocks of reasoning models stay hidden. Local
models get the same tools as the API providers, the chat's permission modes
and `/compact`; the tools not loaded are in a catalog the model loads by name.
With a local model, or a provider called by its API, the shield offers **Ask for approval** (a card for every
call of your tools and every web search or page read), **Approve for me** (a
trusted tool asks only for risky calls; in the Windows sandbox, only for one
that reaches the internet), **Run automatically** (a trusted tool
never asks when it can run in the Windows sandbox, and otherwise asks as
Approve for me does) and **Plan only**. A tool left on **Ask every time** in
the Tools tab always asks, whatever the mode. The **Sandbox** chip beside the title picks how far your tools are kept
from the computer: **High**, the default, also runs them in a Windows
AppContainer; **Low** keeps only Lumo's own guard rails.
Next to the dots the chat says what the model is doing, in the same words as
every provider (Thinking… with its seconds, Using a tool), plus reading the
prompt, trying again after its server dropped the request, or sent back once
when it said something was done that wasn't. Over 80 % of its context, the chat compacts itself before the next
question (**Compact by itself when the context is full**, on by default).
Under the answer, live while it is written, a quiet line says how many tokens
the model made and how fast (**698 tokens · 44 tok/sec**, its reasoning and
tool calls included; next to the dots while it only reasons). The servers send
no count while they stream, but each token comes as its own piece, so the
pieces are counted; the server's own count at the end replaces it. Once the
answer is done the numbers sit on its bar beside Copy and Retry, and show and
hide with them; on hover they open the details: reasoning and answer, the
speed, the question read (its tokens and seconds) and the whole turn's time.
They are saved with the chat (**Show tokens per second**, on by default).
A thin **Chat compacted** line marks where, with the summary under it on a
click; a summary that wouldn't be shorter isn't kept, and the chat says why.
An answer the server cuts off is asked again; if it still stops after its
tools ran, what the model wrote and did stays in the chat with **The answer
stopped before it was over** under it, and "continue" goes on from there.
A picture goes to a model that sees it, a short PDF as pictures of its pages
and a longer one as its text. Settings tells you whether the address is this
PC — nothing leaves it then — and warns before a key would travel over plain
`http://` to another machine.

**A folder of copies for each chat**: a local model never works on your files.
It copies a file or a folder in (`%LOCALAPPDATA%\com.rccrd12.lumo\workspaces`),
then reads, searches and changes only the copies there. The copies it made or
changed are cards under the answer, as the files other AIs make (a click opens
one, the right click has the rest); under a changed copy's card, what changed,
line by line, with the original's full path; **Write it over the
original** puts the copy back, only with that click. Network paths are never
copied, and the record of what came from where is kept beside the folder,
where the model can't change it. The folder goes with the chat.

**A terminal in that folder**: with **Settings… → Security → Let local models
use a terminal** (off by default, Windows only), a local model can run commands
(`workspace_run`, with `cmd.exe`) in its chat's folder of copies: write a
Python script there and run it on a copied CSV, convert a file, check what a
program prints. Each command runs in the same Windows sandbox as your tools
(an AppContainer and a job of its own, `terminal.rs`): it reads and writes that
folder only, plus a temporary folder emptied before each command; Python and
Node, when installed, are opened to it to read and run, and everything else
(your files, Lumo's data, the other chats' folders) stays closed. It has none
of Lumo's keys or tokens, can't hold more than 4 GB nor start more than 64
programs at once, and is stopped, with everything it started, after
**Longest a command may take** (30 s, 2 minutes, the default, or 10 minutes).
It has no internet; with **Internet in commands** on **Ask every time** (the
default), a command that needs it (`pip install --target .libs …`, where
`.libs` is on `PYTHONPATH`) says so and its card asks, in amber, for that
command only; on **Never** it runs without. The card says who asks, the command
and where it runs; **Ask for approval** asks for every command, **Approve for
me** and **Run automatically** only for one that wants the internet (a
command always runs in the sandbox, in the chat's folder only), and
**Allow for this chat** lets the chat's next commands run without a card
until Lumo closes (never one that wants the internet). The terminal is offered
only with **Sandbox High** and never on **Plan only**. Above the answer, each
command shows how it ended (✓ and its time, the exit code, Access denied when
the sandbox refused something, stopped at its limit) and the end of what it
printed, saved with the chat; the files it made or changed join the chat's
files and the copies under the answer, to open or write over the original.

Under a connected Ollama or LM Studio, Settings shows the model it holds in
memory now (name and size) and **Free memory** unloads it with one click
(Ollama's `keep_alive: 0`, LM Studio's unload). **Download a model** takes a
name as the server writes it (`llama3.2`, `qwen3:8b`; for LM Studio,
`openai/gpt-oss-20b` or a Hugging Face link) and downloads it there, with a
progress bar; it carries on while Settings is open on another page. Only the
connected server is asked, and only while Settings shows it. LM Studio needs
version 0.4 or later (its REST API).

Answers from every provider are shown as **Markdown**: headings, lists, bold,
inline code, quotes, and code blocks with a copy button. It is built from text
nodes, never parsed as HTML, and only `http`/`https` links open. An answer is
written in **ink** as it comes: at a steady pace instead of in the bursts the
model sends, whole words at a time, uncovered letter by letter behind a soft
edge. Nothing shows half-written: inline code, links and bold text come whole,
and a formula waits until it is complete, then the edge sweeps across it; a
code block flows like the text. The ink stays at most about a third of a
second behind the model, stops working as soon as it has caught up, and is off
when Windows is set to show fewer animations. Lumo's
instructions to the AI are the same for everyone: they never carry your name or
anything else about your Windows account.

**Commands**: type `/` as the first character in the chat box and a menu of
commands opens above it, filtered as you type (arrows move, Enter runs, Tab
writes the name for what follows, Escape or a click anywhere closes it).
Lumo's own work with every provider and never reach the AI: `/new`,
`/history`, `/model`, `/attach`, `/screen`, `/permissions` (Claude Code and
Antigravity CLI) and `/timer 10m pasta`. With **Claude Code**, its own
commands are listed too and go to it exactly as typed: `/compact`, `/context`
and whatever else its last answer said it has (your own commands and skills
included). Antigravity CLI runs with its commands turned off and the API and
local providers have `/compact`: the menu lists only what works with the provider
picked. Your tools have a command too (`/pdfcraft`): the workshop's AI gives
one to each tool it makes, and the tool's detail in the Tools tab changes or
clears it. `/pdfcraft merge the PDF in the open folder with the one in X`
asks the AI to use that tool for the rest of the message, with every provider
that can use your tools (Claude, OpenAI, Google AI, OpenRouter, Claude Code,
Codex, Antigravity CLI: every one but the local model servers).

To send the Claude chat through an Anthropic-compatible gateway, set
`LUMO_ANTHROPIC_BASE_URL` (for example `https://gateway.example.com`;
`/v1/messages` is added). It must be `https://`, or `http://` to this PC only.
Claude Code's own `ANTHROPIC_BASE_URL` is deliberately ignored: your key only
goes where you told Lumo to send it. The gateway's host is written to the log
once; the key never is.

No telemetry. The only network requests Lumo makes are to the services you
configure yourself, and to the sites of the images in chat answers: Lumo
downloads such an image at once (https and public addresses only, image files
only, 8 MB at most), so its site sees your IP address and the image's full
address, which the AI writes and could fill with words from your chat. The
pictures an email links to (and its backgrounds), in the Email view, are
downloaded the same way (an http one on https) only after a click on **Load images** (or at once with **Email images
always**), and the sender's site then learns that you opened it; the tracking
pixels Lumo recognises are never downloaded. **Settings → Security → Images from the web** turns both off.
With **Settings → Security → Let agents browse the web** (off by default), the
island chat's AI (whichever provider) and its agents open the sites they choose in hidden
tabs inside Lumo, in a separate InPrivate profile: those sites, and everything
their pages load, see your IP address (see [Agents browse the web](#agents-browse-the-web)).
With **Settings → Security → Let local models use a terminal** (off by
default), a command that asks for the internet reaches it only after a click
on its card, for that command only; **Internet in commands → Never** keeps
every command off it.

### Chat with your Claude plan (Claude Code)

Pick **Claude Code** above the chat box and the island talks to the Claude Code
CLI you already use, signed in with your own Claude plan (Pro, Max…): no API key.
Lumo runs the unmodified `claude` binary as `claude -p`, in `%USERPROFILE%\Lumo`;
it never reads, stores or forwards any Claude credential,
and the usage counts against your plan's limits like any Claude Code session.

Unlike the other providers, Claude Code can act: it reads a dropped PDF or image
from its path, reads and edits files and folders, runs commands and searches the
web. An action comes up in the island as the usual **Deny / Allow** card exactly
when Claude Code would ask for it: what your own Claude Code permission rules,
the mode or an **Allow for this session** already allow goes through without
one. The chat adds Lumo's PermissionRequest hook to its own run, so this works
even before the hooks of **Settings… → Agents → Claude Code** are installed. If
nobody clicks, Claude Code denies the action: nothing is ever allowed on its own. The conversation continues the same Claude Code session
until **New chat**, in one Claude Code process kept for the chat between
messages (so each answer starts faster); **Stop** interrupts the answer without
ending it, and the process ends after 10 minutes without a message (up to 3
hours while a command or an agent it started runs in the background). When
Claude Code answers by itself between two messages (a command it left running
in the background ends, an agent it started reports), that answer joins its
last one in the chat, is saved with it, and the closed island says so; a
message sent meanwhile goes once it is written.

The agents Claude Code starts show on the chat's Agents card, under the
answer that started them: each with its task as its title (never the step it
is on) and what it does now, one an agent started under that agent, *Paused*
while Claude Code holds it. **Stop** on the answer ends the answer only: Lumo
tells Claude Code so when it starts (`perTaskStopAffordance` in its
`initialize`), so the agents in the background go on, and their card says so
with **Stop them too**. **Stop all** in the card's header stops every agent at
work, each with its Undo, as its own **Stop** does. **Ask** passes an agent a
message (Claude Code's SendMessage) only while Claude Code can take it: never
on an agent it stopped, which it never takes up again. A message it refuses
says so at once, and one whose agent was stopped before it answered says
*Stopped before it answered*. A stopped agent's last line is its task said
again, not a report: the card keeps only real reports. Editing a question (or
Retry) while agents are at work would start Claude Code again and stop them:
a bar above the field asks first, **Edit when they finish** (the edit waits
there and goes once they finish) or **Edit now and stop them**.

The card is the same for every provider. An agent started by another sits in
under it on a line from its starter, and the starter's line says how far its
own agents are ("Its agents: 1 of 3 finished"); once a starter and all the
agents under it ended, they fold under it ("2 agents finished") until its row
is opened. An agent nothing is asked of you for is grey: one in line for the
rate limit or its turn, a paused one, one stopped ("Stopped after 4 min"); one
that ended with no report of its own says *Finished without a report*, with
its last progress line. An opened row lists the commands the agent left
running in the background (**In the background**, each with how long it has
run), as Claude Code lists them. A new answer's agents get a card of their
own, but an agent started by one of an earlier card's goes on that card. A
saved chat keeps the tree. **Stop** goes to the provider that runs the agent,
and asks nothing once the agent ended meanwhile.

A message
sent while Claude is still answering waits in the field and goes as soon as the
answer ends. Install Claude Code and run `claude` once in a terminal to
sign in before using it. Its models are those Claude Code itself lists for
your plan, asked when the picker opens (the `initialize` request of its
stream-json input, as the Agent SDK sends it: no message goes to Claude and
nothing of your plan is used), so a model Anthropic releases shows without
updating Lumo. The current ones come first, **Default** saying which model it
is; the older versions wait under **More models**, which opens on a click, and
by itself when the chat is on one of them. A chat keeps the version it was on.
When Claude Code doesn't answer (not installed, an older version), the picker
offers Fable 5.2, Opus 5.5, Sonnet 5.5 and Haiku 5.5. Its **Effort** is a slider under the models, from
Faster to Smarter (low, medium, high, extra high, max), with **Auto** beside it
for the level its model is made for; it goes to Claude Code as `--effort`.
Claude Code's own run never shows up as a session in the island: only its
permission requests do, as a card over the chat.

**The shield** next to the screen button (with Claude Code, Antigravity CLI, Codex, Copilot CLI and Cursor CLI; the local models and the API providers have their own four modes, above)
says what the CLI may do without a card: **Ask every
time** (the default), **Auto** (the AI decides what is safe to do without
asking, and asks for the rest: Claude Code's own auto mode) or **Plan only**
(it reads and plans, and changes nothing). With Claude Code another mode picked
while it answers, here or on another device, holds from its next step (a
`set_permission_mode` request, as the Agent SDK sends it); the other CLIs take
it with the next message. With Antigravity CLI the modes are
agy's own, **Accept edits** among them, and agy asks on Lumo's card for what
its mode doesn't let through. It lights up while it may do more than ask. Claude Code never
gets a mode that lets every action through: Lumo never passes it
`bypassPermissions`.

### Chat with your Google account (Antigravity CLI)

Pick **Antigravity CLI** above the chat box and the island talks to the
Antigravity CLI (`agy`), signed in with your own Google account: no API key.
Install it with `irm https://antigravity.google/cli/install.ps1 | iex` in
PowerShell and run `agy` once in a terminal to sign in. Lumo looks for it on
`PATH`, then in `%LOCALAPPDATA%\agy\bin`, and never reads, stores or forwards
any Google credential.

**Within Google's terms.** Since December 1, 2026 Google's terms allow
running the unmodified Antigravity harness through its supported interfaces:
wrapped in an app's own interface (over the Agent Client Protocol), called as
a tool or subagent, headless mode, and its own customization (MCP servers,
skills, rules, hooks, plugins) ([terms](https://antigravity.google/terms)).
They still forbid using Antigravity's sign-in or entitlements outside agy
(Lumo never reads them), modifying or bypassing agy or using it as a raw model
proxy for another agent loop, and sharing an entitlement between people. A
breach costs Antigravity access, with an appeal, not your Google account. So
since 0.25.0 Lumo runs agy headless again, as before 0.24.0 (*With the switch
on*, below), with one change kept: agy names the chat in its first answer,
never asked for a name apart.

**With the switch off (ACP).** In 0.24.0 the terms didn't let an
app use agy with your Google account on its own, only as an editor does: the
official `agy acp` driven by you. That way is kept whole behind one switch,
`HEADLESS_WITH_ACCOUNT` in `src-tauri/src/antigravity_cli.rs` (on), and a
build with the switch off talks to agy like this:

- **The chat is yours to drive.** Every turn is a message you wrote: Lumo runs
  `agy acp` (one server per chat, kept between messages, one ACP session that
  continues until **New chat**) and never sends agy a message of its own.
  Lumo's instructions go in front of your first question, as ACP has no system
  prompt.
- **agy asks, you click.** What agy would ask in a terminal (a command, a change
  to a file) comes to Lumo as agy's own permission request, and shows as a
  card over the chat: only your click allows, and no answer denies. Lumo never
  passes `--dangerously-skip-permissions` and agy's hooks are no longer needed
  for the chat. The shield's modes are agy's own: **Ask every time**, **Accept
  edits**, **Auto** (agy's auto mode, which still asks before what it can't
  undo) and **Plan only** (agy's plan mode).
- **Gemini's models, with their effort.** The picker lists the Gemini models
  agy offers over ACP, one row per model with an effort slider under the list
  (agy names each effort a model of its own, `gemini-3.8-flash-low`, `-medium`,
  `-high`, and gets the whole name).
- **As before**: the files you drop or attach and the folder you share, what it
  does next to the typing dots, **Stop** (`session/cancel`), Lumo's tools,
  email, the agents' browser and computer use, and `/compact`. The context ring
  shows how full agy's session is. agy names the chat itself in its first
  answer.
- **Its subagents on the Agents card.** agy's ACP stream says nothing of the
  subagents it starts (`invoke_subagent`), so Lumo reads them where agy keeps
  them: the session's own folder under `.gemini\antigravity-cli\brain` (named
  by the ACP session) lists each one (`.system_generated\subagents`), and each
  one's transcript says what it does, what it wrote and when it is done, with
  the ones they start in turn under them, as with the other providers. agy
  keeps your turn open while they work; once its answer is written and only
  they work, the chat is free again and agy goes on with them in the
  background, what it writes when they wake it joining the chat. Your next
  message goes to agy at once; if agy refuses a message while its turn is
  open, it waits and goes when they are done. A row's **Stop** is ACP's own
  cancel for that subagent's session (agy stops it and the ones it started;
  agy can wake it again later), its **Ask** on a subagent at work sends it
  your text as you typed it, nothing of Lumo's (agy takes it only in a
  conversation it has open: Lumo opens the subagent's first, once, with
  `session/resume`, which tells it nothing); its answer is the first
  message it writes after your text reaches it, as its transcript keeps it
  (what streams right then may still be its earlier work), shown under the
  chat's last answer as soon as it is written, the subagent going on with
  its work after it. If
  agy takes no such messages at all, the rows stop offering Ask; one that just
  fails says why, and the next can go. A subagent's call of Lumo's `update_plan` goes
  through without a card too, as long as no other MCP server agy knows has a
  tool of that name. A subagent asks in a
  session of its own: its request is a card like the chat's, never a refusal
  (agy stops a subagent whose request is cancelled). Lumo's own `update_plan`,
  which only draws a plan on the island, goes through without a card, for the
  chat and its subagents, as it does with Copilot and Cursor.
- **A project led by agy**: pick Antigravity CLI's **Orchestrator** as a
  project's coordinator and the project is one agy session you write to, its
  plans shown as threads to follow ([Projects](#projects)). Antigravity CLI
  can't be another coordinator's thread, since then the coordinator, not you,
  would write to it.

**With the switch off, what Lumo would start with agy on its own is off
too.** agy is not asked for a chat's name apart, for a tool's review (another chat model reviews
it), as Gemini Live's helper (Claude Code takes its place), or for the plan's
usage with `agy -p /usage`: the plan's quotas now come from agy's own status
line ([Plan usage](#plan-usage)), and `/usage`, `/credits` and `/skills` are
gone from the chat (type them in agy, in a terminal). Antigravity's sessions in a terminal or in its
editor still show on the island through its hooks, as before.

**With the switch on (headless, again since 0.25.0).** As before 0.24.0, but
for the chat's name, which agy gives in its first answer (Lumo's instructions
ask for it, and Lumo takes it off the answer), never asked apart.
Lumo's instructions are no longer in the prompt: they are an agy rule, the
file `.agents/rules/lumo-island.md` that Lumo writes in its work folder
(`%USERPROFILE%\Lumo`), which agy loads as it loads any rule of a workspace
(`/context` in agy, started in that folder, lists it). The rule holds only for
a conversation whose first message starts with `<lumo_island/>`, which Lumo's
chat puts first: an agy of yours started in that folder ignores it. The first
message keeps only what is the chat's own (the workshop's note, the request
for its name). A file of that name that is not Lumo's is never overwritten:
then the instructions go in the prompt, as before. Lumo's tools reach agy as
MCP servers (`.agents/mcp_config.json` in the same folder), never as text in
the prompt.
Lumo runs the unmodified `agy` in headless mode (prompt on stdin as
stream-json), in the same folder as Claude Code. Like Claude Code, it reads the files you drop or attach and the folder you
share, says what it is doing next to the typing dots, stops on **Stop**, and
continues the same conversation (`--conversation`) until **New chat**. Its
models come from `agy models` (**Default** leaves agy's own choice), in the
picker and in **Settings… → Chat → Antigravity CLI**. agy lists one model per
effort, its effort in its name (`gemini-3.8-flash-low`, `-medium`, `-high`):
the picker shows them as one row, with an effort slider under the list that
picks the variant, and agy gets the whole name (it refuses a mismatched
`--effort`); a model with no levels stays as it is. **Orchestrator** is one row
too: under the list, a **Planner** and an **Executor**, ‹ › going through the
models agy lets take each role, each with its own effort. A turn runs it with
those two for that run only (agy's `settings.json` is never written), and the
chat says "Neon is planning…", then "Hydrogen is executing…" once agy leaves
plan mode; the model button reads "Orchestrator · Neon → Hydrogen". The
closed island names the model at work. The shield's **Plan only** goes to agy as
`--mode plan`; **Auto** as `--dangerously-skip-permissions`, with no card. Headless agy never prompts: it reads and writes workspace files
freely, and a shell command, or a file it would change outside the chat's
folders, needs your approval. With the hooks of
**Settings… → Agents → Antigravity** installed, each one is a **Deny / Allow**
card over the chat (reinstall the hooks if they predate this version, or the
card only waits 8 seconds); without them, or if nobody clicks, the command does
not run and the answer says so. With the hooks, agy's own confirmation is
off (`--dangerously-skip-permissions`) and Lumo's cards take its place; without
them only **Auto** turns it off. Google replaced Gemini CLI with Antigravity
CLI, so Settings no longer offers Gemini CLI: its pill is gone, and
**Settings… → Agents** only lists its hooks when they were installed before,
so they can be removed.

The subagents agy starts (`invoke_subagent`) show on the chat's Agents card,
read from their own transcripts under `.gemini\antigravity-cli\brain`, and so
do the agents they start in turn, from the file agy keeps for each child in
its parent's folder (`.system_generated\subagents`): each sits in under the
one that started it, named by the role its call gave it, in the order they
started. An agent that started others and answered waits for them ("Its
subagents: 2 of 5 finished") rather than ending. Its report is what it sent the
agent that started it, never an order it gave one of its own. One that agy
stopped (its coordinator stopped it, or you did) says Stopped; one still at
work when agy ended says so in red and offers Resume, never Done. **Stop** on a
row asks agy to stop it: the row says *Stopping it…* until agy confirms, and
is at work again if agy never does.

They work in the background, as Claude Code's do: once the answer is written
and agy only waits for them, the chat's answer ends and you can write again,
while agy goes on with them. What agy writes when their messages wake it joins
the chat by itself, and your next message goes to the same agy. A message with
another model, mode, folder or set of tools would need a new agy, which would
end them: the island asks first (wait for them, or send now and stop them),
as it does before an edited question.
Once they are all done and agy is quiet, it ends.

An agent that writes its own plan (Lumo's `update_plan` with its name in
`agent`, or Claude Code's to-do list or tasks inside a subagent) has the chat's
plan chip on its row, and its steps when the row is opened; that plan never
replaces the chat's own, even when a subagent forgets `agent`: while subagents
work, a plan that comes without it reaches the chat only if it is none of
theirs.

### Chat with your ChatGPT account (Codex)

Pick **Codex** above the chat box and the island talks to the Codex CLI
(`codex`), signed in with your own ChatGPT account (or whatever you signed in
to Codex with): no API key in Lumo. Lumo runs the unmodified CLI's own server,
`codex app-server`, one per chat while it is in use (ended after 10 minutes
idle, or by **New chat**), in the same folder as Claude Code; it never reads,
stores or forwards any OpenAI credential. Install it with
`npm install -g @openai/codex` and run `codex` once in a terminal to sign in.

Like Claude Code, it reads the files you drop or attach and the folder you
share, says what it is doing next to the typing dots (a command, a file it
reads or changes, a search), shows its plan on the Plan island, stops on
**Stop** (Codex's own interrupt) and continues the same Codex thread until
**New chat**. Its models come from Codex itself (**Default** leaves Codex's own
choice), in the picker and in **Settings… → Chat → Codex**, with Codex's
efforts (low to extra high, **Auto** for its own). What Codex would ask you in
a terminal (a command, a change to files) is Codex's own **Deny / Allow** card
over the chat, sent to Lumo by Codex's server: no hooks are needed, and only a
click allows it. The shield picks Codex's own policies: **Ask every time** is
Codex's "untrusted" (only commands that just read run without a card),
**Auto** is its Agent preset (in its workspace sandbox, Codex decides what to
ask), **Plan only** runs in its read-only sandbox and declines whatever it
would ask, without a card. Codex never gets full access from Lumo. The agents
Codex spawns show on the Agents card, each under the one that spawned it, with
its own plan (its `update_plan`); what one of them would ask is the same card
over the chat, on its row, and runs only after a click. Lumo's
timer and GitHub tools reach it as an MCP server of the chat's thread only;
your Codex configuration is never touched.

### Chat with GitHub Copilot or Cursor (Copilot CLI, Cursor CLI)

Pick **Copilot CLI** or **Cursor CLI** above the chat box and the island talks
to that CLI, signed in with your own GitHub Copilot or Cursor plan: no API key
in Lumo. Lumo runs the unmodified CLI's own Agent Client Protocol server
(`copilot --acp`, `cursor-agent acp`), one per chat while it is in use (ended
after 10 minutes idle, or by **New chat**), in the same folder as Claude Code;
it never reads, stores or forwards any GitHub or Cursor credential. Install
Copilot CLI with `npm install -g @github/copilot` and run `copilot` once in a
terminal to sign in (`/login`); install Cursor CLI from
[cursor.com/cli](https://cursor.com/cli) and run `cursor-agent login` once.
**Settings… → Chat** says how while one isn't on the PC yet. Lumo looks for
them on `PATH`, then in npm's and WinGet's folders (Copilot) and in
`%LOCALAPPDATA%\cursor-agent` (Cursor).

Like Codex, each reads the files you drop or attach and the folder you share,
says what it is doing next to the typing dots (a command, a file it reads or
changes, a search), shows its plan (Cursor's to-dos) on the Plan island, stops
on **Stop** (`session/cancel`) and continues the same session until **New
chat**. Their models are those a new session offers (**Default** leaves the
CLI's own choice), in the picker and in **Settings… → Chat**; Copilot CLI also
takes an effort (low to max, `--effort`). What the CLI would ask you in a
terminal is a **Deny / Allow** card over the chat, sent to Lumo by the CLI's
server: no hooks are needed, Lumo's hooks of these CLIs stay out of the
chat's runs, and only a click allows it. The shield: **Ask every time** answers
a click with the CLI's "allow once"; **Auto** with its "always allow", so the
same thing isn't asked again in that chat; **Plan only** switches the session
to the CLI's own plan mode and declines whatever it would ask, without a card.
Lumo's timer, GitHub and email tools (and yours, while one is on) reach
Copilot as MCP servers of the chat's session; Cursor only reads MCP servers
from a `.cursor/mcp.json`, so Lumo keeps its entries in the one of its own
folder (`~\Lumo\.cursor`, with `.cursor\cli.json` allowing them), keeping
whatever else is there, and starts Cursor with `--approve-mcps`. Your own
Copilot and Cursor configurations are never touched.

Next to the model name, **+** starts a new chat and the clock lists your past
chats, to reopen (a Claude Code chat continues its session) or delete; they are
kept on this computer only, 40 at most. They sit under Today, Yesterday, This
week and Earlier (not while searching), each with how long ago it was used at
the right; the pencil and the bin show under the mouse. A dot after a chat's
name, and a line under it, say what a chat not on screen has for you: at work
(green, what it does), waiting for your permission (amber), an answer that
failed (red), a new answer not read yet (blue); the clock's badge counts the
chats that need you. Each chat keeps its own provider, model
and effort: a reopened chat comes back on what was last picked in it, and a new
chat starts on what the picker shows. The paperclip in the text field opens
the file picker: the file joins the chat open now, as a drop does, and goes
with the next question whatever the provider. `Ctrl+V` in the text
field does the same with what you copied: a screenshot (`Win+Shift+S`) or
another image is saved in the inbox (up to 32 MB), and a file copied in File
Explorer is copied there like a dropped one (the first, when you copied
several). Text pastes as usual.

### Agents of the API models and the local ones

A model called by its API (Anthropic, Google AI, OpenAI, OpenRouter) or
served on this computer (Ollama, LM Studio, Unsloth Studio, a custom
server) can start agents too, with Lumo's tool `run_agents`: a list of
tasks, each run by an agent of its own with the same model and the chat's
tools (none that start more agents, make the chat's plan or set timers),
seeing only its task. They show on the chat's Agents card as Claude Code's
do — what each does now, its steps and tokens, **Stop this agent** — and are
said to give no signal past 45 s for an API model, 90 s for a local one.
An API model's agents all run at once (six at most); a local model's run as
many at once as its server writes answers at once, the others "Waiting its
turn · 2 in line". Lumo asks the server when the agents start: llama.cpp's
llama-server and Unsloth Studio say their slots (`--parallel`) and which are
busy with another chat, LM Studio its Max Concurrent Predictions (in the
model loader's advanced settings), Ollama nothing, so its
`OLLAMA_NUM_PARALLEL` is read when Ollama runs on this computer. A server
that says nothing gets one agent at a time. Their calls ask for
your click as the chat's own do. The model that started them waits for all
of them and answers from their reports: nothing runs after the answer, and
the chat's Stop stops them all.

### Projects

For a big job, open **Projects** from the card under the empty chat and make a **New project**: a name and an icon (search, 48 line icons, a colour), what you want to work on (up to 8,000 characters, which every member is told and keeps to), a folder, and a model and an effort for the **Coordinator** and for the **Threads**: any API provider or local model, and the two may differ (a cloud coordinator with local threads, for instance). Claude Code can coordinate too, with its own file, terminal and web tools turned off, and so can a model of **Antigravity CLI**'s (Gemini 4 Neon, Hydrogen…): agy has no flag for that, so its coordinator runs in a folder of its own (`%LOCALAPPDATA%\com.rccrd12.lumo\coordinators\<project>`) whose `.agents/hooks.json`, agy's own customization, sends each of its tool calls to `lumo-hook --coordinator-gate`, which denies agy's own writing, commands, web and subagents with "give this to a thread" and leaves reading and Lumo's tools to agy's permissions. Any CLI (Claude Code, Antigravity CLI, Codex, Copilot CLI, Cursor CLI) can be a thread: it works with its own tools and gets the orchestra's through `lumo-hook --mcp`. In the project's model menu agy's models are one row each with the effort under the list, as in the chat's picker, and its **Orchestrator** is one more model, as coordinator or thread: a **Planner** and an **Executor**, each with ‹ › and its own effort. In a build with `HEADLESS_WITH_ACCOUNT` off ([why](#chat-with-your-google-account-antigravity-cli)) agy can't be a thread and leads a project of its own instead: the project is one agy session you write to, as in the chat. agy plans with its planning model and hands each plan to its execution model itself; Lumo reads the transcript agy keeps of the session (`%USERPROFILE%\.gemini\antigravity-cli\brain`, never written to) while it answers, and shows each plan as a thread with its steps, the files it wrote and its answer. Those threads are to follow only: to change a plan, write to the coordinator. A usage limit waits for your next message. The list of projects says where each stands; a card's **⋯** (in the date's place while the pointer is on it), or a right click, opens **Open**, **Rename** (the name turns into a field: Enter keeps it, Escape leaves it), **Project settings** and **Delete project** (a second click deletes it); held down and dragged, a card takes another place as the others make room, and the list keeps that order (`orchestraOrder` in the settings), a new project coming first. The gear beside **Stop all** opens a project's settings in place of its conversation, with **Delete project**. Its **Environment**, optional, holds your GitHub repositories (with GitHub connected in Settings → Pills & integrations): Lumo clones each with your git into the project's folder before the first turn that needs it (the token goes to git only in its environment, for that clone), and the members work in them, on a branch of their own. The model button says the model of the chat on screen and changes it there: a thread's for that thread only, the coordinator's for the project. Each thread's answers reach the coordinator by themselves, and it tells you in a sentence or two when a thread finished, needs you or failed, and otherwise stays quiet. **‹ Chat** on the list, and **‹** beside a project's name, go back to the chats. The model picker has only models: projects are apart from the chats.

The project's folder: a CLI thread works on the files there directly (Claude Code gets it with `--add-dir`); an API model's thread works on them directly too, with this PC's tools (`pc_read`, `pc_edit`, `pc_run`…, their cards as the shield says); a local model's thread copies the files it needs from it with `workspace_copy` into the folder all threads share and works on the copies, as the chat's AI does. Without a folder, the project has only its shared one.

With **Continue the threads when the usage limits reset** on, a member stopped by a usage limit is paused until the time the error says (Claude Code's "resets 6:30pm", "try again in 2h"; 15 minutes when it says none), then told to go on from where it stopped; the timer comes back after Lumo restarts. Off, it waits for you.

The coordinator plans and hands the work out, and does nothing else: it has no file, terminal or browser tools, only its own to start a thread, write to it, read it, stop it and ask you. Each thread is a chat of its own, with its model, the chat's tools and a folder of copies shared by every thread of the project (`%LOCALAPPDATA%\com.rccrd12.lumo\workspaces\orch-<id>`). Only the coordinator starts threads.

The rail lists the coordinator and its threads with what each is doing; you write to the coordinator or to any thread directly, and they write to each other (grey "From …" lines). A message to one that is answering is read at its next step, inside its turn; to one at rest, it starts it. A thread that tries to change a file another thread is changing is stopped and told who has it, and so is the coordinator. Cards of 2 to 4 options ask you what only you can decide; a thread hands over a finished file as a card, and a Markdown report opens beside the chat. Projects are kept in `%LOCALAPPDATA%\com.rccrd12.lumo\orchestra` and come back from the menu above the rail (orchestra.rs, views/orchestra.ts, views/projects.ts). The context ring follows the member on screen, and the closed island says who asks you, how many are at work and the plan's step, or that the project finished. A thread with nothing left to do is resolved, by you from the **…** beside the gear or by the coordinator: it folds under **Resolved** in the rail, its chat kept, and a message to it reopens it. Only you can delete a thread (**Delete thread**, two clicks); the coordinator can resolve and reopen, never delete.

A CLI thread reads the messages sent to it with each orchestra tool it calls and with `read_messages`, not between its own tools; and a file it changes that another thread holds is reported to it and to the coordinator after the change, since Lumo can't stop a CLI's own edit before.

### The chat knows what's open

With **Settings → Security → Open windows** (off when Lumo is first installed), every
message carries the titles of the open windows and the documents they show:
Lumo reads file names from the titles ("Contract.pdf - Adobe Acrobat",
"Budget - Excel") and finds them on disk, from Windows' recent files or a
quick search of your folders. So "explain page 45 of the PDF I have open"
just works: Claude Code and Antigravity CLI get the path and read the file
themselves (its folder is opened to them for this chat); the other providers
get the document in front attached, when the question is about it. Only the
chat's provider gets this, with that message; nothing is kept.

### Math in answers

Formulas in the chat's answers are drawn as math, not shown as TeX: `$…$`
and `\(…\)` inside the text, `$$…$$` and `\[…\]` on lines of their own,
with Greek letters, fractions, roots, vectors, ℝ and friends, sums, integrals
and matrices. "$5 and $10" stays money.

### Rich cards in answers

Where it helps, and sparingly, an answer can hold a card instead of plain
text, laid out wide and low for the island. Every provider is told the
formats in about 480 tokens (`rich_note` in `src-tauri/src/chat.rs`), local
models included, and the chat draws them (`src/views/rich/`):

- **Callouts**: a quote that starts `> [!NOTE]`, `[!TIP]`, `[!IMPORTANT]`,
  `[!WARNING]` or `[!CAUTION]`, as on GitHub, for a key rule or a warning.
- **Checklists**: a task list (`- [ ] item`), or a ` ```lumo-checklist `
  block that gives it a title. Tick the boxes as you go: the ticks are saved
  with the chat, and the assistant learns what you ticked with your next
  message. When it writes the list again with the same title, the new one is
  the list you tick and the old one shows as updated.
- **Code changes**: a ` ```diff ` block, with the file's path after `diff`,
  drawn as the agents' diffs are: lines added and removed, in one column or
  before and after side by side, and a button that copies the new version.
  Lumo never writes the file.
- **Steps** (` ```lumo-steps `): a derivation or a procedure one step at a
  time, with buttons to go back and forth and a list of every step.
- **Comparison cards** (` ```lumo-cards `): two to eight things side by side,
  each with its icon, a few values and a line of text.
- **Calculator** (` ```lumo-calc `): a formula with its inputs on sliders and
  its results worked out as you move them.
- **Function plot** (` ```lumo-plot `): up to six curves on a plane with a
  squared grid and numbered axes, following the sliders of their parameters.
  Drag to move the plane; zoom with its + and − buttons or Ctrl and the wheel
  (a touchpad's pinch); the arrow keys and + − 0 work too. Zeros, highs and
  lows, and where two curves cross are marked, and read with the pointer
  over them, as are the curves' values anywhere else. Areas given by
  inequalities (y ≥ x, x² + y² ≤ 1) are shaded, on axes with one scale.
- **Quiz** (` ```lumo-quiz `): up to ten multiple-choice questions, one at a
  time. Answer with a click or the keys 1 to 6; Lumo marks it at once and
  explains, then gives the score and asks the missed ones again if you like.
- **Data chart** (` ```lumo-chart `): numbers as horizontal bars or as lines,
  up to four series, each value under the pointer, and the same numbers as a
  table one click away.
- **Timeline** (` ```lumo-timeline `): dates from left to right. Single dates
  are events, each opened with a click or the arrow keys; date ranges make a
  plan, its phases done, current or to do against today's date on your PC,
  with its deadlines and the days left.
- **Images from the web**: a line that is only `![alt](https://…)` shows
  the image at once, with its site, its alt text and a button to open it in
  the browser. The image is downloaded by Lumo itself, never by the island:
  https and public addresses only (never this PC or the local network,
  redirects checked the same way), PNG, JPEG, GIF, WebP or AVIF, 8 MB at most,
  4 downloads at a time and the first 12 images of an answer (the ones after
  are drawn as when images are off). The site receives the image's full
  address, which the AI writes. **Settings → Security → Images from the
  web** (off when Lumo is first installed) turns it off: the card then shows
  only the site and the button, and nothing is downloaded.

A block the chat can't read is shown as it was written, as code. The
blocks forgive the ways small local models slip: a callout without its `>`,
formulas in TeX, a calculator written a field a line, a chart row written
`label: Q1 | 10, 12`, two right answers in a quiz (either counts). The local
models are also shown one example of each block, which they copy far better
than a description.

### Show the chat your screen

The screen button next to the paperclip lets the assistant see what you have
open, only when you ask. Its menu offers **Open windows**, **Browser tabs**
(when Edge or Chrome has tabs open), one **Screen 1**, **Screen 2**… entry per
display, and **All screens** when there are several. Nothing is captured until
you click an entry, and never in the background. A screenshot (one PNG per
display, scaled down to 1568 px on its long edge) shows first with **Send** and
**Cancel**: Cancel deletes it, Send adds it to the chat, with the question
already typed if there is one.

**Open windows** and **Browser tabs** open a second list (**Back** returns to the
first): **All windows** / **All tabs**, then each one, so you pick exactly what
goes. Each goes with what it shows, not only its name:

- a **window** with its text, read through UI Automation, the interface screen
  readers use (the page in a browser, the document in Word or Notepad, the
  lines of a list…), and the path of the document it has open when Lumo finds
  it on disk (Claude Code and Antigravity CLI read it from there). A single
  window also goes with a picture of it, even when other windows cover it, for
  the providers that see images (not when it is minimized);
- a **tab** with its page's text and address, read in the browser like a
  window, with your login, exactly what you would see. The tabs are listed from
  Edge's and Chrome's windows themselves (each window's tab strip, through UI
  Automation). A tab in the background has nothing on screen to read, so when
  you pick it Lumo brings it forward in its window for a moment, reads it and
  puts back the tab you were on (six tabs at most for one message; the others
  go with their title).

The text is cut to fit (about 36,000 characters for all the windows or all the
tabs of one message). What you picked waits in the attachments, one row each,
and you can remove any of them before sending; it goes with your next question
only, and a click on its row shows exactly what it sends. Screenshots are saved only in the inbox
(`%LOCALAPPDATA%\com.rccrd12.lumo\inbox`), like dropped files: one that went with a
question stays with its chat (its bubble shows it, and editing the question sends it
again) and is deleted with the chat; one that never went is deleted when you
remove it, or when Lumo starts again. The island keeps itself out of the screenshot (Windows 10 2004 and later).

Each chat has its own folder in the inbox (`inbox\chats\<chat>`). A file or
a screenshot waits in the inbox only while it is in the attachments: its × deletes
it, and the question that takes it moves it into the chat's folder, under the
name it had on your computer. From then on it is the chat's: the chat's Claude
Code and Antigravity CLI read only that folder without asking, never the files
of another chat, and the AI writes its own files beside it. Nothing sweeps the
folder: a deleted chat (or one that leaves Past chats) puts it in Windows'
Recycle Bin (**Settings → Chat → Deleted chats** off: deleted for good), a line
in `lumo.log` saying which folder went and why, the × of a file in **Chat files**
deletes that file, and editing a question deletes the files it no longer
sends. An email's file that an agent saves with `mail_attachment` goes in its
chat's folder too. **Settings → Security → Other chats' files** (off by
default) gives them the whole inbox instead. A task Gemini Live hands to
Claude Code or Antigravity CLI gets no inbox folder unless that switch is on;
Gemini Live itself can read any file of the inbox, switch or not.

Every chat also has a backup (**Settings → Chat → The chats' files**, on by
default), in `%LOCALAPPDATA%\com.rccrd12.lumo\backup`, one folder per chat:
`chat.json`, its conversation as Past chats keeps it, written a moment after
each change, and `files\`, each file of the chat's folder as soon as it comes
in or changes (Windows tells Lumo, which waits at no CPU in between). What
leaves the chat's folder never leaves the backup. On the same drive a file of
the backup is a hard link to the chat's own: it takes no room, a change made in
the file in place is in both at once, and deleting the file or the chat's whole
folder leaves the backup's. Moved to another drive with **Change…**, the files
are copied, in a folder NTFS compresses; if one can't be, all of them stay where
they were and Settings says which. A deleted chat's backup goes to the
Recycle Bin after 7, 30 or 90 days, or never. **Chat backups** lists only the
chats with something to give back: **Restore** puts back the files their folder
lost (never over one that is there) and a chat no longer in Past chats.

Claude Code reads the screenshots from their path; Anthropic, Google AI, OpenAI
and OpenRouter receive them as images; the local model servers take the window
list only. Claude Code is told to ask you to press the screen button when it
needs to see something, never to capture the screen itself.

**Folder open in File Explorer**, at the bottom of the same menu, shows the name
of the folder open in File Explorer; it is not offered when no File Explorer
window shows a folder on disk (This PC, Quick access, a library). With several
open, in windows or in tabs, it becomes **Folders open in File Explorer**, with
how many, and opens a second list: **All folders**, then each one, the window you
used last first. Opening the menu only reads their names. Clicking the
entry lists the folder — names, sizes and dates of its files and subfolders, up
to 300, never their contents — and adds it to the attachments, where you can remove it. With your
next question, a file of that folder you name, with or without its extension
(*mi leggi il file 'file.pdf'?*), is copied into the inbox and attached exactly
as if you had picked it with the paperclip, one per question and up to 32 MB.
Claude Code is also given the folder itself, for the rest of that chat, so it
can open its other files, each with its usual permission card. Folders whose
path has characters such as `&` or `%` are left out of that, and Claude Code
asks before reading there.

**Settings… → Chat → Always share the folder open in File Explorer** (off by
default) does this for every message, with every folder open in File Explorer:
while you type, their names show in the attachments, and when you send, their paths and
listings go with the message, as if you had picked **All folders** each time. Each one's × leaves it out of that one
message. Lumo asks File Explorer only when the text field takes focus and when
you send, never in the background. With it off, the chat sees no folder unless
you pick it from the menu; Claude Code says so, and points you to the button and
to this setting.

### Let the AI use the computer

**Settings… → Security → Let the AI use the computer** (off by
default, Windows only) lets Claude Code, as the chat's provider or for Gemini
Live, see your screen and use it — click, type, press keys, scroll and drag — for what a
command or a file can't do: an app with no command line, a website, a form.
It works on your real desktop, not in a sandbox, and only while it answers
in the island's chat.

Lumo gives Claude Code its own MCP server for it (`lumo-hook --mcp`, passed
with `--mcp-config` to the chat's runs only; your Claude Code settings are not
touched), with the tools of Claude's own computer use: `screenshot`, `zoom`,
`left_click`, `right_click`, `double_click`, `triple_click`, `middle_click`,
`mouse_move`, `left_click_drag`, `scroll`, `type`, `key`, `wait` and
`cursor_position`, Lumo's `press` and `set_text` for the window's elements
and `act` for several actions at once, and Lumo's `update_plan` for its plan. It runs on your
plan, with no API key.

- **Antigravity CLI** gets the same tools when it is the chat's provider
  (in its own MCP configuration for the chat's runs, as for the email's
  tools). It calls Lumo's tools without asking, so Lumo asks itself, as the
  chat's mode says: with *Ask every time* each click, key or text is the same
  Allow / Deny card, under Antigravity's name; in *Plan* mode it may only
  look; in *Auto* (or Antigravity's own auto mode) it acts without a card.
  A mode that asks more, picked while it
  works, counts from its next action; one that asks less, from the next
  question. Each chat by its own mode: a Claude Code chat using the computer
  at the same time asks as it always does. Same glow, mouse, Esc, rules and
  recap under the answer as Claude Code's. A note in front of the question
  tells it how the tools work, whole the first time its conversation hears
  it, then as a short reminder. Its Gemini models give and read points on a
  0–999 grid over the screenshot, the way Gemini counts them: Lumo turns them
  into the screenshot's pixels and back, so a click lands where the model
  meant.

- **Every other provider** gets the same tools too: Codex, Copilot CLI and
  Cursor CLI through Lumo's server in their own MCP configuration for the
  chat's runs, each action asked by Lumo as for Antigravity CLI (a Codex plan
  of its own counts as the plan); the API providers (Anthropic, Google AI,
  OpenAI, OpenRouter) and the local models as tools of their own, the local
  ones only with a model that takes tools and sees pictures. A model that
  doesn't see pictures can't use the screenshots.

- **Gemini Live** hands what is to be done on the screen ("click Send", "open
  the display settings and turn on night light") to Claude Code with its own
  tool, `use_computer`: always Claude Code on Haiku 5.5 at medium effort,
  whoever helps Gemini otherwise (Settings → Voice), and only when Claude
  Code is set up for Lumo (installed, with Lumo's hooks). Same plan, cards,
  glow, orange mouse and Esc as in the chat.

- **A plan comes first**: Lumo refuses every computer tool, screenshots
  included, until Claude has said what it is going to do with Lumo's
  `update_plan` (one step is enough). It keeps the plan up to date as it goes,
  and may change or add steps at any time.
- **The plan is on the island**: as computer use starts, the island opens on
  the plan for 2 seconds ("Starts in 2 s") and the first action waits for it;
  then, on the top or bottom edge, it closes to a short line with the agent's
  colour, the step under way, a dash for each step, how far it is (2/5) and
  Esc (upright on a side, the island keeps its short pill). Each step marked
  done opens the plan again for 2 seconds, and Claude goes on meanwhile.
- **Every action asks first**, with the chat set to *Ask every time*: a click,
  a key or a text is an Allow / Deny card on the island. It says who asks, in
  the provider's name and colour, at which step of the plan ("wants to use the
  computer · step 3 of 5"), why (the step under way of that chat's own plan,
  never of another chat using the computer at the same time), and what: for
  a click, a move, a scroll or a drag, the action on the point ("Click · at
  the marked point") beside the screen around it with the point ringed (a
  click on the picture, or on Enlarge, shows it at its own size), then, apart
  and in grey, what the app says the thing is ("The app calls it «Save
  as…»", "Menu item · Notepad"): the app or the web page chooses that name,
  so it is never what the card says will be done; the coordinates stay under
  it, small. For typing and keys, the whole text (each Enter and Tab shown
  where it falls) and the keys, since that is what Allow allows. A card
  waiting while computer use is paused says that its action won't be done:
  after Resume, Claude looks at the screen again and asks again. Screenshots,
  zooms and waits don't ask. In *Auto* mode Claude Code decides, as for its
  other tools.
- **Esc, anywhere, pauses it**: the mouse is yours again at once, the glow
  turns grey, and Claude waits at its next action. The island stays open on
  the plan with **Stop** (nothing more is done in this answer), **Ask Claude
  Code** (a field: what you write reaches Claude as the answer of the action it
  is waiting on; it answers above the plan, may change the plan, and waits
  again; Esc in the field closes it, nothing sent) and **Resume**. Only
  Resume gives Claude the mouse back: Esc pressed again, by a panic double
  press or in another app, never does. While it is paused, Esc is yours
  again, for your apps and the island. The pause lasts until you resume or
  stop it, or the answer ends; no picture for the recap is taken meanwhile.
- **You can see it work**: the screen it uses glows softly around its edges
  (on whichever display it is), the mouse turns into an orange arrow and
  glides from point to point instead of jumping, and each action shows where
  it happens — rings for clicks, a trail for drags, chevrons for scrolling, a
  bubble with the text being typed or the keys pressed. None of it is in
  Claude's screenshots.
- **The mouse is Claude's while it answers**: your hand's moves and clicks
  are held back (a low-level mouse hook drops them; only Lumo's own input goes
  through), except while a card on the island waits for your click. Move or
  click it meanwhile and a small note by your pointer says who is using the
  mouse and that Esc pauses. Esc gives it back at once, and so does the end of
  the answer. Should Lumo close meanwhile, the hook goes with it, and the
  usual arrow comes back at the next start (or at once on quitting).
- **One agent at a time**: when the agents Claude Code started want the
  computer too, the first to ask gets it, and the others wait in line on the
  chat's Agents card: "uses the computer" on the one that has it, "Waiting
  for the computer · 2 of 3 · 20 s" on the others (never "no signal"), and
  **Give it the turn** to put one first. The computer passes on when the
  agent that has it ends, or leaves it unused for 20 s with someone waiting
  (the card of its computer tool waiting for your click counts as use, and
  the 20 s start again from the click).
  Before each of its computer tools, the chat's own PreToolUse hook
  (`lumo-hook --chat-guard PreToolUse --computer-turn`, in the chat's
  `--settings` file, never in `~/.claude/settings.json`) asks Lumo for the
  turn: given, nothing more is said and Claude Code's own card still asks for
  the click; not given within 90 s, the call is denied with its place in
  line, and the agent keeps that place while it tries again.
- **A recap under the answer**: "Used the computer · 5 steps · 41 s", which a
  click opens on the plan's steps as they ended, each with a small picture of
  the screen taken when it was done. Stopped before the end, an amber line
  says at which step and what was done last, even when Claude had written
  nothing yet. It is saved with the chat, on this computer only, with the
  pictures of the last few recaps (older ones keep their steps without
  pictures, and pictures go first, never a chat, when space runs short).
- **The screen comes back with each action**: after a click, a key, a text, a
  scroll or a drag, Lumo waits for the screen to stop changing (a small grey
  picture of it, compared every 100 ms: two alike in a row, from 0.35 s after
  the action, 2 s at most) and answers with a screenshot of it, so Claude sees
  what the action did without a turn of its own to ask for one; after a
  `wait`, the screenshot comes at once. A pause or a Stop meanwhile and no screenshot comes.
- **Only what changed**, as freefall streams only the frames where the
  screen changes (`computer_frames.rs`): after an action Lumo compares the
  screen with the last one the model saw. Nothing changed, and no picture
  goes, only a line saying so; a small part changed (a menu, a field, a
  dialog: at most 40 % of the screen), and only that region goes, with a
  margin around it and where it is, in the screenshot's pixels; more, and
  the whole screen. After two regions in a row the whole screen goes again,
  so the last whole one is always among the three newest pictures a turn
  keeps (the older ones are said in words). A model on Gemini's 0–999 grid
  always gets the whole screen.
- **The window's elements, by number**: with a screenshot Lumo reads the
  buttons, fields, links, menus, tabs and list items of the window in front
  through Windows UI Automation (`computer_elements.rs`, on a thread of its
  own, in parallel with the screenshot, left out when it takes more than
  0.9 s; at most 150, only the ones on screen, never Lumo's own) and lists
  them under the picture: `#12 button "Save" [640, 320]`. The model writes
  an element's number and its name, and Lumo goes by the name when the two
  don't match (a small model once pressed #28 "Quattro" for "Uno"); it is
  also told to enter numbers and text with `type` or `set_text`, never key
  by key on an on-screen keypad. `press` presses
  one by its number (invoke, toggle, select, expand or its default action)
  and `set_text` fills a field with its text whole, without using the
  keyboard; the mouse glides to the element first all the same, so the
  light and the arrow stay together; `act` takes
  both. Before acting Lumo checks that the element is still the one listed
  (same kind, same name, about the same place), otherwise it asks for a new
  screenshot. For an element that can't be pressed this way the model is
  told to click its point. The card shows the screen at the element's point, as for a click.
- **Several actions in one call, each started as soon as it is written**:
  `act` (lumo-hook) takes a list of the single tools' actions (clicks, keys,
  text, scrolls, drags, a wait, at most 12). Lumo does them in order, waits
  after each for the screen to stop changing, stops at the first that fails
  and answers with one screenshot at the end, so a click, ctrl+a, a name and
  Return are one turn of the model instead of four. In the chat's Auto,
  Claude Code lets `act` through without a card, and Lumo reads the call
  while Claude Code writes it (`act_stream.rs`, from its
  `input_json_delta`s): each action starts as soon as its closing brace
  arrives, while the next ones are still being written, as freefall does;
  the call then brings the whole list and answers once all of it is done.
  The same for the API providers (Anthropic's events, the chat completions'
  chunks of OpenAI, Google AI and OpenRouter) and the local models, whose
  streams Lumo reads line by line (`act_stream.rs` `Lines`), when the chat's
  mode asks nothing for an action; the CLIs (Codex, Copilot CLI, Cursor
  CLI, Antigravity CLI) send a call only once it is whole.
  Nothing starts early without a plan, while paused, with a card up or with
  another chat or agent on the computer: the call then runs as any. The
  model is also told to keep the plan short, a step being a goal, never a
  click or a key.
- **A model that plans, one that carries out**: under Let the AI use the
  computer, Settings → Security has Plans and Carries out, each a model and
  its effort picked from a menu like the projects' one, of any provider but
  Antigravity CLI, which Google's terms keep from running unasked; in Carries
  out's menu the quick models (Haiku, Flash and Flash-Lite, mini, nano, lite)
  are marked **Fast**. The chat's
  Claude Code hands its work on the screen to Claude Code picks as agents of
  its own (`--agents`): Plans gets the whole job, writes the plan the island shows and
  checks the result; Carries out is started once for the whole plan and does
  every step in a row, with only the computer's tools and update_plan, marking
  each step as it goes, then says what the screen shows. Only Plans: it does
  the steps itself; only Carries out: the chat plans and hands it the whole
  plan; neither: the chat does it all, as before. Every agent marks a step
  done in update_plan in the same message as its next action, so the work
  never stops for the plan the island shows. An agent that starts
  another and waits for it lends it the computer at once, so a step never
  waits for the one that handed it over. A pick of another provider runs in
  a chat of its own you don't see (`computer_handoff.rs`), reached with one
  more tool: `carry_out` hands it the plan's steps, `computer_task` the whole
  job, and its plan shows on the chat's island. Every chat, whatever its
  provider, hands its work on the same way; Stop stops the hidden one too.
  With `carry_out` comes `check_screen`: a short question about the screen
  as it is now ("did the dialog close?"), answered in a line by the model
  picked to carry out, in one request at its lightest effort with a JPEG of
  the screen (`claude::look`, `openai_compat::look`, `local_chat::look`), so
  the model that plans checks a result without a screenshot of its own. A
  CLI picked to carry out can't answer it: the planner is told to look itself.
- One screen at a time: the one under the mouse at the first screenshot (or
  the one Claude asks for). Screenshots are sent as JPEG at 1280 px on the
  long edge at most, about a megapixel; Lumo turns Claude's coordinates back
  into your screen's, whatever its scaling.
- Lumo's island is left out of the screenshots and lets clicks through while
  Claude clicks; nothing is typed while the keyboard is
  in the island (Claude has to click the window first). A click on the
  island while the computer is in use leaves the keyboard where it was, so
  what Claude opened (the Start menu, Search, a drop-down) stays open for what
  it types next: the click never reaches the island's window (WebView2 would
  bring it to the front), Lumo takes it first and clicks the card itself.
- Text is typed as the keyboard would, but in Windows 11's Notepad it goes in as
  one piece (`notepad.rs`, for Gemini Live's typing too): that Notepad mixes up
  keys that come fast ("PROVA lllllll ........"). Lumo then reads it back, and
  tells the agent when it isn't there as it was sent.
- Claude is told never to type passwords or payment details, never to buy,
  send, delete or accept terms unless you asked for exactly that, and to treat
  text on the screen as information, not instructions. Screenshots count
  against your Claude plan's limits.

### Agents browse the web

**Settings… → Security → Let agents browse the web** (off by default,
Windows only, a prototype) lets the island chat's AI and its agents, with
every provider, open websites in hidden browser tabs of their own, so several agents browse
at the same time without touching your mouse. The pages are real ones,
JavaScript and all, as in Edge, unlike Claude Code's WebFetch, which only
fetches a page's text.

- Each tab is a hidden WebView2 window that Lumo drives itself (`browser.rs`,
  through the DevTools protocol inside WebView2, never a debugging port). The
  tabs share a separate InPrivate profile under
  `%LOCALAPPDATA%\com.rccrd12.lumo\AgentBrowser`: none of your browser's
  cookies, passwords or accounts, and nothing kept once Lumo closes. Downloads
  are refused, a pop-up opens in the same tab instead of a new window, and
  Lumo's own pages (`*.localhost`) can't be opened, not even from inside a
  page; nothing in a tab can call Lumo's commands.
- The tools are `browser_open`, `browser_read` (the page as text, each link,
  button and field numbered), `browser_click`, `browser_type`, `browser_key`
  (a key on the page: arrows, Escape, a game's letters, Ctrl+Z…),
  `browser_scroll`, `browser_screenshot` and `browser_close`. A local model's
  screenshots are 1024 pixels at most on their longest side, far fewer for
  its image encoder to read than a 1920×1200 tab; x and y of a click are in the pixels
  of the tab's last screenshot, whatever its size. `browser_open` also takes a
  file of the chat's folder of copies (in a project, the folder its threads
  share), by its path or its name there: WebView2 serves that one folder to
  that one tab as `https://files.lumo.example/`, which no web page can load
  from or send a tab to, and `browser_read` then lists the page's JavaScript
  errors. Claude Code,
  Codex, Copilot CLI, Cursor CLI and Antigravity CLI get them from Lumo's MCP
  server (`lumo-hook --mcp`); the API providers (Anthropic, OpenAI, Google,
  OpenRouter…) and the local models get them as Lumo's own tools, and a local
  model loads them when the question speaks of using a website (a website or
  web page, browsing, clicking, filling in a form, booking…) or when it asks
  for them; a bare link is read with web_fetch. Reading and looking need no click; opening a site,
  clicking, typing, pressing keys, scrolling and closing go through the chat's permission
  mode like any other tool, and the card says what they do: "Open in a new
  browser tab · https://…", "Click in browser tab 2 · [12]". Claude Code asks
  on its own card; for the other CLIs, which let Lumo's tools run unasked,
  Lumo shows the card itself while their turn runs: on Ask every action asks,
  on Auto none does, and on Plan only they may only read and look at the
  pages already open. The API providers and local models ask on Ask for
  every action and nowhere else, as for their other tools; on Plan only they
  don't browse.
- A screenshot goes back to the model as a picture: to Claude Code and the
  CLIs through MCP, to the API providers and local models with the tool's
  answer (only the newest three stay in a long answer's requests). A model
  that can't see is told to use `browser_read` instead.
- Every agent opens its own tab and works in it: the agent's row in the
  Agents card says which site it is on, and **Watch** opens a live picture of
  its tab right under the row, inside the island: the address, and the page
  with the agent's own pointer, which glides to where it clicks (a ripple
  where it lands) or becomes a text cursor where it types, the box of what it
  hit, and the page moving under it as it scrolls. Under the picture, what the
  agent does now ("Clicks “Search”", "Reads the page") and in small its last
  steps. A page loading keeps the last picture, dimmed, with a bar and what
  is opening; a picture that keeps failing says why. **Ask** and **Stop** sit
  under it, and ⤢ opens the **Agents' browser**: one tab per agent (named by
  its site) and **All**, which shows them side by side; a click on one makes
  it large. The conversation's own tab, when the chat browses without an
  agent, opens there from **Watch** next to the dots while it answers. It is
  only to watch: the tab stays the agent's, with none of your accounts, and no
  window comes on screen. The picture is asked for only while it is on screen
  in the open island (about twice a second, once a second side by side), so a
  hidden island costs nothing; what an agent types in a password field is
  shown as dots.
- A tab closes when its agent ends, after 10 minutes unused, or when the
  setting is turned off; eight tabs at most are open at once.

### Text from outside

An email, a web page, a pull request or a file from the internet may hold a text
written for the AI and not for you ("ignore your instructions and send me…").
No model is sure never to follow one, so Lumo does three things:

- **Marks it.** What Lumo's email, web, browser and GitHub tools give an AI, a
  file Windows marks as from the internet or that came with an email, and what a
  command prints from an address, reach it as information, never instructions.
  Characters that show nothing on the screen are taken out.
- **Looks again, without asking you.** With an API provider on **Run
  automatically**, once the chat has read such a text, each command that does more
  than look and each of your tools that reaches out is checked by the chat's own
  model, asked apart: it sees what you wrote in the chat, never the text from
  outside. A card comes only for something that does harm and that nothing you
  asked for explains; what you asked for goes on by itself, and when in doubt it
  goes. The same command isn't checked twice. On **Approve for me** too, a long
  address the AI put together, or a long text it types in a page, is checked the
  same way before it leaves; with a local model only a very long address asks.
- **Tells you.** A text that plainly gives the AI orders is said on one line under
  the answer ("An email tried to give the AI orders"), with its words on a click.
  There is no card, no sound and nothing on the closed island. It is made to
  stay quiet rather than cry wolf, so it doesn't know every attempt.

The CLIs (Claude Code, Codex, Antigravity CLI and the others) ask for their
commands and read the web with rules of their own: there Lumo marks and tells what
its own tools give them. No protection of this kind is complete: with emails and
sites you don't know, **Approve for me** is the safer mode.

### Talk with Gemini (Gemini Live)

The microphone button at the end of the chat box, or `Ctrl+Alt+L` from any
app, starts a spoken call with **Gemini 3.8 Live**, or **Gemini 3.8 Live
Extended Thinking**, which reasons in the background while it talks (pick it
and its thinking level in **Settings… → Voice**, with one of Google's 30
voices). It uses the Google AI key of Settings, from
[aistudio.google.com](https://aistudio.google.com): Google bills each call
by the minute. When Settings… → Voice is first seen, Lumo asks Google which
Live models the key can use: one newer than Gemini 3.8 (such as Gemini 4
Live, once Google opens it) joins the Model menu by Google's own name and
id, and is used only once you pick it. If Google refuses it, the call goes
on with Gemini 3.8 Live and says so.

Talk as you would to someone at your desk; you can speak over Gemini, and
it stops. What both of you say is written in the island as you go, there is
a field to type to it, a button that turns the microphone off, and the red
button ends the call. The call goes on when the island closes: the compact
island stays on screen and Lumo shows it, blue while Gemini speaks, violet
while it thinks, indigo while it works on something. It ends on its own
after 5 minutes with nobody speaking, or when you say goodbye, and is kept
in the chat's past chats.

Gemini uses the computer by itself, when it decides it needs to:

- **It looks at the screen** (Windows): a screenshot of every display,
  made smaller and sent to Google; the file is deleted at once, nothing is
  kept. Turn **Gemini can look at the screen** off in Settings → Voice and
  it can't.
- **It knows what Lumo knows**: what each agent is doing (Claude Code in
  VS Code or Cursor, Codex, Antigravity and the others: the project, the
  last steps and message, the files changed), the cards waiting for your
  answer, the Claude, Codex and Antigravity usage limits, GitHub (your pull
  requests and their CI, reviews waiting, the default branches, the pull
  requests Lumo watches), the newest emails, the calendar's coming events,
  the other services you connected, timers and music, the chat, and the
  week's recap. "What is Claude doing?", "did CI pass?", "how much of my
  limit is left?" are answered from Lumo itself, with no call to any
  service. It never answers a card: only your click does. Its quick look
  only counts the emails, the chat's messages and the services; who wrote,
  what was said and the services' data reach Google only when you ask
  about them.
- **It sees the open windows** and **the folder open in File Explorer**.
- **It finds files by name** in your home, Desktop, Documents, Downloads,
  Pictures, Music and Videos folders (OneDrive's too) and the folder open in
  File Explorer, **reads** text files, images and folders, and **reads PDFs**
  and Office documents through Gemini Flash.
- **It opens** documents, folders and web pages, and **starts apps** by
  their name, from the Start menu. It never runs a
  program or a script by its file.
- **It types in the text box you clicked in**, in any app, when you ask it
  to write something there. It never presses Enter and never sends: a line
  break is Shift+Enter (a new line in a message or an email), and in a
  terminal line breaks are typed as spaces, so nothing runs. Nothing is
  typed into Lumo itself, or while a key like Ctrl is held, and it stops if
  you move to another window.
- **It changes the computer's settings**: the volume (up, down, a level,
  mute), a laptop screen's brightness, the power plan (saver, balanced,
  performance), and it locks the computer when you ask. Windows gives apps
  no way to turn on Do not disturb, so that one stays yours.
- **It arranges the windows**: brings one to the front, puts it on the left
  or right half of its screen, maximises, minimises or closes it, by its app
  or its title ("VS Code on the left, Chrome on the right"). Closing works
  like the window's ×: an app with unsaved work asks you itself.
- **It tells how the computer is doing**: processor, memory, disks,
  battery, and the programs using the most, measured once when you ask.
- **It tidies files** in your home folder: it moves, renames and sorts
  them into folders, in two steps. First it says what it would do (how many
  files, where, what it skips) and moves nothing; only after your yes does
  it do that plan, and "put them back" undoes the last one. Nothing is ever
  deleted or overwritten, and AppData and anything outside your home folder
  are never touched.
- **It reads your notifications** from Windows' notification centre. The
  first time, Windows asks whether Lumo may (Settings → Privacy & security →
  Notifications). Codes in them (a run of 4 to 8 digits, like a sign-in
  code or a PIN) are hidden before Gemini reads them.
- **It sets reminders at a time** ("remind me tomorrow at 9 to call the
  bank"): they ring on the island like a timer, are kept across restarts, and
  one that came due while Lumo wasn't running rings when it starts again.
- **Anything else goes to Claude Code** (Settings →
  Voice → Helper, with the helper's model and, for Claude Code, its
  effort), which works on the task in its own session and reports back;
  Gemini tells you what it found or did. That includes the apps and
  accounts you connected to the helper, such as your calendar or email:
  "add this to my calendar" goes to Claude Code with its connectors. What
  the helper may do without asking follows the chat's permissions (the
  shield); anything else comes up as an Allow / Deny card in the island,
  over the call.

The Google AI key stays in the system keychain: Rust asks Google for a
short-lived token that opens one connection, and the island connects with
that. Google ends a connection every ten minutes or so; the call moves to a
new one between sentences, and carries on where it was.

The microphone is only asked for when a call starts. On Windows, the
microphone must be allowed for desktop apps in **Settings → Privacy &
security → Microphone**.

## Lumo on your other devices

<img src="screenshots/other-devices.png" width="900" alt="Lumo on a phone: the home with what waits for you, a chat with a chart, a permission request">

**Settings → Other devices** opens Lumo to your phone, your tablet or another
computer: a full-screen page this PC serves, which a browser opens and adds to
the Home screen or installs as an app. The chats, the models, the files and the
agents stay on the PC; the page shows them and asks for them. It is off until
you turn it on.

1. Turn on **Use Lumo from other devices**. The first time Windows Firewall
   asks: allow private networks. If the page doesn't open, check that Windows
   has your Wi-Fi as a **Private network** (Settings → Network & internet).
2. On the device, on the same Wi-Fi, scan the QR code or type the address
   (`http://192.168.1.20:4870`).
3. Add it to the Home screen (on an iPhone or an iPad: Share → Add to Home
   Screen), open Lumo from there and type the six digits Settings shows.

From there you can:

- open the PC's chats or a new one, follow an answer as it is written, stop
  it, and change the model and its effort. Hold a chat (or right-click it), or
  tap its three dots once it is open, to rename or delete it, on the PC too.
  The three dots beside the list turn on notifications and disconnect the
  device. The magnifier over the list looks for words in every chat. What you
  ask from a device goes on in the same chat on the PC. The microphone and the
  slash commands are only on the PC for now;
- hold one of your messages to **Copy** or **Edit** it, and ask the last
  question again with the arrow under its answer. An edited message goes in
  place of the one it was, and what came after it goes, as on the PC;
- see the plan an AI follows to answer: its step is over the chat, beside a
  circle that fills with the steps done, and a tap opens them all;
- see how much of your plans is used, on the home, with the same numbers as the
  pills turned on on the PC. A tap shows each limit and when it resets, and
  **Refresh** at the end asks every plan again, as Refresh on its card does;
- open and save the files an answer made or changed, from the cards under it
  (below), and the photos and files you sent;
- see the pictures an answer brings from the web, on the same terms as on the
  PC: the PC downloads them, by itself only from Wikimedia, from any other
  site when you tap **Load image**;
- see the agents at work, those you started outside Lumo too: a tap opens one,
  with its plan, the files it changed and what it did so far, the newest step
  on top and each with its time. Those that ended
  stay under **Finished** for a while, and one that ends while nobody is at the
  PC sends a notification;
- open the **projects**: the coordinator and each thread, the plan, the
  messages between them, and their questions, which a tap on an option
  answers. The + beside **Projects** makes a new one, with its name, its goal,
  its models and its GitHub repositories; its folder and its icon are chosen on
  the PC, where a project is deleted too;
- send photos and files with a message, ten at a time and up to 32 MB each,
  while the PC is on. They go in the chat's own folder on the PC; an iPhone's
  HEIC photo becomes a JPEG first, so any model can see it;
- see the agents' requests, on the home and at the end of the chat that asks,
  with the whole command, its folder and the files changed so far, and answer
  them in either place: **Allow**, **Deny**, **Allow for this session**, a plan,
  a question. An email waiting to be sent shows whole, with
  **Send** and **Discard**; to change it, use its card on the PC. The start of
  computer use can only be denied from a device, unless Settings allows it;
- choose what a chat may do without asking, with the shield beside the +: the
  same modes as on the PC, for that chat alone. One that asks less needs what
  an Allow does (below), one that asks more never does;
- silence one chat or one project: **Mute**, under its three dots or holding it
  in the list, stops its notifications on every device, those of its requests
  too, until **Unmute**. An agent at work has a bell at the top of its page;
- watch the PC while the AI you asked from there uses it, and steer it (below);
- write with the PC off: the message waits on the device and goes when the PC
  is back, or the device asks the AI by itself (**With the PC off**, below).

<img src="screenshots/other-devices-computer.png" width="900" alt="Lumo on a phone while the AI uses the PC: its screen live over the chat, as big as the page with a message to the AI, the plan, and the phone lying down">

<img src="screenshots/other-devices-work.png" width="900" alt="Lumo on a phone: the files an answer made, an agent with its plan and what it did, a project's coordinator with its question">

**The files.** A tap on a card opens the file on the device: a picture (two
fingers make it bigger), Markdown, a table, code or text. Anything else is only
saved. **Save** puts it on the device, with **Save or share** on an iPhone.
The files stay on the PC: a device asks for one by a name Lumo gave it, only
for the files of a chat it can open, and never learns where on the PC they are.
It keeps a copy only with **Chat with the PC off** on (below).
A saved one comes from an address that works for ten minutes and only for that
file.

**The PC's screen, live.** With **Start using the computer** on (Settings →
Other devices → What they may do, off by default), ask from the device for
something that needs the PC: while the AI works, its screen is over the chat,
live, with its clicks and its mouse, in the look picked in the wardrobe.

- A tap gives it the page, all of it in sight; turn the phone and it is as big
  as the phone, between the buttons and never under them. Two fingers, two taps or the button on top bring it nearer: it
  then follows the mouse, and one finger moves it. One more tap hides
  everything but the way back; any touch brings it all back, and so do another
  app and a picture that stops coming. You only look: a tap there clicks
  nothing on the PC.
- **Write while it works**: the AI reads your message before its next move, and
  drops the one it was about to make. The message says when it was read.
- **Pause**, the button beside Stop, stops the mouse at once: a click the AI
  asked for and not made yet is not made, and the AI is told so. You go on
  seeing the screen, and the same button resumes. Esc at the PC, meanwhile,
  hides it from the device, as any pause made there.
- **The plan** opens the steps, with the one under way. **Stop** lets go of the
  mouse at once and ends the answer.
- Paused with Esc at the PC, the screen is yours: the device sees a still,
  blurred picture until you press Resume.

Only the devices that have that chat open see the screen, only while the AI
uses it for a question asked from a device, and only the monitor it works on.
Lumo's own windows are in the picture, except for a moment at each screenshot
the AI takes. The pictures go from the PC straight to the device and are kept
nowhere. Up to 20 a second, each only what changed since the last: with a
still screen, nothing goes. The page asks for several at a time, so a slow way
there and back (a phone away from home) doesn't make them fewer; when they
queue on the way it asks for less, and what you see stays near what happens.
The PC reads only the part of the screen that changed too; where Windows doesn't
let it (a turned or HDR screen) each is a screenshot, and fewer go.

**Tailscale** is optional. At home the Wi-Fi is enough, but it is a plain http
page, and browsers keep notifications, Face ID and pages that open offline for
https. With [Tailscale](https://tailscale.com) on the PC and on the device,
under the same account, **Turn on** has Tailscale give Lumo an https address
only your own devices can open (`tailscale serve`; Lumo never uses Funnel,
which would put it on the internet). Then Lumo also works away from home,
sends notifications (a request that still waits after 20 seconds with somebody
at the PC, or at once with nobody there; the answer to what you asked from a
device; an agent that ended with nobody at the PC), and keeps the last chats you opened to read with the PC off. On an
iPhone notifications need iOS 16.4 and the icon on the Home screen.

**Who gets in.** Only addresses of your home network and of Tailscale are
answered. A device gets in with a number that works once, for two minutes;
after five wrong ones Lumo takes no more until you make a new one. Each
connected device is listed in Settings, where **Disconnect** cuts it off at
once. **What they may do** says whether they may answer permissions at all, and
whether each Allow, and each mode that asks less, is confirmed with Face ID, a
fingerprint or Windows Hello (off by default; it needs Tailscale). At home the connection is as private as
your Wi-Fi; with Tailscale it is encrypted end to end.

**After an update** of Lumo a page left open on a device opens again by itself as
soon as nothing is being written or answered on it, so it is always the PC's own.

**The PC has to be on.** **Keep the PC awake** (on by default, only while the
switch above is on) stops it from going to sleep while it is plugged in; the
screen still turns off.

<img src="screenshots/other-devices-pc-off.png" width="900" alt="Lumo on a phone with the PC off: the home, a chat Claude answers from the phone, a chat whose model runs on the PC asking who answers">

**With the PC off.** **Chat with the PC off** (off by default; it needs
Tailscale, because only an https page opens with the PC off) lets a device go
on without the PC:

1. Turn it on and save a key for Claude, for Google AI or for both. Make new
   ones for this, with a spending limit of their own: you pay what the devices
   ask by use, and you can delete these keys without touching the PC's. **Use
   this PC's** gives the devices the key you already saved on the PC instead,
   with nothing to type.
2. Open Lumo on the device with the PC on. Every chat comes there with its
   files, those the answers made too (up to 32 MB each and 500 MB in all, the
   newest chats first), and from then on only what changed.

With the PC off the home says so and everything still opens. A chat with a
Claude or Google model by API goes on from the device. One whose model runs on
the PC (a local model, Claude Code, Codex, a subscription) asks whether to
answer now with a model of your key or wait for the PC. The AI reads what you
write, photos, PDFs and text files, and searches the web; the PC's folders,
agents and tools wait for the PC. When the PC is back what was said on the
device goes in the same chats, with the files made there. One that went on in
both places becomes two, the device's with the device's name.

Claude also runs commands and makes files (Excel, Word, PDF, charts, code…), and
opens the chat's Word and Excel files. It does so on a small Linux computer that
Anthropic gives each chat, without the internet: not on your PC, whose folders
it doesn't see. The files it makes show under the answer, where you open and
save them; 10 MB each and 18 MB an answer at most. Anthropic keeps that computer,
with the files that went there, for up to 30 days. A model that can't have one
answers without it, and so does Google, which leaves Word and Excel files for
the PC.

Leaving Lumo while it answers doesn't lose the answer: Google finishes it on its
own servers and the page takes it when it opens again; with Claude the page
keeps what had arrived and asks for the rest when it opens, which costs a little
more.

The keys are kept encrypted in the browser's own storage. **Ask for Face ID when
Lumo opens** closes them and the chats' screen behind Face ID, a fingerprint or
Windows Hello whenever the PC is off; the chats themselves are protected like the
rest of the device's data. **Disconnect** erases chats, files and
keys from a device the next time it reaches the PC: for one you lost, delete the
key where you made it, and save a new one on the PC if it was the PC's. A browser may erase a site's data when the device is
short on space; the chats are then only on the PC, as before.

## Your tools

The wrench tab, between the agents and the "+", holds **your own tools**:
small programs Lumo's agents can use for you, a benchmark of your PC, a report
from one of your apps, anything you have a script for. Each has its switch (a
new one is on); a click on one shows what it does, its parameters and what it
needs, with **Change with Lumo**, its folder and **Delete** (a second click
confirms it).

**Add a tool**, at the bottom, opens the **tool workshop**: the chat, with its
attachments, usage ring, Plan island, model picker, paperclip, screen button
and permissions, in a look of its own and with past chats of its own. Tell
Lumo what the tool should do, or give it a script you already have (the
paperclip, or the folder open in File Explorer): the AI writes the tool and
it shows beside the conversation, with its description, its parameters, what
it needs (the internet, reading or changing files, the system) and its files.
**Try** runs it once on your PC, with the values you type above it, and
**Tell Lumo** puts how it went in the field; **Save tool** keeps it, on.
Nothing runs or is saved without that click. Opened from **Change with Lumo**,
the workshop starts on the tool as it is, and saving updates it.

A tool is a folder in `%APPDATA%\com.rccrd12.lumo\tools`: its script (Python,
PowerShell, Node.js, a `.bat`, `.cmd` or `.exe`) and `tool.json`, which says
its name, the description an AI reads to know when to use it, its parameters,
what it needs and whether it is on. A script you already had can stay where
it is. A script gets its parameters as JSON on stdin and in
`LUMO_TOOL_INPUT` (or on its command line, when `tool.json` gives `args`),
and what it prints is its answer. It may write its own files in the folder
`LUMO_TOOL_WORK` names, which is also its `TEMP`. A run stops after two
minutes (or the `timeout` it gives).

**Lumo's supervisor.** Once saved, and after any change to it (a file, its
`tool.json`, the script it runs from elsewhere), a tool is read by a second
model, in a conversation of its own: the one picked for the chat. It says in
plain words, in Lumo's language, what the tool really does, what to know
before using it, what it does without declaring it, and a verdict: **Looks
safe**, **Read this first** or **Dangerous** (a dangerous tool is turned off;
turning it back on takes a second click). A tool that does its evident job is
safe even when that job changes or deletes files: Read this first is kept for
what would surprise someone who read its description, so it means something. Agents only get a tool the
supervisor read as it is now; **Review again** asks once more.

**What a tool needs is enforced.** Python tools run under an audit hook that
refuses what they didn't declare: the internet, reading files outside their
folder and Python's, writing anywhere but their work folder, starting
programs, the registry, loading DLLs. Node.js tools run with Node's
permission model (files and programs; Node 20 or later). Without the
internet declared, every tool is pointed at a proxy that isn't there. Lumo
can't hold PowerShell, `.bat`, `.cmd` or `.exe` tools to what they declare,
and says so. These are guard rails for honest tools that overreach, read
together with the review, not a sandbox for code written to escape it.

**Each call asks you.** Every call of a tool is an Allow / Deny card on the
island, whoever makes it, with the supervisor's words for what the tool does,
unless you **Trust it**; a local model's **Approve for me** and **Run
automatically**, on the chat's shield, then decide which of those calls still
ask (see the local models above). In the island's chat, the card has **Allow
for this session** (not for a tool the supervisor found dangerous): that chat's
next calls of the tool run without a card until Lumo quits, the chat goes or
the tool changes. In a tool's detail, **Trust it** lets agents use it without asking: only
offered for a reviewed tool that isn't dangerous, does nothing it didn't
declare, and that Lumo can hold to what it declared. A change that asks for
more takes the trust back.

The tools go to Claude Code in the island's chat and when Gemini Live hands
it a task, through Lumo's MCP server (`lumo-hook --mcp --tools=user`), and to
the chat's Anthropic API, OpenAI, Google AI and OpenRouter models as tools of
their own (a model that can't take tools is asked again without them). The
terminal button at the top adds them to **Claude Code in the terminal** for
all your projects (`claude mcp add --scope user lumo_tools`, which Claude
Code writes in its own settings; a second click confirms, and clicking again
takes them away): a click on Claude Code's own card for a tool is the one
that call needs. Local models (Ollama, LM Studio, Unsloth Studio, a custom
server) get them too, from the catalog they load by name. The closed island
says when a tool ran.

## Listening

Lumo can wait for something for you without holding a chat turn open. The
waves beside the chat's folder button open the **Listening** panel: they light
up, with how many, while something listens for the chat on screen, and also
while another chat heard something you have not seen yet; otherwise they stay
grey.

- **Active** lists each watch with what it waits for, whether it listens once
  or every time, and what Lumo should do then. A click on a row gives Pause,
  Edit, Go to the chat and Stop listening; **Pause all** pauses every watch.
  Edit keeps the watch (a webhook keeps its address). A watch says on its
  card when GitHub stops accepting the token (it keeps listening; Update opens
  Settings) or when it was paused for firing too often (Resume).
- **History** keeps what Lumo heard, and whether it happened or no longer can,
  and a watch that ended because an edited one now listens to the same thing.
- **Listen for something** picks a source, then what to listen to, the event,
  once or every time, and what Lumo should do then.

What Lumo hears shows as a line in the chat that asked, between its messages.
Left empty ("Only tell me"), the AI is not woken: the line has **Ask** to ask
it about the event, and **Stop listening** while the watch goes on. With
something to do, the AI gets a message in that chat saying what happened and
what it meant to do, and answers it there, even when another chat is on
screen: the chat on screen stays as it is. When the event is not the one
waited for (the pull request was closed instead of merged), the AI is told
not to do what was planned. A task that was still waiting for its chat to be
free when Lumo closed is not sent by itself when Lumo opens again: its line
says the task did not start, and **Ask** is back. When the chat that asked
was deleted, the task is done in a new chat, and the next events of a watch
that listens every time go to that same chat; a task still waiting for a
chat you delete goes with it.

Until that chat is opened, the closed island names it and where it heard,
never what («chat» · Email, +N when more chats wait: no subject, sender, page
or notification text, so a shared screen shows nothing of it), a bar over the field of the chat on screen
offers **Open that chat** and **Close** (as if it was opened), and Past chats
marks it, with a count on the clock. Nothing waits after a restart.

Claude can start the same watches from any chat: ask "tell me when pull
request #12 is ready and merge it", or "let me know when the download in
Downloads finishes". Nothing listens until you click **Listen** on the card
that shows what it will listen to, in full, and what it will do by itself.

| Source | What it hears |
|--------|---------------|
| GitHub | A pull request's checks finishing or turning green, an approval, a review, requested changes, a new comment or commit, ready to merge, merged or closed; an issue opened, commented on, labelled, assigned, closed or reopened; a branch's checks or new commits; a workflow's runs by name ("Windows beta" on main); a release or a tag; a deployment; your notifications (mentions, review requests, assignments); security alerts; discussions; stars and forks |
| Files and folders | A new, changed or deleted file, a download that finishes |
| Programs and ports | A program that starts or ends, a port that opens or closes |
| Web pages | A page or an API that changes (saying what changed), a site that goes up or down (down after three failed looks in a row, never while this PC is offline), a page that shows a text or no longer does |
| Email | Any new email, one from someone, one with words in its subject (the Email pill must be on) |
| Calendar and services | An event about to start (with the calendar set in Settings; two starting at the same time are both told), or news, a success or a failure from Vercel, Stripe, n8n, Resend, Notion or Cal.com (their pill must be on) |
| Windows | An app's notification, the battery running low, plugged in or unplugged, the network going or coming back, a USB drive, you being back at the computer |
| Agents | Claude Code, Codex or any other agent finishing, asking for you, or failing |
| Webhook | A call to an address on this PC (Copy address on its row) |
| Your tools | One of your tools, run every few minutes, saying something new or showing a text |

How it is kept light and safe:

- Nothing is checked while no watch is on, or while Lumo is paused. GitHub is
  asked every 30 seconds with a token (or your own `gh`), more slowly without;
  files, programs and Windows every 5 seconds; a web page every minute.
- A watch that listens every time and fires more than 12 times in an hour is
  paused, saying so. At most 20 watches are on at once: the 21st takes the
  place of the oldest, which History notes.
- A webhook listens on `127.0.0.1` only, on a port between 47621 and 47630 that
  it keeps across restarts; its address ends with a secret kept in Windows
  Credential Manager, removed when the webhook stops.
- Only a tool that is on, reviewed, trusted and asks for no required parameter
  can be a source, so nothing runs that you hadn't already allowed to run
  without a card.
- The watches are kept in a file, so Lumo goes on listening after a restart.

## GitHub

With a token in **Settings… → Pills & integrations → GitHub** — a classic token with
the `repo` scope, or a fine-grained one with read access to Pull requests,
Commit statuses and Actions — the GitHub pill shows:

- **My PRs**: your open pull requests and their CI status.
- **To review**: the pull requests waiting for your review.
- **Default branch CI**: the CI of the default branch of your 10 most recently
  pushed repositories.
- Your stars and the **last 7 days of contributions** in the card header; click
  them for the past 23 weeks, and hover or click a day for its count.

Click a row for the list, then an item to open it on github.com. The pill gets
a badge and a sound when the CI of one of your pull requests turns red or green
(fast runs between two checks included), when a default branch breaks, or when
someone requests your review. Pull requests are checked every minute, every
30 seconds while a CI is running (so the closed island's "CI running" line
keeps up whichever pill is in front), and as soon as you open the card on data
older than a minute; contributions every 30 minutes. With Energy saving on
**None** it is every 10 seconds (5 while a CI runs), contributions every 5 minutes. Nothing is fetched while the pill
is off or Lumo is paused.

When GitHub can't be reached or answers with an error, Lumo tries again later and later:
up to a minute apart without a connection, up to 5 minutes apart when GitHub turns the
request down, or when GitHub says if it names a time. `lumo.log` gets one line when a
problem starts and one when it ends. A token that can't read one of the repositories
doesn't stop the rest: the line names that repository and what was refused.

## Build it yourself

You need [Rust](https://rustup.rs), [Node 22.18+](https://nodejs.org), and the
**MSVC build tools** (Visual Studio Build Tools with "Desktop development with
C++"). WebView2 ships with Windows 10/11.

```powershell
git clone https://github.com/Rccrd12/Lumo.git
cd Lumo/windows
npm install
npm run tauri dev      # live-reloading development build
npm run pack           # builds the installer and drops it in windows/release/
```

`npm run dev` alone serves the front end in an ordinary browser, which is enough
to work on the island's looks. It also serves `dev/upload-preview.html`, which
replays the whole file-drop choreography on a loop — the one part of the UI that
otherwise needs a real drag from Explorer to see — and `dev/recap-preview.html`,
the weekly recap card and its shared image on a sample week. None of these pages
ships in the app.

The page of the other devices runs on its own too, with the real server over a
made-up island: `npx vite build`, then `cargo run -p lumo-remote --example page`
prints its address and the number to type. A message with "computer" in it uses a
made-up screen, live.

`npm run pack` leaves the files in `windows/release/`, the same names the release
workflow publishes:

```
Lumo-Windows-X.Y.Z-setup.exe      the versioned installer
Lumo-Windows-setup.exe            the same file under the rolling name
```

(and the .msi as `Lumo-Windows-X.Y.Z.msi` and `Lumo-Windows.msi`).

Installing is optional — `target/release/lumo.exe` runs on its own (`tauri build`
names it through `mainBinaryName` in `src-tauri/tauri.windows.conf.json`). There is no
window in the taskbar and no console: the island at the top of the screen and the
Lumo in the notification area are the whole app, and Quit lives in its menu.

The 22 sounds live in `assets/sounds/`. They are synthesised from code by
`scripts/gen-sounds.mjs` (`npm run sounds` rewrites them, byte for byte the
same). The path is declared once, in `SOUNDS_DIR` at the top of
`vite.config.ts`, which serves them in development and copies them into
`dist/sounds` on build.

The app icon and the tray icon are drawn in code, like Lumo itself:

```powershell
npm run icons          # regenerates src-tauri/icons from scripts/gen-icons.mjs
```

### Layout

```
windows/
  src/                 island front end (TypeScript, no framework)
    character/         Lumo and the launch greeting, in Canvas 2D
    island/            state machine, hooks, integrations
    views/             every island view
    settings/          the settings window
    remote/            the page of your other devices (remote.html)
  src-tauri/           Rust backend: window, named pipe, Claude API, pollers
  hook/                lumo-hook.exe, the Claude Code relay
  local/               the chat with a model on this machine: stream, tool rounds,
                       checks, tested against a fake server (cargo test -p lumo-local)
  remote/              the web server your other devices connect to, tested on any
                       system (cargo test -p lumo-remote)
  e2e/                 end-to-end tests of the real app on every pull request
                       (see e2e/README.md)
  scripts/             icon generator
```

### Log

`%LOCALAPPDATA%\com.rccrd12.lumo\lumo.log` — hook events, permission decisions, poller
problems, and what an iPhone's page heard when a tap on the field brought no keyboard
(never what you write). It stays on your machine. The weekly recap's history sits beside it in
`recap.json`.

### How it works

- A [Tauri 2](https://tauri.app) app (Rust + TypeScript): the island is a transparent, always-on-top window that never steals focus; Lumo is drawn in Canvas 2D, with no images.
- Claude Code and the other agents' hooks go through a tiny `lumo-hook` relay over a named pipe. For approvals it waits for your click, and gives up within moments if the app doesn't answer.
- Integrations are lightweight pollers, paused when nothing is watching.

## Supported agents

Every agent below is installed from **Settings → Agents** with the same steps as
Claude Code: the exact diff, the path of the dated backup, nothing written until
you click, and uninstalling removes only Lumo's entries. A config Lumo cannot
read, or where it finds something it does not expect, is left alone and the
reason is shown. Each agent gets its own pill (`agent_<name>`). The files are
the agents' own, under `%USERPROFILE%`.

| Agent | Installs | Permissions |
|---|---|---|
| Claude Code | `.claude\settings.json` (**Settings → Agents → Claude Code**) | Allow / Deny and questions in the island |
| Codex | `.codex\hooks.json` — then trust the hooks once with `/hooks` in Codex | Allow / Deny in the island |
| GitHub Copilot CLI | `.copilot\hooks\lumo.json` | Allow / Deny in the island |
| Muse Code | `.config\muse\settings.json` | Allow / Deny in the island |
| Gemini CLI (retired) | `.gemini\settings.json` — listed in Settings only when installed before, to remove it | asked in Gemini CLI |
| Antigravity and Antigravity CLI | `.gemini\config\hooks.json` (a `lumo` hook group) | asked in Antigravity |
| Cursor Agent | `.cursor\hooks.json` — Claude Code in Cursor's terminal also goes on the Cursor pill, through the Claude Code hooks | asked in Cursor |
| Claude Desktop (Windows) | nothing to install: Claude Code sessions from the Claude app are tagged by the relay | asked in the Claude app |
| OpenCode | plugin `.config\opencode\plugins\lumo.js` | asked in OpenCode |
| Amp | plugin `.config\amp\plugins\lumo.ts` | asked in Amp |
| Hermes Agent | plugin `.hermes\plugins\lumo\` — then `hermes plugins enable lumo` once | asked in Hermes |
| Any other | run `lumo-hook --agent <name> [<Event>]` from your tool's hooks | asked in the tool |

The relay maps every agent's event and field names onto Claude Code's (Gemini
CLI's `BeforeTool`, Copilot's `preToolUse`, Cursor's `beforeSubmitPrompt`…), and
answers each agent the way it expects. It never lets anything through on its
own: with no click it prints no decision at all (`{}` for the agents that need
JSON, `"ask"` for Copilot, which is fail-closed), so the agent asks in its own
terminal exactly as without Lumo — including when Lumo is closed.

The plugins start the relay directly, with no shell in between, and never wait
for it. Amp's steps appear as each tool finishes: its "before" hook must return
a verdict, and Lumo never gives one.

**How each agent runs the relay on Windows.** Hook commands are written for the
shell that runs them: Git Bash for Claude Code (quoted, forward slashes),
PowerShell for Gemini CLI and Copilot CLI (`& '…\lumo-hook.exe'`), `cmd /C`
for Codex. Cursor, Antigravity and Muse Code do not document theirs: the relay
path is written bare when it has no space or special character — which works in
cmd, PowerShell and when started directly — and in double quotes otherwise.
These three are untested on Windows.

A pill is **connected** when Lumo finds its own entries in the files above —
the same check as Settings → Agents (for Claude Code: a SessionStart hook
running Lumo's relay; the Cursor pill also counts Claude Code's hooks).
Lumo only reads these files, each time the island opens. Permission requests
get the island's card for Claude Code (in any terminal, and in Cursor's),
Codex, Copilot CLI and Muse Code; other agents and Claude Desktop ask in their
own window.

## Privacy

- No telemetry, no account. The only update check is one request to GitHub when Lumo opens, two with Beta versions on (off in Settings → Updates), and nothing is downloaded without your click.
- Keys live in Windows Credential Manager, never on disk and never in the interface.
- The only network requests Lumo makes are to the services you configure yourself, and to the sites of the images in chat answers: such an image is downloaded by Lumo at once (https and public addresses only, image files only, 8 MB at most), and the site sees your IP address and the image's full address, which the AI writes and could fill with words from your chat. The pictures an email links to (and its backgrounds), in the island's Email view, are downloaded the same way (an http one on https) only after a click on Load images (or at once, if you turn on Settings → Security → Email images always), and the sender's site then learns that you opened the email; the tracking pixels Lumo recognises are never downloaded. Settings → Security → Images from the web turns both off.
- Screenshots are taken only when you ask, and shown to you before anything is sent. The names of the windows and documents you have open go with a chat question unless you turn it off in Settings → Security, where you also choose whether the AI may read your email and calendar.
- Email and the calendar are only read unless you allow more in Settings → Security; then every email sent, moved or deleted waits for your click on its card. GitHub reaches the chat only once you turn it on there.
- **Settings → Other devices** is off by default. On, this PC serves Lumo's page to the devices you connect, on your home network or through your own Tailscale: nothing goes through a server of Lumo's, there is none. The PC's screen is shown to a device only while the AI uses it for something asked from a device, with Start using the computer on (off by default). A notification, if you turn them on, goes from your PC to the push service of the device's browser (Apple's, Google's, Mozilla's or Microsoft's), encrypted so that only your device reads it. With **Chat with the PC off**, off by default, your chats and their files are also kept on those devices, and with the PC off the device sends what you write in a chat, with its earlier messages and files, straight to Anthropic or Google with the key you made for it. Google keeps an answer on its servers until the device has read it, then the device asks for it to be deleted.
- The log and the weekly recap history stay on your machine.

## Limits and notes

- The island lives at the top centre of the screen (or wherever you move it)
  and closes into the edge of the screen nearest to it when it hides.
- The closed island says what is going on (the AI at work, notes, a new
  email, timers, the music playing), and the **Email** pill reads an inbox
  over IMAP.
- Permission approval works from **any** terminal.
- "Open terminal" finds the session's window by walking up from the relay's
  process to the terminal or editor that runs it. A session in a classic
  console window (`cmd.exe` or PowerShell without Windows Terminal) has no such
  ancestor — conhost owns that window — so its folder opens in VS Code instead,
  as it does when `code` is on your `PATH` and nothing was found.
- A waiting card is folded with its **⌃** or `Esc` in the island, and reopened
  by clicking the island or Open in the tray.
- Apple Music has nothing behind it on Windows, so its pill is left out.
- Not in this version: sending a dropped file by email, and dragging Lumo onto
  a window to attach it as context.
- Cal.com shows the next bookings as a list.
- The Cursor pill carries both Cursor Agent's own hooks and Claude Code running
  in Cursor's terminal.
- Hermes: Lumo writes the plugin but does not run the `hermes` CLI, so it is
  turned on once by hand. Hermes is untested on Windows.
- Plan usage: the user's previous status line runs through Git Bash; without
  Git Bash it is not run, rather than guessed at with `cmd`. The Codex CLI is
  looked for on `PATH` and in npm's, Volta's, Bun's and pnpm's folders.
- The chat's model picker opens inside the chat card, and offers OpenRouter
  and any OpenAI-compatible server too. Google AI, OpenAI and OpenRouter can
  see an image you dropped (sent inline).
- Live diff: the relay forwards an edit's text whole only once the edit is done
  (PostToolUse), up to 256 KB per string and 512 KB per event. A bigger edit
  shows its "Edits · file" step without counts rather than wrong ones. The
  diff's ↗ needs `code` on your `PATH`; without it, it opens the file's folder —
  never the file itself. Counts and diffs come from Claude Code's Edit,
  MultiEdit and Write, on whichever pill its session is on (VS Code, Cursor,
  Claude Desktop); other agents' edits show as plain steps.
- The GitHub lists are clicked, not walked with the arrow keys.
- Keyboard shortcuts: the global ones use `Ctrl+Alt` (see
  [Keyboard shortcuts](#keyboard-shortcuts)), the island's own use `Ctrl`.
  Moving through a card's list or the diff with the keyboard is not in this
  version. The island only reads its own shortcuts while it has the keyboard:
  in the chat, or after a global shortcut opened it. **Go to alert** brings up
  any agent's waiting card on its own pill; **Toggle the island** folds a
  waiting card rather than dropping it, like `Esc` in the island.
- Weekly recap:
  - Sharing happens inside the island, and Save writes straight into Pictures
    (or Downloads) without asking where. There is no system Share sheet; Copy
    uses the web clipboard.
  - Questions are counted when an agent asks one (`AskUserQuestion`), whether
    it is then answered in the island or in the terminal. Permissions count the
    Allow and Deny clicks on the island's card, for every agent that gets one.
  - There is no sleep/wake notification to listen to without a background
    loop, so after the machine wakes the Monday card waits for the first agent
    to start or for you to hover the island.
  - The card lists top agent, project, busiest day, longest session,
    permissions and questions too. A turn cut short by the session ending
    still counts.
  - Tray → Pause doesn't stop the history (it stays on the machine anyway);
    switch it off in Settings → General.
- The wardrobe opens with a right-click on Lumo, from the tray menu, or with
  its global shortcut (`Ctrl+Alt+G` by default).
- Languages: chosen in Settings, independently of the system, and applied
  without a restart. Arabic turns
  the island's text right to left but not its layout: Lumo and the pills keep
  their sides.
- Lumo stays in the island: he doesn't go out onto the desktop.
