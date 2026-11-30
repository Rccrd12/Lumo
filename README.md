<div align="center">

<img src="windows/src-tauri/icons/128x128@2x.png" width="96" alt="Lumo icon">

# Lumo

**A little light at the top of your Windows screen that tells you what your AI agents are doing, and lets you answer them without switching windows.**

[![Version](https://img.shields.io/github/v/release/Rccrd12/Lumo?filter=windows-v*&label=version&color=0A84FF)](https://github.com/Rccrd12/Lumo/releases)
![Windows 10/11](https://img.shields.io/badge/Windows-10%2F11-0078D4?logo=windows&logoColor=white)
![Code: MIT](https://img.shields.io/badge/code-MIT-green)

**[Download for Windows](https://github.com/Rccrd12/Lumo/releases/download/windows-latest/Lumo-Windows-setup.exe)** · [Full guide](windows/README.md) · [What's new](CHANGELOG.md)

<img src="docs/media/hero.gif" width="760" alt="On the Windows desktop: Claude Code at work on the closed island, a permission request opening it, Allow clicked, and Done">

</div>

> [!IMPORTANT]
> **Antigravity CLI now runs over ACP (since 0.24.0).** Google's terms don't let another app use Antigravity with your Google account on its own, and headless mode (`agy -p`) is for your own scripts, not for apps like Lumo. What Google allows is what an editor does: the official `agy acp`, driven by you. So Lumo's chat now talks to Antigravity CLI over ACP: every turn is a message you wrote, agy asks for its commands on Lumo's card, and only Gemini's models are offered. What Lumo used to start with agy on its own (a separate request for the chat's name, a tool's review, `agy -p /usage` for the plan's usage, the voice's helper, agy as another coordinator's thread) no longer uses agy, and the plan's quotas now come from agy's own status line; a project can still be led by agy's own Orchestrator. The old way is kept in the code behind one switch, off, in case Google allows it. [Details](windows/README.md#chat-with-your-google-account-antigravity-cli)

## What is it?

You start Claude Code, Codex or another AI agent, then go do something else. Lumo sits at the top of the screen as a small island with two eyes: it shows what the agent is doing, lights up when the agent needs you, and lets you answer with one click (or `Y` / `N`) from wherever you are.

## What it does

### 👀 See every agent at work

Claude Code, Codex, Copilot CLI, Antigravity, Cursor, OpenCode, Amp and more, each session on one home with what it reads, edits and runs, and a green **Done** when it finishes. Timers, music, your calendar and email sit beside them.

<img src="docs/media/home.gif" width="760" alt="The closed island opening on the home: a permission waiting, two sessions, a timer, music, calendar and email; Y allows it">

### ✅ Approve without switching windows

Permissions, questions and plans come up as a card. **Allow** or **Deny** with a click; nothing is ever allowed without it.

<img src="docs/media/plan.gif" width="760" alt="Claude Code asking to start a four-step plan, Approve clicked, the steps ticking off on the home">

### 💬 Chat with any AI

Claude, Gemini, ChatGPT, OpenRouter or a model on your own PC, with an API key or the Claude, ChatGPT or Google plan you already have. Drop files, share your screen, and get charts, formulas and checklists right in the answer.

<img src="docs/media/chat.gif" width="760" alt="A question typed in the island's chat and the answer streaming in with a bar chart">

### …and more

Agents of their own for every AI, on one card · your own tools for the agents · agents that browse the web in hidden tabs · Lumo listening to GitHub, a file or a web page · your email and Google Calendar on the island · a voice call with Gemini Live · Claude Code and Antigravity using the computer, every action approved · 11 languages. All in the **[full guide](windows/README.md)**.

## Install

1. Download **[Lumo-Windows-setup.exe](https://github.com/Rccrd12/Lumo/releases/download/windows-latest/Lumo-Windows-setup.exe)** (Windows 10/11, always the newest version) and run it.
2. Windows may say *"Windows protected your PC"*: click **More info**, then **Run anyway**. The installer isn't code-signed yet; Lumo is open source and Microsoft Defender scans it as clean.
3. Click the Lumo icon in the system tray → **Settings…** → **Agents** → on Claude Code's card, **Connect…** beside *Terminal sessions in the island*. Lumo shows you the change to `~/.claude/settings.json` and backs it up before writing.

Start Claude Code and watch the island. Other agents, chat providers and services are set up in the same Settings ([how](windows/README.md#supported-agents)).

<details>
<summary>Build from source</summary>

Requirements: [Rust](https://rustup.rs), Node 22.18+, MSVC build tools.

```powershell
git clone https://github.com/Rccrd12/Lumo.git
cd Lumo/windows
npm install
npm run tauri dev           # live-reloading development build
npm run pack                # installer lands in windows/release/
```

</details>

## Private by design

- No telemetry, no account. Keys live in Windows Credential Manager, never on disk.
- Lumo talks only to the services you set up (and, once when it opens, to GitHub to check for updates).
- If Lumo isn't running, Claude Code is never blocked.

Everything Lumo sends and keeps: [Privacy](windows/README.md#privacy).

## Learn more

- **[Full guide](windows/README.md)**: every feature, setting and shortcut
- **[What's new](CHANGELOG.md)**: the notes of every version
- **[Add your agent](docs/AGENTS.md)**: the hook protocol
- **[Contributing](CONTRIBUTING.md)**

## Credits and license

Lumo is a fork of [Louis-CFM/coucou](https://github.com/Louis-CFM/coucou), the Coucou app created by [Louis Raillé](https://louisraille.fr).

Code under [MIT](LICENSE). The name Lumo, its character, icon, sounds, screenshots and videos © Riccardo Gentili, all rights reserved ([LICENSE-ASSETS.md](LICENSE-ASSETS.md)). The names Coucou and Mochi, the Mochi character and Coucou's icon, sounds and media © Louis Raillé.
