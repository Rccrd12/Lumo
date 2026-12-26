// The photos and the files that go with a message. Each goes to the PC as
// soon as it is picked, so the message itself leaves at once; until then the
// PC keeps it aside under a name of its own, which is all this page knows of it.

import { t, N_ } from "../i18n/i18n";
import type { SentFile } from "./keep";
import { answered, forget, Unreached } from "./link";

/** With one message, at most; and how big each may be (remote/src/server.rs). */
export const MAX_FILES = 10;
const MAX_MB = 32;
/** The pixels of a photo made again here: what every iPhone's canvas holds. */
const MAX_PIXELS = 16_000_000;

const TOO_BIG = N_("{name} is too big: {mb} MB at most.");

/** A file that goes to the PC while it is shown here. */
export interface Coming {
  /** What the PC calls it, once it has it all. */
  whole: Promise<SentFile>;
  stop(): void;
}

/** An iPhone's own format, which few programs open and no model reads: a JPEG, where the browser can make one. */
async function readable(file: File): Promise<{ name: string; bytes: Blob }> {
  const as = { name: file.name || "image.png", bytes: file as Blob };
  if (!/\.hei[cf]$/i.test(file.name) && !/^image\/hei[cf]/.test(file.type)) return as;
  const at = URL.createObjectURL(file);
  try {
    const img = new Image();
    img.src = at;
    await img.decode();
    const less = Math.min(1, Math.sqrt(MAX_PIXELS / (img.naturalWidth * img.naturalHeight)));
    const canvas = document.createElement("canvas");
    canvas.width = Math.floor(img.naturalWidth * less);
    canvas.height = Math.floor(img.naturalHeight * less);
    canvas.getContext("2d")!.drawImage(img, 0, 0, canvas.width, canvas.height);
    const bytes = await new Promise<Blob | null>((done) => canvas.toBlob(done, "image/jpeg", 0.9));
    return bytes ? { name: `${file.name.replace(/\.hei[cf]$/i, "")}.jpg`, bytes } : as;
  } catch {
    return as;
  } finally {
    URL.revokeObjectURL(at);
  }
}

/** Sends `file` to the PC. `progress` hears how much of it went, from 0 to 1. */
export function upload(file: File, progress: (part: number) => void): Coming {
  // Not fetch: it doesn't say how far a body is.
  const request = new XMLHttpRequest();
  let stopped = false;
  const whole = async (): Promise<SentFile> => {
    const { name, bytes } = await readable(file);
    if (bytes.size > MAX_MB * 1024 * 1024) throw new Error(t(TOO_BIG, { name, mb: MAX_MB }));
    if (stopped) throw new Unreached();
    const said = await new Promise<SentFile>((done, failed) => {
      request.open("POST", `/api/file?name=${encodeURIComponent(name)}`);
      request.setRequestHeader("Content-Type", "application/octet-stream");
      request.upload.onprogress = (e) => progress(e.total ? e.loaded / e.total : 0);
      request.onerror = request.onabort = request.ontimeout = () => failed(new Unreached());
      request.onload = () => {
        try {
          done(answered<SentFile>(request.status, request.responseText));
        } catch (err) {
          failed(err);
        }
      };
      request.send(bytes);
    });
    // Taken off while its last bytes went.
    if (stopped) forget([said]);
    return { file: said.file, name: said.name };
  };
  return {
    whole: whole(),
    stop() {
      stopped = true;
      request.abort();
    },
  };
}
