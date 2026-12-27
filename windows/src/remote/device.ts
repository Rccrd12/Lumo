// The device the page is on: its name for the PC's list, whether it opened as
// an app, its Face ID (a passkey) and its notifications.

import { N_, t } from "../i18n/i18n";
import { Keep } from "./keep";
import { ask, Now, Refused } from "./link";

const UA = navigator.userAgent;
/** An iPad says it is a Mac: only one of the two has a touch screen. */
export const IPAD = /iPad/.test(UA) || (/Macintosh/.test(UA) && navigator.maxTouchPoints > 1);
export const IOS = IPAD || /iPhone|iPod/.test(UA);

/** Opened from its icon, in its own window. */
export const AS_APP = matchMedia("(display-mode: standalone)").matches || (navigator as Navigator & { standalone?: boolean }).standalone === true;

/** This device, as the PC lists it. */
export function deviceName(): string {
  if (IPAD) return "iPad";
  if (/iPhone/.test(UA)) return "iPhone";
  if (/Android/.test(UA)) return /Mobile/.test(UA) ? t("Android phone") : t("Android tablet");
  if (/Macintosh/.test(UA)) return "Mac";
  if (/Windows/.test(UA)) return t("Windows computer");
  if (/CrOS/.test(UA)) return "Chromebook";
  return t("Linux computer");
}

// ── Bytes, as the server writes them (base64url) ──────────────────────────────

function encode(bytes: ArrayBuffer | null): string {
  return btoa(String.fromCharCode(...new Uint8Array(bytes ?? new ArrayBuffer(0)))).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

function decode(text: string): Uint8Array<ArrayBuffer> {
  const raw = atob(text.replace(/-/g, "+").replace(/_/g, "/"));
  const out = new Uint8Array(new ArrayBuffer(raw.length));
  for (let i = 0; i < raw.length; i++) out[i] = raw.charCodeAt(i);
  return out;
}

// ── Face ID, a fingerprint or Windows Hello ───────────────────────────────────

interface Challenge {
  challenge: string;
  device: string;
  /** The key made before on this device; null before the first time. */
  key: string | null;
}

async function makeKey() {
  const c = await ask<Challenge>("passkey", { step: "new" });
  const made = (await navigator.credentials.create({
    publicKey: {
      challenge: decode(c.challenge),
      rp: { name: "Lumo" },
      user: { id: new TextEncoder().encode(c.device), name: "Lumo", displayName: "Lumo" },
      pubKeyCredParams: [{ type: "public-key", alg: -7 }, { type: "public-key", alg: -257 }],
      authenticatorSelection: { authenticatorAttachment: "platform", userVerification: "required", residentKey: "discouraged" },
      timeout: 60_000,
    },
  })) as PublicKeyCredential | null;
  const answer = made?.response as AuthenticatorAttestationResponse | undefined;
  if (!made || !answer) throw new Refused("passkey", t(NOT_CONFIRMED));
  await ask("passkey", { step: "save", id: made.id, key: encode(answer.getPublicKey()), client: encode(answer.clientDataJSON) });
}

const NOT_CONFIRMED = N_("Not confirmed: nothing was allowed.");

/** The device's own yes to one decision on one request (Settings → Other devices → Confirm before allowing). */
export async function confirmed(request: string, decision: string): Promise<unknown> {
  try {
    let c = await ask<Challenge>("passkey", { step: "confirm", request, decision });
    if (!c.key) {
      await makeKey();
      c = await ask<Challenge>("passkey", { step: "confirm", request, decision });
    }
    const said = (await navigator.credentials.get({
      publicKey: { challenge: decode(c.challenge), allowCredentials: [{ type: "public-key", id: decode(c.key ?? "") }], userVerification: "required", timeout: 60_000 },
    })) as PublicKeyCredential | null;
    const answer = said?.response as AuthenticatorAssertionResponse | undefined;
    if (!said || !answer) throw new Refused("passkey", t(NOT_CONFIRMED));
    return { id: said.id, client: encode(answer.clientDataJSON), authenticator: encode(answer.authenticatorData), signature: encode(answer.signature) };
  } catch (err) {
    // Closed, or another finger.
    if (err instanceof DOMException) throw new Refused("passkey", t(NOT_CONFIRMED));
    throw err;
  }
}

/** `say` with the device's own yes, `needed` and where Settings wants one: also when that was turned on since the page opened. */
export async function confirming<T>(needed: boolean, request: string, decision: string, say: (proof?: unknown) => Promise<T>): Promise<T> {
  try {
    return await say(needed && Now.hello?.confirms ? await confirmed(request, decision) : undefined);
  } catch (err) {
    if (!(err instanceof Refused) || err.code !== "confirm" || Now.hello?.confirms) throw err;
    Now.hello = { ...Now.hello!, confirms: true };
    return say(await confirmed(request, decision));
  }
}

// ── Notifications ─────────────────────────────────────────────────────────────

/** Why there are none here, in words; "" where there can be. */
export function noNotifications(): string {
  if (!Now.hello?.secure) return t("They need Lumo's Tailscale address, in Settings on the PC.");
  if (IOS && !AS_APP) return t("Add Lumo to the Home screen first, then open it from there.");
  if (!("PushManager" in window) || !("Notification" in window) || !Now.hello.push) return t("This browser has none.");
  if (Notification.permission === "denied") return t("This device blocks them: allow them in its settings.");
  return "";
}

/** The file that receives them, and opens the page with the PC off (public/remote/sw.js): over HTTPS alone. */
export function register(goTo: (to: string) => void) {
  if (!("serviceWorker" in navigator) || !window.isSecureContext) return;
  void navigator.serviceWorker.register("/sw.js").catch(() => {});
  navigator.serviceWorker.addEventListener("message", (e: MessageEvent<{ to?: string }>) => {
    if (typeof e.data?.to === "string") goTo(e.data.to);
  });
}

export async function setNotifications(on: boolean): Promise<void> {
  const worker = await navigator.serviceWorker.ready;
  const had = await worker.pushManager.getSubscription();
  if (!on) {
    await ask("push", { subscription: null });
    await had?.unsubscribe();
    Keep.setPush("");
  } else {
    if ((await Notification.requestPermission()) !== "granted") throw new Refused("push", noNotifications() || t("Notifications weren't allowed."));
    await subscribe();
  }
  if (Now.hello) Now.hello.pushOn = on;
}

async function subscribe() {
  const worker = await navigator.serviceWorker.ready;
  const key = Now.hello?.push;
  if (!key) return;
  let to = await worker.pushManager.getSubscription();
  // Made for another PC, or before this one changed its key.
  if (to && encode(to.options.applicationServerKey) !== key) {
    await to.unsubscribe();
    to = null;
  }
  to ??= await worker.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: decode(key) });
  if (to.endpoint === Keep.push() && Now.hello?.pushOn) return;
  await ask("push", { subscription: to.toJSON() });
  Keep.setPush(to.endpoint);
}

/** A browser may change where its notifications go: looked at each time the page opens. */
export function refreshNotifications() {
  if (!Now.hello?.pushOn || noNotifications() || Notification.permission !== "granted") return;
  void subscribe().catch(() => {});
}
