// The keys a device asks the AIs with while the PC is off: the ones the user
// made for the devices, given by the PC over HTTPS alone (sync.ts). They stay
// in the browser's database (shelf.ts), encrypted.
//
// As it is, the page opens them by itself: the key they are encrypted with is
// one the browser uses but never hands out. With "Ask for Face ID when Lumo
// opens" on, that key comes from a passkey instead (WebAuthn's PRF), so
// nothing on the device opens them without the user's face, finger or code.
// New ones still come in meanwhile: they are closed with a public key.

import { N_, t } from "../i18n/i18n";
import { Shelf } from "./shelf";

export interface Secrets {
  keys: Record<string, string>;
  /** Lumo's instructions for the AI. */
  system: string;
}

/** Something encrypted, and what it takes besides the key. */
interface Closed {
  iv: Uint8Array<ArrayBuffer>;
  bytes: ArrayBuffer;
}

/** What the passkey opens: the private half of the pair the secrets are closed with. */
interface Passkey {
  id: ArrayBuffer;
  salt: Uint8Array<ArrayBuffer>;
  shut: CryptoKey;
  open: Closed;
}

interface Kept extends Closed {
  /** Whose keys are in it, to say who can answer without opening it. */
  providers: string[];
  /** The key itself, or closed with the passkey's public one. */
  key: CryptoKey | ArrayBuffer;
}

/** "none": no keys here; "unset": the passkey is still to be made, on a tap, with the PC on. */
export type State = "none" | "unset" | "locked" | "open";

const AES = { name: "AES-GCM", length: 256 };
const RSA = { name: "RSA-OAEP", modulusLength: 2048, publicExponent: new Uint8Array([1, 0, 1]), hash: "SHA-256" };
const NO_WAY = N_("This device can't ask for it. Turn it off in Settings on the PC.");

let kept: Kept | null = null;
let passkey: Passkey | null = null;
let secrets: Secrets | null = null;
/** The passkey's private key, once the user opened it here. */
let opener: CryptoKey | null = null;
/** Come with the passkey still to make. */
let waiting = false;

const random = (n: number) => crypto.getRandomValues(new Uint8Array(new ArrayBuffer(n)));

async function close(key: CryptoKey, bytes: BufferSource): Promise<Closed> {
  const iv = random(12);
  return { iv, bytes: await crypto.subtle.encrypt({ name: AES.name, iv }, key, bytes) };
}

const open = (key: CryptoKey, it: Closed) => crypto.subtle.decrypt({ name: AES.name, iv: it.iv }, key, it.bytes);

async function read(): Promise<void> {
  if (!kept) return;
  let key = kept.key;
  if (key instanceof ArrayBuffer) {
    if (!opener) return;
    key = await crypto.subtle.importKey("raw", await crypto.subtle.decrypt({ name: RSA.name }, opener, key), AES, false, ["decrypt"]);
  }
  secrets = JSON.parse(new TextDecoder().decode(await open(key, kept))) as Secrets;
}

/** What the passkey gives for `salt`, as a key: the user says yes on the device first. */
async function ask(id: ArrayBuffer, salt: Uint8Array<ArrayBuffer>, signal?: AbortSignal): Promise<CryptoKey> {
  const said = (await navigator.credentials.get({
    signal,
    publicKey: { challenge: random(32), allowCredentials: [{ type: "public-key", id }], userVerification: "required", timeout: 60_000, extensions: { prf: { eval: { first: salt } } } },
  })) as PublicKeyCredential | null;
  return derived(said?.getClientExtensionResults().prf?.results?.first);
}

async function derived(from: BufferSource | undefined): Promise<CryptoKey> {
  if (!from) throw new Error(t(NO_WAY));
  const raw = await crypto.subtle.importKey("raw", from, "HKDF", false, ["deriveKey"]);
  return crypto.subtle.deriveKey({ name: "HKDF", hash: "SHA-256", salt: new Uint8Array(0), info: new TextEncoder().encode("lumo with the pc off") }, raw, AES, false, ["encrypt", "decrypt"]);
}

export const Vault = {
  state: (): State => (waiting ? "unset" : secrets ? "open" : kept ? "locked" : "none"),
  /** Whether `provider` can be asked from here, once open. */
  has: (provider: string) => kept?.providers.includes(provider) === true,
  secrets: () => secrets,

  async load(): Promise<void> {
    secrets = opener = null;
    passkey = (await Shelf.get<Passkey>("facts", "passkey")) ?? null;
    kept = (await Shelf.get<Kept>("facts", "vault")) ?? null;
    await read().catch(() => (kept = null));
  },

  /** What the PC gave; `confirm`: only the passkey opens it from here on. */
  async put(it: Secrets, confirm: boolean): Promise<void> {
    const providers = Object.keys(it.keys);
    if (!providers.length) return Vault.clear();
    if (!confirm && passkey) {
      passkey = null;
      opener = null;
      await Shelf.change(["facts", "passkey"]);
    }
    waiting = confirm && !passkey;
    secrets = it;
    if (waiting) {
      // Not written down until the passkey is there to close them with.
      kept = null;
      return Shelf.change(["facts", "vault"]);
    }
    const key = await crypto.subtle.generateKey(AES, confirm, ["encrypt", "decrypt"]);
    const closed = await close(key, new TextEncoder().encode(JSON.stringify(it)));
    kept = { ...closed, providers, key: confirm ? await crypto.subtle.encrypt({ name: RSA.name }, passkey!.shut, await crypto.subtle.exportKey("raw", key)) : key };
    await Shelf.change(["facts", "vault", kept]);
  },

  /** Makes the passkey; within a tap. */
  async setUp(): Promise<void> {
    const it = secrets;
    if (!it) return;
    const salt = random(32);
    const made = (await navigator.credentials.create({
      publicKey: {
        challenge: random(32),
        rp: { name: "Lumo" },
        // Not the one Allow asks for (device.ts): a device keeps one for each id.
        user: { id: random(16), name: "Lumo", displayName: "Lumo" },
        pubKeyCredParams: [{ type: "public-key", alg: -7 }, { type: "public-key", alg: -257 }],
        authenticatorSelection: { authenticatorAttachment: "platform", userVerification: "required", residentKey: "discouraged" },
        timeout: 60_000,
        extensions: { prf: { eval: { first: salt } } },
      },
    })) as PublicKeyCredential | null;
    const says = made?.getClientExtensionResults().prf;
    if (!made || (!says?.enabled && !says?.results)) throw new Error(t(NO_WAY));
    const by = says.results?.first ? await derived(says.results.first) : await ask(made.rawId, salt);
    const pair = await crypto.subtle.generateKey(RSA, true, ["encrypt", "decrypt"]);
    const half = await crypto.subtle.exportKey("pkcs8", pair.privateKey);
    passkey = { id: made.rawId, salt, shut: pair.publicKey, open: await close(by, half) };
    await Shelf.change(["facts", "passkey", passkey]);
    await Vault.put(it, true);
  },

  /** The user opens it: Face ID, a fingerprint or the device's code. */
  async unlock(signal?: AbortSignal): Promise<void> {
    if (!passkey || secrets) return;
    const half = await open(await ask(passkey.id, passkey.salt, signal), passkey.open);
    opener = await crypto.subtle.importKey("pkcs8", half, RSA, false, ["decrypt"]);
    await read();
  },

  async clear(): Promise<void> {
    kept = passkey = secrets = opener = null;
    waiting = false;
    await Shelf.change(["facts", "vault"], ["facts", "passkey"]);
  },
};
