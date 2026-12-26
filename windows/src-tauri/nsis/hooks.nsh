; Hooks for the NSIS installer (Tauri's template, bundle.windows.nsis.installerHooks).
;
; ── Install ───────────────────────────────────────────────────────────────────
;
; The template remembers the install folder under Software\<publisher>\Lumo,
; and the publisher comes from the app identifier. Up to 0.4.0 that was another
; one: Lumo removes its key itself at launch (src-tauri/src/migrate.rs).
;
; ── Uninstall ─────────────────────────────────────────────────────────────────
;
; The log lives in %LOCALAPPDATA%\com.rccrd12.lumo, where the installer never
; recorded it, so it goes here. The rest of that folder is the user's: the
; chats' files (inbox\) and the WebView's data. The template removes it when
; the user asks it to delete the app's data, and never on an update; this
; hook runs either way, so it must not touch it.
;
; The relay in bin\lumo-hook.exe stays. Claude Code's own settings.json is
; deliberately NOT touched here: it belongs to the user, it may contain hooks
; from other tools, and rewriting somebody's config from an uninstaller with no
; diff and no consent is exactly what the rest of this app goes out of its way
; not to do. So Lumo's hooks may outlive the app, and a missing relay would
; turn each of them into a "hook error" in Claude Code. The relay that stays
; finds no app on the other end and exits at once without printing anything.

!macro NSIS_HOOK_PREUNINSTALL
  Delete "$LOCALAPPDATA\com.rccrd12.lumo\lumo.log"
!macroend
