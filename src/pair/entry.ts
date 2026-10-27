// ABOUTME: Entry point for pair.html: the Rust side calls window.__glitchSpotPair with the payload.
import { renderPair, type PairPayload } from "./render";

declare global {
  interface Window {
    __glitchSpotPair: (payload: PairPayload) => void;
  }
}

const root = document.getElementById("root")!;
window.__glitchSpotPair = (payload) =>
  renderPair(root, payload, (link) => void navigator.clipboard.writeText(link));
