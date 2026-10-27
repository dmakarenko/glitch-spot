// ABOUTME: Renders the pair window: the pairing QR code with a Copy button, or the tunnel error.

export type PairPayload = { qr: string; link: string } | { error: string };

export function renderPair(
  root: HTMLElement,
  payload: PairPayload,
  copy: (link: string) => void,
): void {
  root.replaceChildren();
  const box = document.createElement("div");
  Object.assign(box.style, {
    display: "flex",
    flexDirection: "column",
    alignItems: "center",
    gap: "16px",
    padding: "24px",
  });

  const heading = document.createElement("div");
  heading.textContent = "Pair iPhone";
  Object.assign(heading.style, { fontSize: "16px", fontWeight: "600" });
  box.append(heading);

  if ("error" in payload) {
    const error = document.createElement("div");
    error.textContent = `The tunnel has no URL: ${payload.error}`;
    Object.assign(error.style, { color: "#ff453a", textAlign: "center" });
    box.append(error);
    root.append(box);
    return;
  }

  const help = document.createElement("div");
  help.textContent = "Scan this code with the Glitch Spot pairing screen on the iPhone.";
  Object.assign(help.style, { color: "#888888", textAlign: "center" });

  // The QR code stays dark on white with a quiet zone, so scanners find it.
  const qr = document.createElement("img");
  qr.src = payload.qr;
  qr.alt = "Pairing QR code";
  Object.assign(qr.style, { width: "320px", height: "320px", background: "#ffffff", borderRadius: "4px" });

  const button = document.createElement("button");
  button.textContent = "Copy pairing link";
  Object.assign(button.style, {
    background: "#ee6633",
    color: "#ffffff",
    border: "none",
    borderRadius: "4px",
    padding: "8px 16px",
    font: "13px/1.4 system-ui",
    cursor: "pointer",
  });
  button.addEventListener("click", () => {
    copy(payload.link);
    button.textContent = "Copied";
  });

  box.append(help, qr, button);
  root.append(box);
}
