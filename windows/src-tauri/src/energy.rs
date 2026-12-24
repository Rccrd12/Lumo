// Settings → General → Energy: how hard Lumo works.
//
// - "none": nothing is spared — the inbox, the calendar, GitHub, the
//   integrations and the plan usage are asked more often, near real time;
// - "light": as Lumo always was (the default way of working);
// - "saver": energy saving — fewer frames on the closed island, Lumo dozes
//   while the mouse is away, and everything is asked less often;
// - "auto": "saver" on battery or while Windows' own energy saver is on,
//   and otherwise what `energy_on_power` says ("none" or "light").
//
// The page computes the same thing (src/core/energy.ts) for what it draws;
// Rust uses it for its own pollers (mail.rs, integrations.rs) and the cursor
// poll (island.rs). Whether the computer runs on battery, and whether
// Windows' energy saver is on, is asked of the system every POWER_EVERY, a
// call that costs nothing. A poller that waits long waits with `sleep_paced`,
// so a change of effort reaches it at once rather than after its old wait.

use std::future::Future;
use std::pin::pin;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::task::Poll;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::Notify;

use crate::platform;

/// How hard Lumo works right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effort {
    Realtime,
    Light,
    Saver,
}

/// The effort a setting asks for, given the power source: `saving` is the
/// computer on its battery, or Windows' energy saver on.
pub fn effective(mode: &str, on_power: &str, saving: bool) -> Effort {
    match mode {
        "none" => Effort::Realtime,
        "saver" => Effort::Saver,
        "auto" if saving => Effort::Saver,
        "auto" if on_power == "none" => Effort::Realtime,
        _ => Effort::Light,
    }
}

/// One value for each effort.
pub fn pick<T>(realtime: T, light: T, saver: T) -> T {
    match current() {
        Effort::Realtime => realtime,
        Effort::Light => light,
        Effort::Saver => saver,
    }
}

static EFFORT: AtomicU8 = AtomicU8::new(1);
static ON_BATTERY: AtomicBool = AtomicBool::new(false);
static WINDOWS_SAVER: AtomicBool = AtomicBool::new(false);
/// The effort changed: the pollers waiting in `sleep_paced` work their wait out again.
static CHANGED: Notify = Notify::const_new();

pub fn current() -> Effort {
    match EFFORT.load(Ordering::Relaxed) {
        0 => Effort::Realtime,
        2 => Effort::Saver,
        _ => Effort::Light,
    }
}

pub fn on_battery() -> bool {
    ON_BATTERY.load(Ordering::Relaxed)
}

/// Windows' own energy saver (Settings → System → Power & battery) is on.
pub fn windows_saver() -> bool {
    WINDOWS_SAVER.load(Ordering::Relaxed)
}

/// What the pages are told of the power source (`energy-power`, and at boot).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Power {
    pub on_battery: bool,
    pub windows_saver: bool,
}

pub fn power() -> Power {
    Power { on_battery: on_battery(), windows_saver: windows_saver() }
}

fn read_power() -> Power {
    let (on_battery, windows_saver) = platform::power_status();
    Power { on_battery, windows_saver }
}

fn store_power(p: Power) {
    ON_BATTERY.store(p.on_battery, Ordering::Relaxed);
    WINDOWS_SAVER.store(p.windows_saver, Ordering::Relaxed);
}

/// How often the power source is asked.
const POWER_EVERY: Duration = Duration::from_secs(20);

/// Works the effort out again from the settings and the power source; the
/// pollers that wait long are woken when it changed.
pub fn refresh(app: &AppHandle) {
    let (mode, on_power) = app
        .try_state::<crate::Shared>()
        .map(|shared| {
            let s = shared.settings.lock().unwrap();
            (s.energy_mode.clone(), s.energy_on_power.clone())
        })
        .unwrap_or_else(|| ("light".into(), "light".into()));
    let effort = effective(&mode, &on_power, on_battery() || windows_saver());
    let code = match effort {
        Effort::Realtime => 0,
        Effort::Light => 1,
        Effort::Saver => 2,
    };
    if EFFORT.swap(code, Ordering::Relaxed) != code {
        crate::log::line(format!("energy: {effort:?}"));
        CHANGED.notify_waiters();
        crate::mail::wake();
        crate::integrations::wake_github_pulse();
    }
}

/// Watches the power source: unplugged or plugged in, Windows' energy saver
/// turned on or off, the pages are told (`energy-power`) and the effort follows.
pub fn start(app: AppHandle) {
    store_power(read_power());
    refresh(&app);
    std::thread::spawn(move || loop {
        std::thread::sleep(POWER_EVERY);
        let now = read_power();
        let before = power();
        if now != before {
            if now.on_battery != before.on_battery {
                crate::log::line(format!("power: {}", if now.on_battery { "battery" } else { "mains" }));
            }
            if now.windows_saver != before.windows_saver {
                crate::log::line(format!("windows energy saver: {}", if now.windows_saver { "on" } else { "off" }));
            }
            store_power(now);
            let _ = app.emit("energy-power", now);
            refresh(&app);
            // Only on mains does Lumo from other devices keep the PC awake.
            crate::remote::refresh(&app);
        }
    });
}

/// Sleeps `wait()`, counted from the call, the wait worked out again each
/// time the effort changes: a poller resting for the 10 minutes of saving
/// energy polls as soon as its quicker wait is over once the computer is
/// plugged in, not 10 minutes later. Returns true when `woken` was notified
/// first (a Refresh, a card opened), false when the wait ran out.
pub async fn sleep_paced(wait: impl Fn() -> Duration, woken: Option<&Notify>) -> bool {
    let began = Instant::now();
    loop {
        // Made before the wait is worked out, so a change meanwhile is not missed.
        let changed = CHANGED.notified();
        let left = wait().saturating_sub(began.elapsed());
        if left.is_zero() {
            return false;
        }
        let mut changed = pin!(changed);
        let mut timer = pin!(tokio::time::sleep(left));
        let mut woke = woken.map(|n| Box::pin(n.notified()));
        let outcome = std::future::poll_fn(|cx| {
            if let Some(w) = woke.as_mut() {
                if w.as_mut().poll(cx).is_ready() {
                    return Poll::Ready(Some(true));
                }
            }
            if changed.as_mut().poll(cx).is_ready() {
                return Poll::Ready(None);
            }
            if timer.as_mut().poll(cx).is_ready() {
                return Poll::Ready(Some(false));
            }
            Poll::Pending
        })
        .await;
        if let Some(woken) = outcome {
            return woken;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_setting_and_the_power_source_make_the_effort() {
        assert_eq!(effective("none", "light", true), Effort::Realtime);
        assert_eq!(effective("light", "none", true), Effort::Light);
        assert_eq!(effective("saver", "none", false), Effort::Saver);
        assert_eq!(effective("auto", "light", true), Effort::Saver);
        assert_eq!(effective("auto", "none", true), Effort::Saver);
        assert_eq!(effective("auto", "light", false), Effort::Light);
        assert_eq!(effective("auto", "none", false), Effort::Realtime);
        // Anything else is the usual way.
        assert_eq!(effective("", "", true), Effort::Light);
        assert_eq!(effective("turbo", "none", false), Effort::Light);
    }

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap()
    }

    #[test]
    fn a_change_of_effort_reaches_a_wait_already_begun() {
        let rt = runtime();
        rt.block_on(async {
            static SLOW: AtomicBool = AtomicBool::new(true);
            let wait = || Duration::from_millis(if SLOW.load(Ordering::Relaxed) { 60_000 } else { 50 });
            let began = Instant::now();
            let sleeping = tokio::spawn(sleep_paced(wait, None));
            tokio::time::sleep(Duration::from_millis(80)).await;
            // Plugged in: the quicker wait is already over, so it ends now.
            SLOW.store(false, Ordering::Relaxed);
            CHANGED.notify_waiters();
            assert!(!sleeping.await.unwrap(), "ran out, nobody woke it");
            assert!(began.elapsed() < Duration::from_secs(5));
        });
    }

    #[test]
    fn a_wait_ends_on_time_or_when_woken() {
        let rt = runtime();
        rt.block_on(async {
            let began = Instant::now();
            assert!(!sleep_paced(|| Duration::from_millis(30), None).await);
            assert!(began.elapsed() >= Duration::from_millis(30));
            static WOKEN: Notify = Notify::const_new();
            WOKEN.notify_one();
            let began = Instant::now();
            assert!(sleep_paced(|| Duration::from_secs(60), Some(&WOKEN)).await);
            assert!(began.elapsed() < Duration::from_secs(5));
        });
    }
}
