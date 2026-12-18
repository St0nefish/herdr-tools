// The optional JavaScript tests (the agents-bg mod and the pi extension, which run inside Herdr and pi) need only
// the repo path. Everything else is tested by `cargo test`.
import path from "node:path";
import { fileURLToPath } from "node:url";

export const REPO = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..");
export const script = (...p) => path.join(REPO, ...p);
