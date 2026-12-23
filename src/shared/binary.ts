/**
 * Deciding whether a file is text.
 *
 * Reading a SQLite database as UTF-8 and putting it in the editor produces a
 * screen of replacement characters that looks exactly like a character-encoding
 * failure. It is not one — it is a binary file being shown as text — but the
 * user has no way to tell those apart, so the app must never do it.
 */

/** Bytes inspected before deciding. Enough to catch a header and some content. */
const SAMPLE_BYTES = 8192;

/**
 * Whether a byte sequence should be treated as binary.
 *
 * A NUL byte is decisive: valid UTF-8 text never contains one. Beyond that,
 * a high proportion of control characters means the decoder would produce
 * mostly replacement characters, which is not worth showing either.
 *
 * UTF-16 files start with a BOM and are full of NULs; they are reported as
 * binary rather than mangled, which is honest — this app writes UTF-8.
 */
export function looksBinary(bytes: Uint8Array): boolean {
  const sample = bytes.subarray(0, SAMPLE_BYTES);
  if (sample.length === 0) return false;

  let control = 0;
  for (const byte of sample) {
    if (byte === 0) return true;
    // Tab, newline and carriage return are ordinary in text.
    if (byte < 0x09 || (byte > 0x0d && byte < 0x20)) control++;
  }

  return control / sample.length > 0.1;
}
