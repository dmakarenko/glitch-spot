// ABOUTME: Tests for the pair window: the QR code and Copy button, or the tunnel error.

// @vitest-environment jsdom

import { describe, expect, it, vi } from "vitest";
import { renderPair } from "./render";

describe("renderPair", () => {
  it("shows the QR code and copies the link without showing it", () => {
    const root = document.createElement("div");
    const copy = vi.fn();
    const link = "glitchspot-pair://v1?url=x&sender=snd_1&secret=SECRET&key=k";

    renderPair(root, { qr: "data:image/png;base64,AAAA", link }, copy);

    expect(root.querySelector("img")?.getAttribute("src")).toBe("data:image/png;base64,AAAA");
    expect(root.textContent).not.toContain("SECRET");
    root.querySelector("button")!.click();
    expect(copy).toHaveBeenCalledWith(link);
  });

  it("shows the tunnel error and no QR code", () => {
    const root = document.createElement("div");

    renderPair(root, { error: "tailscale is not logged in" }, vi.fn());

    expect(root.querySelector("img")).toBeNull();
    expect(root.querySelector("button")).toBeNull();
    expect(root.textContent).toContain("tailscale is not logged in");
  });

  it("replaces an earlier pairing", () => {
    const root = document.createElement("div");
    renderPair(root, { qr: "data:a", link: "l1" }, vi.fn());

    renderPair(root, { qr: "data:b", link: "l2" }, vi.fn());

    expect(root.querySelectorAll("img")).toHaveLength(1);
    expect(root.querySelector("img")?.getAttribute("src")).toBe("data:b");
  });
});
