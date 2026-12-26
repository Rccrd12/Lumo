// The photos and the files that go with a message. Each goes to the PC as
// soon as it is picked, so the message itself leaves at once; until then the
// PC keeps it aside under a name of its own, which is all this page knows of it.
// With the PC off, a device that answers by itself keeps them (alone.ts).

import { t, N_ } from "../i18n/i18n";
import { fromHere, keepFile } from "./alone";
import type { SentFile } from "./keep";
import { answered, forget, Unreached } from "./link";
import { readable } from "./pictures";

/** With one message, at most; and how big each may be (remote/src/server.rs). */
export const MAX_FILES = 10;
const MAX_MB = 32;

const TOO_BIG = N_("{name} is too big: {mb} MB at most.");

/** A file that goes to the PC while it is shown here. */
export interface Coming {
  /** What the PC calls it, once it has it all. */
  whole: Promise<SentFile>;
  stop(): void;
}

/** Sends `file` to the PC, or with the PC off keeps it here for whoever answers from here. `progress` hears how much of it went, from 0 to 1. */
export function upload(file: File, progress: (part: number) => void): Coming {
  // Not fetch: it doesn't say how far a body is.
  const request = new XMLHttpRequest();
  let stopped = false;
  const whole = async (): Promise<SentFile> => {
    const { name, bytes } = await readable(file);
    if (bytes.size > MAX_MB * 1024 * 1024) throw new Error(t(TOO_BIG, { name, mb: MAX_MB }));
    if (stopped) throw new Unreached();
    if (fromHere()) {
      const kept = await keepFile(name, bytes);
      if (stopped) forget([kept]);
      return kept;
    }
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
