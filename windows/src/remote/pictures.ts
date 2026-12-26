// The pictures that go with a message, made fit for who reads them: an
// iPhone's own format as a JPEG, one too heavy for an AI smaller, and the
// small one shown beside the question.

import { MAX_THUMB, THUMB_EDGE } from "../core/sent";

/** The pixels of a picture made again here: what every iPhone's canvas holds. */
const MAX_PIXELS = 16_000_000;
/** Past these an AI says no, or makes it smaller by itself: bytes, and pixels on the long side. */
const AI_BYTES = 3_500_000;
const AI_EDGE = 2576;

/** `picture` drawn again: `most` its new size at most, on the long side; null where the browser can't read it. */
async function drawn(picture: Blob, most: number): Promise<HTMLCanvasElement | null> {
  const at = URL.createObjectURL(picture);
  try {
    const img = new Image();
    img.src = at;
    await img.decode();
    const [w, tall] = [img.naturalWidth, img.naturalHeight];
    const less = Math.min(1, Math.sqrt(MAX_PIXELS / (w * tall)), most / Math.max(w, tall));
    const canvas = document.createElement("canvas");
    canvas.width = Math.max(1, Math.round(w * less));
    canvas.height = Math.max(1, Math.round(tall * less));
    const pen = canvas.getContext("2d")!;
    // A JPEG has no see-through: black would come of it.
    pen.fillStyle = "#fff";
    pen.fillRect(0, 0, canvas.width, canvas.height);
    pen.drawImage(img, 0, 0, canvas.width, canvas.height);
    return canvas;
  } catch {
    return null;
  } finally {
    URL.revokeObjectURL(at);
  }
}

const jpeg = async (canvas: HTMLCanvasElement | null, quality: number) =>
  canvas && new Promise<Blob | null>((done) => canvas.toBlob(done, "image/jpeg", quality));

/** An iPhone's own format, which few programs open and no model reads: a JPEG, where the browser can make one. */
export async function readable(file: File): Promise<{ name: string; bytes: Blob }> {
  const as = { name: file.name || "image.png", bytes: file as Blob };
  if (!/\.hei[cf]$/i.test(file.name) && !/^image\/hei[cf]/.test(file.type)) return as;
  const bytes = await jpeg(await drawn(file, Infinity), 0.9);
  return bytes ? { name: `${file.name.replace(/\.hei[cf]$/i, "")}.jpg`, bytes } : as;
}

/** A picture as an AI takes it: itself, or a smaller JPEG when it is too heavy. Null: it can't be made one. */
export async function forAi(bytes: ArrayBuffer, type: string): Promise<{ bytes: ArrayBuffer; type: string } | null> {
  if (bytes.byteLength <= AI_BYTES) return { bytes, type };
  const less = await jpeg(await drawn(new Blob([bytes], { type }), AI_EDGE), 0.85);
  return less && less.size <= AI_BYTES ? { bytes: await less.arrayBuffer(), type: "image/jpeg" } : null;
}

/** The small picture shown beside the question, as the PC keeps them (core/sent.ts); "" for none. */
export async function thumb(picture: Blob): Promise<string> {
  const canvas = await drawn(picture, THUMB_EDGE * 2);
  const url = canvas?.toDataURL("image/jpeg", 0.8) ?? "";
  return url.length <= MAX_THUMB ? url : "";
}
